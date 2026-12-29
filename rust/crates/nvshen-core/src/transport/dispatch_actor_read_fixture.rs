//! Loopback fixture for native dispatch and settlement.
use super::*;
use crate::dispatch_execute::ActionKind;
use crate::login::service::dispatch_actor_read::fixture::{self, Authority};
use tokio::net::TcpListener;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    None,
    NoFreshRole,
    PartialBag,
    SourceAtBag,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ResourceFault {
    None,
    WrongEnergy,
    EnergyOffset,
    WrongDiamonds,
    DiamondOffset,
    MissingTicketDelta,
    ExtraItem,
    PartialBag,
    SourceAtBag,
    LateAssets,
    MultiAssignment,
    RefreshToAssignment,
    RefreshChain,
    SecondWriteWrongEnergy,
    ComposeRewards,
    CareOnlyRewards,
    ComposeIdleUnknown,
    ComposeClaimUnknown,
    ComposeHeadroom,
    ComposeSourceAtClaim,
    ComposeSourceAtIdle,
    ComposeDailyStale,
    ComposeDailyIncreasing,
    ComposeDailyRegress,
    ComposeDailyTarget,
    ComposeLegacyProbe,
    ComposeLegacyAtIdle,
    ComposeLegacyAtAction,
    ComposeIdleReceiptAtRead,
    ComposeIdleLockAtRead,
    ComposeLegacyAfterWrite,
    ComposeMonitorLostPool,
    AssignmentsMonitorLostPool,
    StopCaretakerAfterWrite,
    MonitorSnapshot,
    MonitorZeroCapacity,
    MonitorOverflow,
    MonitorWrongRole,
    MonitorMissingRole,
    MonitorBadFull,
    MonitorBadPool,
    MonitorTailPool,
    MonitorLostPool,
    MonitorLateAssets,
    MonitorLateOrders,
    MonitorSourceAtPool,
    MonitorLegacyAtPool,
    MonitorDayAtPool,
    MonitorUnrelated,
    MonitorDueOrder,
    MonitorEmptyPool,
}

pub(super) struct Input {
    pub(super) execution: crate::economic_callers::ExecutionAdmission,
    pub(super) source: tempfile::TempDir,
    pub(super) destination: tempfile::TempDir,
    pub(super) _lease_root: tempfile::TempDir,
    pub(super) session: Session,
    pub(super) authority: Authority,
    pub(super) rules: Arc<Rules>,
    pub(super) scope: RunScope,
    pub(super) commands: Arc<std::sync::Mutex<Vec<u16>>>,
    pub(super) pushed: mpsc::UnboundedSender<(Vec<u8>, std::sync::mpsc::Sender<()>)>,
    pub(super) action: ActionKind,
    server: tokio::task::JoinHandle<()>,
}
pub(super) struct AccountServerHook {
    pub(super) command: u16,
    pub(super) occurrence: usize,
    pub(super) callback: Box<dyn FnOnce(&std::path::Path, &std::path::Path) + Send>,
}
pub(super) struct FinishedBatch {
    pub(super) _source: tempfile::TempDir,
    pub(super) destination: tempfile::TempDir,
    pub(super) commands: Arc<std::sync::Mutex<Vec<u16>>>,
    identity: String,
    server: tokio::task::JoinHandle<()>,
}
impl FinishedBatch {
    pub(super) fn row<'a>(&self, state: &'a crate::care::runtime_store::Snapshot) -> &'a Value {
        &state.ledger.value()["roles"][&self.identity]
    }
    pub(super) fn writes(&self) -> Vec<u16> {
        self.commands
            .lock()
            .unwrap()
            .iter()
            .copied()
            .filter(|cmd| matches!(cmd, 13018 | 23806 | 23802 | 23804))
            .collect()
    }
    pub(super) fn receipts(&self) -> Vec<String> {
        let db =
            rusqlite::Connection::open(self.destination.path().join("free-rewards-v1.sqlite3"))
                .unwrap();
        let mut query = db
            .prepare("SELECT state FROM dispatch_claim_receipts_v1 ORDER BY rowid")
            .unwrap();
        let rows = query
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }
    pub(super) async fn close(self) {
        self.server.await.unwrap();
    }
}

pub(super) fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}

async fn request(stream: &mut TcpStream, buffer: &mut Vec<u8>) -> Option<(u16, Vec<u8>)> {
    loop {
        if buffer.len() >= 4 {
            let size = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
            assert!((2..=MAX_BODY + 2).contains(&size));
            if buffer.len() >= size + 4 {
                let frame = buffer.drain(..size + 4).collect::<Vec<_>>();
                let command = u16::from_be_bytes([frame[4], frame[5]]);
                if command != 1197 {
                    return Some((command, frame[6..].to_vec()));
                }
                continue;
            }
        }
        match stream.read_buf(buffer).await {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

pub(super) async fn input(entry: Entry, fault: Fault) -> Input {
    input_scenario(entry, fault, ActionKind::Assignment, ResourceFault::None).await
}

fn ticket(quantity: u32) -> Value {
    json!({"id":900,"base_id":10002,"bind":0,"quantity":quantity,"pos":9,
        "expire_type":0,"expire_time":0,"main_attr":[],"enchant":0,"attr":[],
        "extra_attr":[],"score":0,"all_score":0,"extra":[]})
}

pub(super) async fn input_scenario(
    entry: Entry,
    fault: Fault,
    action: ActionKind,
    resource_fault: ResourceFault,
) -> Input {
    Box::pin(input_scenario_with_options(
        entry,
        fault,
        action,
        resource_fault,
        None,
    ))
    .await
}

pub(super) async fn input_scenario_with_options(
    entry: Entry,
    fault: Fault,
    action: ActionKind,
    resource_fault: ResourceFault,
    options: Option<Value>,
) -> Input {
    Box::pin(input_scenario_with_settings(
        entry,
        fault,
        action,
        resource_fault,
        options,
        None,
    ))
    .await
}

struct CompleteDailyInput {
    rows: Value,
    headroom: bool,
    idle_unknown: bool,
    standalone_idle: bool,
    local_workspace: bool,
}
thread_local! {
    static COMPLETE_DAILY_ROWS: std::cell::RefCell<Option<CompleteDailyInput>> =
        const { std::cell::RefCell::new(None) };
}
pub(super) async fn complete_daily_input(rows:Value,care:Value,guard:crate::accounts::AccountGuard,headroom_case:bool,idle_unknown:bool,claim_unknown:bool)->Input{
    complete_daily_input_for(rows, care, guard, headroom_case, idle_unknown, claim_unknown, false).await
}
pub(super) async fn complete_local_manual_daily_input(rows:Value,care:Value,guard:crate::accounts::AccountGuard,claim_unknown:bool)->Input{
    complete_daily_input_for(rows, care, guard, true, false, claim_unknown, true).await
}
async fn complete_daily_input_for(
    rows: Value, care: Value, guard: crate::accounts::AccountGuard, headroom: bool,
    idle_unknown: bool, claim_unknown: bool, local_workspace: bool,
) -> Input {
    COMPLETE_DAILY_ROWS.with(|slot|{
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = Some(CompleteDailyInput{rows,headroom,idle_unknown,standalone_idle:false,local_workspace});
    });
    let value=Box::pin(input_scenario_with_account_guard(Entry::Manual,ActionKind::Assignment,if claim_unknown{ResourceFault::ComposeClaimUnknown}else{ResourceFault::ComposeRewards},Some(json!({"max_orders":0})),Some(care),guard,None)).await;
    assert!(COMPLETE_DAILY_ROWS.with(|slot|slot.borrow().is_none()));value.0
}
pub(super) async fn complete_standalone_hangji_input(rows:Value,care:Value,guard:crate::accounts::AccountGuard,unknown:bool)->Input{
    COMPLETE_DAILY_ROWS.with(|slot|{
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = Some(CompleteDailyInput{rows,headroom:true,idle_unknown:unknown,standalone_idle:true,local_workspace:false});
    });
    let value=Box::pin(input_scenario_with_account_guard(Entry::Manual,ActionKind::Assignment,ResourceFault::ComposeRewards,Some(json!({"max_orders":0})),Some(care),guard,None)).await;
    assert!(COMPLETE_DAILY_ROWS.with(|slot|slot.borrow().is_none()));value.0
}
pub(super) async fn input_scenario_with_settings(
    entry: Entry,
    fault: Fault,
    action: ActionKind,
    resource_fault: ResourceFault,
    options: Option<Value>,
    care: Option<Value>,
) -> Input {
    Box::pin(input_scenario_for_identity(
        entry,
        fault,
        action,
        resource_fault,
        options,
        care,
        None,
        None,
        None,
    ))
    .await
    .0
}
pub(super) async fn recovery_reader_for(
    account: String,
    role: crate::login::gateway::Role,
    care: Value,
) -> Input {
    Box::pin(input_scenario_for_identity(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::MonitorSnapshot,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(care),
        Some((account, role)),
        None,
        None,
    ))
    .await
    .0
}
pub(super) async fn input_scenario_with_account_guard(
    entry: Entry,
    action: ActionKind,
    resource_fault: ResourceFault,
    options: Option<Value>,
    care: Option<Value>,
    guard: crate::accounts::AccountGuard,
    hook: Option<AccountServerHook>,
) -> (
    Input,
    crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
) {
    Box::pin(input_scenario_for_identity(
        entry,
        Fault::None,
        action,
        resource_fault,
        options,
        care,
        None,
        Some(guard),
        hook,
    ))
    .await
}
async fn input_scenario_for_identity(
    entry: Entry,
    fault: Fault,
    action: ActionKind,
    resource_fault: ResourceFault,
    options: Option<Value>,
    care: Option<Value>,
    identity: Option<(String, crate::login::gateway::Role)>,
    account_guard: Option<crate::accounts::AccountGuard>,
    mut account_hook: Option<AccountServerHook>,
) -> (
    Input,
    crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
) {
    let complete_daily_fixture=COMPLETE_DAILY_ROWS.with(|slot|slot.borrow_mut().take());
    let imported_source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let lease_root = tempfile::tempdir().unwrap();
    let row = options.unwrap_or_else(|| {
        if action == ActionKind::Assignment {
            json!({"max_orders":3,"claim_first":false})
        } else {
            json!({"max_orders":3,"claim_first":false,"auto_refresh":true,
            "stop_on_coin":false,"unlimited":true})
        }
    });
    let store = crate::settings::Store::new(destination.path().join("settings.protected"));
    let (source, snapshot) = if let Some(daily) = complete_daily_fixture.as_ref().filter(|daily| daily.local_workspace) {
        let initial = store.create_local_workspace(None).unwrap();
        let snapshot = store.save_task(initial.revision.as_deref(), "dispatch", daily.rows["dispatch"].clone()).unwrap();
        let snapshot = store.save_care(snapshot.revision.as_deref(), None, care.unwrap()).unwrap();
        store.inject_external_change_for_test(snapshot.revision.as_deref(), |document| {
            document["params"]["actchain"] = daily.rows["actchain"].clone();
            document["params"]["hangji"] = daily.rows["hangji"].clone();
        }).unwrap();
        (destination.path().join("legacy"), store.snapshot().unwrap())
    } else {
        let source = imported_source.path();
        if resource_fault != ResourceFault::CareOnlyRewards {
            std::fs::write(
                source.join("task_params.json"),
                serde_json::to_vec(&complete_daily_fixture.as_ref().map(|daily|daily.rows.clone()).unwrap_or_else(||json!({"dispatch":row}))).unwrap(),
            ).unwrap();
        }
        std::fs::write(
            source.join("unattended_settings.json"),
            serde_json::to_vec(&care.unwrap_or_else(crate::care::defaults)).unwrap(),
        ).unwrap();
        if complete_daily_fixture.is_some(){std::fs::write(source.join("unattended.lock"),b"").unwrap();}
        (source.to_owned(), store.import_folder(None, source).unwrap())
    };
    let execution = crate::economic_callers::ExecutionAdmission::load(
        &store,
        snapshot.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let native = if action == ActionKind::Assignment {
        crate::dispatch_execute::tests::Fixture::assignment(0)
    } else {
        crate::dispatch_execute::tests::Fixture::refresh(if action == ActionKind::FreeRefresh {
            0
        } else {
            2
        })
    };
    let intelligence = native
        .rules
        .intelligence(native.context.activity())
        .unwrap();
    let (account, selected) =
        identity.unwrap_or_else(|| ("account".into(), native.context.role().clone()));
    let mut role_value = native.cache[0].data.clone().unwrap();
    role_value["rid"] = json!(selected.rid);
    role_value["srv_id"] = json!(selected.server_id);
    role_value["name"] = json!(selected.name);
    let mut asset_value = native.cache[1].data.clone().unwrap();
    let roster_value = native.cache[2].data.clone().unwrap();
    let activity_value = native.cache[3].data.clone().unwrap();
    let mut list_value = native.cache[4].data.clone().unwrap();
    if matches!(
        resource_fault,
        ResourceFault::MultiAssignment
            | ResourceFault::SecondWriteWrongEnergy
            | ResourceFault::ComposeRewards
            | ResourceFault::CareOnlyRewards
            | ResourceFault::ComposeIdleUnknown
            | ResourceFault::ComposeClaimUnknown
            | ResourceFault::ComposeHeadroom
            | ResourceFault::ComposeSourceAtClaim
            | ResourceFault::ComposeSourceAtIdle
            | ResourceFault::ComposeDailyStale
            | ResourceFault::ComposeDailyIncreasing
            | ResourceFault::ComposeDailyRegress
            | ResourceFault::ComposeDailyTarget
            | ResourceFault::ComposeLegacyProbe
            | ResourceFault::ComposeLegacyAfterWrite
            | ResourceFault::ComposeMonitorLostPool
            | ResourceFault::AssignmentsMonitorLostPool
            | ResourceFault::StopCaretakerAfterWrite
    ) {
        let first = list_value["order_list"][0].clone();
        for id in [101, 102] {
            let mut row = first.clone();
            row["order_id"] = json!(id);
            list_value["order_list"].as_array_mut().unwrap().push(row);
        }
    }
    let composed = matches!(
        resource_fault,
        ResourceFault::ComposeRewards
            | ResourceFault::CareOnlyRewards
            | ResourceFault::ComposeIdleUnknown
            | ResourceFault::ComposeClaimUnknown
            | ResourceFault::ComposeHeadroom
            | ResourceFault::ComposeSourceAtClaim
            | ResourceFault::ComposeSourceAtIdle
            | ResourceFault::ComposeLegacyProbe
            | ResourceFault::ComposeLegacyAtIdle
            | ResourceFault::ComposeIdleReceiptAtRead
            | ResourceFault::ComposeIdleLockAtRead
            | ResourceFault::ComposeMonitorLostPool
    );
    if composed {
        list_value["order_list"]
            .as_array_mut()
            .unwrap()
            .push(json!({
            "order_id":90,"order_bid":10205,"status":3,
            "end_time":crate::dispatch_execute::tests::NOW as u32-1,
            "assign_ids":[{"partner_id":88},{"partner_id":89},{"partner_id":90}]}));
        if resource_fault == ResourceFault::ComposeHeadroom {
            asset_value["energy"] = json!(29000);
        }
    }
    if complete_daily_fixture.as_ref().is_some_and(|daily|daily.headroom){asset_value["energy"]=json!(27000);}
    let rules = Arc::new(native.rules);
    let prepared = execution
        .preflight_dispatch_read(&account, "gjx", &selected, entry)
        .unwrap()
        .bind_account_guard(account_guard)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let commands = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = commands.clone();
    let source_path = source.join("task_params.json");
    let legacy_state = source.join("unattended.json");
    let caretaker_path = destination.path().join("caretaker.protected");
    let role_identity =
        crate::spending::identity(&account, "gjx", selected.rid, &selected.server_id).unwrap();
    let idle_digest = format!(
        "{:x}",
        <sha2::Sha256 as sha2::Digest>::digest(
            format!(
                "[{}, {}]",
                selected.rid,
                serde_json::to_string(&selected.server_id).unwrap()
            )
            .as_bytes()
        )
    );
    let idle_receipt = source
        .join("idle_reward_receipts")
        .join(format!("{idle_digest}.json"));
    let role_id = selected.rid;
    let role_server = selected.server_id.clone();
    let account_hook_source = source;
    let account_hook_destination = destination.path().to_owned();
    let (pushed, mut pending) = mpsc::unbounded_channel::<(Vec<u8>, std::sync::mpsc::Sender<()>)>();
    let server = tokio::spawn(async move {
        let codec = Codec::bundled().unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        stream.read_exact(&mut preamble).await.unwrap();
        assert_eq!(preamble, PREAMBLE);
        let started = std::time::Instant::now();
        let mut initial = frame(codec, 10301, &role_value);
        if complete_daily_fixture.as_ref().is_some_and(|daily|daily.standalone_idle){initial.extend(frame(codec,10302,&asset_value));}
        if stream.write_all(&initial).await.is_err() {
            return;
        }
        let mut request_buffer = Vec::new();
        let mut bag_count = 0;
        let mut mutated = false;
        let mut tickets = if resource_fault == ResourceFault::RefreshChain {
            1
        } else if action == ActionKind::TicketRefresh {
            2
        } else {
            0
        };
        let mut mutation_count = 0;
        let mut idle_claimed = false;
        let mut initial_count = 0;
        let mut composition_monitor = false;
        let mut account_hook_occurrence = 0;
        loop {
            let (command, body) = tokio::select! {
                biased;
                Some((bytes, written)) = pending.recv() => {
                    stream.write_all(&bytes).await.unwrap();
                    written.send(()).unwrap();
                    continue;
                }
                request = request(&mut stream, &mut request_buffer) => match request {
                    Some(request) => request,
                    None => break,
                },
            };
            recorded.lock().unwrap().push(command);
            if account_hook
                .as_ref()
                .is_some_and(|hook| hook.command == command)
            {
                account_hook_occurrence += 1;
                if account_hook
                    .as_ref()
                    .is_some_and(|hook| hook.occurrence == account_hook_occurrence)
                {
                    let hook = account_hook.take().unwrap();
                    (hook.callback)(&account_hook_source, &account_hook_destination);
                }
            }
            let mut response = match command {
                1199 => frame(
                    codec,
                    1199,
                    &json!({
                        "time":crate::dispatch_execute::tests::NOW + started.elapsed().as_secs() as i64
                    }),
                ),
                10500 => {
                    bag_count += 1;
                    if bag_count > 1 && resource_fault == ResourceFault::ComposeLegacyAtAction {
                        std::fs::write(
                            &legacy_state,
                            serde_json::to_vec(&json!({
                                "schema":1,"enabled":false,"roles":{(&role_identity):{
                                    "daily_blocked":{"dispatch":"changed-during-action-read"}
                                }}
                            }))
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    if fault == Fault::SourceAtBag {
                        let mut raw = std::fs::read(&source_path).unwrap();
                        raw.push(b' ');
                        std::fs::write(&source_path, raw).unwrap();
                    }
                    if bag_count > 1 && resource_fault == ResourceFault::SourceAtBag {
                        let mut raw = std::fs::read(&source_path).unwrap();
                        raw.push(b' ');
                        std::fs::write(&source_path, raw).unwrap();
                    }
                    let mut items = if tickets > 0 {
                        vec![ticket(tickets)]
                    } else {
                        Vec::new()
                    };
                    if mutated && resource_fault == ResourceFault::ExtraItem {
                        let mut item = ticket(1);
                        item["id"] = json!(901);
                        item["base_id"] = json!(60001);
                        items.push(item);
                    }
                    let mut frames = frame(
                        codec,
                        10500,
                        &json!({"volume":999,"open_times":0,"item_list":items}),
                    );
                    frames.extend(frame(codec, 10504, &json!({"item_list":[]})));
                    if fault == Fault::PartialBag
                        || bag_count > 1 && resource_fault == ResourceFault::PartialBag
                    {
                        frames.extend([0u8, 0]);
                    }
                    frames
                }
                10300 => {
                    initial_count += 1;
                    if mutation_count >= 2
                        && (idle_claimed
                            || resource_fault == ResourceFault::AssignmentsMonitorLostPool)
                    {
                        composition_monitor = true;
                    }
                    let mut full_role = role_value.clone();
                    let mut full_assets = asset_value.clone();
                    if initial_count > 1 {
                        if resource_fault == ResourceFault::MonitorWrongRole {
                            full_role["rid"] = json!(8);
                        }
                        if resource_fault == ResourceFault::MonitorSnapshot {
                            full_assets["energy"] = json!(701);
                            full_assets["energy_max"] = json!(31000);
                        }
                        if resource_fault == ResourceFault::MonitorZeroCapacity {
                            full_assets["energy_max"] = json!(0);
                        }
                        if resource_fault == ResourceFault::MonitorOverflow {
                            full_assets["energy"] = json!(31001);
                            full_assets["energy_max"] = json!(31000);
                        }
                    }
                    let mut frames = if fault == Fault::NoFreshRole
                        || initial_count > 1 && resource_fault == ResourceFault::MonitorMissingRole
                    {
                        Vec::new()
                    } else {
                        frame(codec, 10301, &full_role)
                    };
                    if initial_count > 1 && resource_fault == ResourceFault::MonitorBadFull {
                        frames.extend(codec::frame(10302, &[1]).unwrap());
                    } else {
                        frames.extend(frame(codec, 10302, &full_assets));
                    }
                    if mutated && resource_fault == ResourceFault::LateAssets {
                        let mut late = asset_value.clone();
                        late["energy"] = json!(1);
                        frames.extend(frame(codec, 10302, &late));
                    }
                    frames
                }
                10400 if complete_daily_fixture.is_some()=>{
                    let rows=crate::tasks::daily_task_ids().into_iter().map(|id|json!({"id":id,"finish":0,"accept_time":10,"progress":[]})).collect::<Vec<_>>();frame(codec,10400,&json!({"quest_list":rows}))
                },
                10400 => frame(
                    codec,
                    10400,
                    &json!({"quest_list":[{
                        "id":90020,"finish":0,"accept_time":1,"progress":[{
                            "id":1,"finish":0,"target":0,
                            "target_val":if matches!(resource_fault,ResourceFault::ComposeDailyStale
                                |ResourceFault::ComposeDailyIncreasing|ResourceFault::ComposeDailyRegress
                                |ResourceFault::ComposeDailyTarget) { if resource_fault==ResourceFault::ComposeDailyTarget
                                    && mutation_count>0 { 5 } else { 4 } } else { 3 },
                            "value":match resource_fault {
                                ResourceFault::ComposeDailyStale=>1,
                                ResourceFault::ComposeDailyIncreasing=>1+mutation_count,
                                ResourceFault::ComposeDailyRegress=>if mutation_count>=2 { 1 } else { 1+mutation_count },
                                ResourceFault::ComposeDailyTarget=>1,
                                _=>2,
                            },"ext_data":[]
                        }]
                    }]}),
                ),
                11000 => frame(codec, 11000, &roster_value),
                23805 => frame(codec, 23805, &activity_value),
                23800 => {
                    let mut value = list_value.clone();
                    if initial_count > 1
                        && matches!(
                            resource_fault,
                            ResourceFault::MonitorSnapshot | ResourceFault::MonitorDueOrder
                        )
                    {
                        let row = &mut value["order_list"][0];
                        row["status"] = json!(2);
                        row["assign_ids"] = json!([{"partner_id":88}]);
                        row["end_time"] =
                            json!(if resource_fault == ResourceFault::MonitorDueOrder {
                                crate::dispatch_execute::tests::NOW - 1
                            } else {
                                crate::dispatch_execute::tests::NOW + 7200
                            });
                    }
                    frame(codec, 23800, &value)
                }
                13017 => {
                    if complete_daily_fixture.as_ref().is_some_and(|daily|daily.standalone_idle){
                        let lock=idle_receipt.with_extension("lock");let bytes=std::fs::read(&lock).unwrap();assert!(bytes.starts_with(b"rust-idle-"));
                        assert!(std::fs::OpenOptions::new().write(true).create_new(true).open(lock).is_err());
                    }
                    if matches!(
                        resource_fault,
                        ResourceFault::ComposeMonitorLostPool
                            | ResourceFault::AssignmentsMonitorLostPool
                    ) && composition_monitor
                    {
                        continue;
                    }
                    if initial_count > 1 {
                        match resource_fault {
                            ResourceFault::MonitorLostPool => continue,
                            ResourceFault::MonitorSourceAtPool => {
                                let mut bytes = std::fs::read(&source_path).unwrap();
                                bytes.push(b' ');
                                std::fs::write(&source_path, bytes).unwrap();
                            }
                            ResourceFault::MonitorLegacyAtPool => {
                                std::fs::write(&legacy_state,serde_json::to_vec(&json!({
                                    "schema":1,"enabled":false,"roles":{(&role_identity):{"maintenance_state":"blocked"}}
                                })).unwrap()).unwrap();
                            }
                            _ => {}
                        }
                    }
                    if resource_fault == ResourceFault::ComposeLegacyProbe {
                        let file = std::fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .open(legacy_state.with_extension("lock"))
                            .unwrap();
                        assert!(fs2::FileExt::try_lock_exclusive(&file).is_err());
                        assert!(std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(idle_receipt.with_extension("lock"))
                            .is_err());
                    }
                    if resource_fault == ResourceFault::ComposeLegacyAtIdle {
                        std::fs::write(
                            &legacy_state,
                            serde_json::to_vec(&json!({
                                "schema":1,"enabled":false,"roles":{(&role_identity):{
                                    "daily_blocked":{"hangji":"changed-during-idle-read"}
                                }}
                            }))
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    if resource_fault == ResourceFault::ComposeIdleReceiptAtRead {
                        std::fs::write(
                            &idle_receipt,
                            serde_json::to_vec(&json!({
                                "version":1,"role":[role_id,role_server],"pending":null
                            }))
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    if resource_fault == ResourceFault::ComposeIdleLockAtRead {
                        std::fs::write(idle_receipt.with_extension("lock"), b"foreign-owner")
                            .unwrap();
                    }
                    if resource_fault == ResourceFault::ComposeSourceAtIdle {
                        let mut raw = std::fs::read(&source_path).unwrap();
                        raw.push(b' ');
                        std::fs::write(&source_path, raw).unwrap();
                    }
                    let mut response = frame(
                        codec,
                        13017,
                        &json!({
                            "hook_time":if idle_claimed { 0 } else { 3600 },
                            "list":if initial_count>1 && resource_fault==ResourceFault::MonitorSnapshot {
                                json!([{"bid":7,"num":3210}])
                            } else if initial_count>1 && resource_fault==ResourceFault::MonitorBadPool {
                                json!([{"bid":7,"num":1},{"bid":7,"num":2}])
                            } else if composed && !idle_claimed { json!([{"bid":7,"num":2000}]) } else { json!([]) }
                        }),
                    );
                    if initial_count > 1 {
                        match resource_fault {
                            ResourceFault::MonitorTailPool => {
                                let mut body = codec::encode_fields(
                                    &codec.schema.recv["13017"],
                                    &json!({"hook_time":3600,"list":[]}),
                                    0,
                                )
                                .unwrap();
                                body.push(9);
                                response = codec::frame(13017, &body).unwrap();
                            }
                            ResourceFault::MonitorLateAssets => {
                                response.extend(frame(codec, 10302, &asset_value))
                            }
                            ResourceFault::MonitorLateOrders => {
                                response.extend(frame(codec, 23800, &list_value))
                            }
                            ResourceFault::MonitorDayAtPool => response.extend(frame(
                                codec,
                                1199,
                                &json!({"time":crate::dispatch_execute::tests::NOW+86400}),
                            )),
                            ResourceFault::MonitorUnrelated => {
                                response.extend(frame(codec, 10905, &json!({"world_lev":70})))
                            }
                            _ => {}
                        }
                    }
                    response
                }
                13018 => {
                    idle_claimed = true;
                    asset_value["energy"] = json!(asset_value["energy"].as_u64().unwrap() + 2000);
                    if resource_fault == ResourceFault::ComposeIdleUnknown||complete_daily_fixture.as_ref().is_some_and(|daily|daily.idle_unknown) {
                        Vec::new()
                    } else {
                        let mut frames = frame(codec, 10302, &asset_value);
                        frames.extend(frame(codec, 13018, &json!({"code":1,"msg":""})));
                        frames
                    }
                }
                23806 => {
                    let claimed = list_value["order_list"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|row| row["status"] == 3)
                        .map(|row| json!({"order_id":row["order_id"]}))
                        .collect::<Vec<_>>();
                    list_value["order_list"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|row| row["status"] != 3);
                    if resource_fault == ResourceFault::ComposeSourceAtClaim {
                        let mut raw = std::fs::read(&source_path).unwrap();
                        raw.push(b' ');
                        std::fs::write(&source_path, raw).unwrap();
                    }
                    if resource_fault == ResourceFault::ComposeClaimUnknown {
                        Vec::new()
                    } else {
                        frame(
                            codec,
                            23806,
                            &json!({"flag":1,"msg":"","order_list":claimed}),
                        )
                    }
                }
                23802 => {
                    mutation_count += 1;
                    mutated = true;
                    let mut position = 0;
                    let sent =
                        codec::decode_fields(&codec.schema.send["23802"], &body, &mut position, 0)
                            .unwrap();
                    assert_eq!(position, body.len());
                    let row = list_value["order_list"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .find(|row| row["order_id"] == sent["order_id"])
                        .unwrap();
                    row["status"] = json!(2);
                    row["end_time"] = json!(crate::dispatch_execute::tests::NOW as u32 + 3600);
                    row["assign_ids"] = sent["assign_ids"].clone();
                    let before = asset_value["energy"].as_u64().unwrap();
                    let cost = u64::from(intelligence)
                        + u64::from(
                            resource_fault == ResourceFault::WrongEnergy
                                || resource_fault == ResourceFault::SecondWriteWrongEnergy
                                    && mutation_count == 2,
                        );
                    asset_value["energy"] = json!(before - cost);
                    let mut frames = Vec::new();
                    if resource_fault == ResourceFault::EnergyOffset {
                        let mut lower = asset_value.clone();
                        lower["energy"] = json!(before - cost - 1);
                        frames.extend(frame(codec, 10302, &lower));
                    }
                    frames.extend(frame(codec, 10302, &asset_value));
                    frames.extend(frame(codec, 23802, &json!({"flag":1,"msg":""})));
                    if resource_fault == ResourceFault::StopCaretakerAfterWrite {
                        let store =
                            crate::care::runtime_store::Store::new(caretaker_path.clone()).unwrap();
                        let state = store.snapshot().unwrap();
                        store.set_enabled(state.revision.as_deref(), false).unwrap();
                    }
                    if resource_fault == ResourceFault::ComposeLegacyAfterWrite {
                        std::fs::write(
                            &legacy_state,
                            serde_json::to_vec(&json!({
                                "schema":1,"enabled":false,"roles":{(&role_identity):{
                                    "maintenance_state":"blocked"
                                }}
                            }))
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    frames
                }
                23804 => {
                    mutation_count += 1;
                    mutated = true;
                    let free = list_value["free_times"].as_u64().unwrap() < 2;
                    let ticket_refresh = !free && tickets > 0;
                    if free {
                        list_value["free_times"] =
                            json!(list_value["free_times"].as_u64().unwrap() + 1);
                    } else {
                        list_value["coin_times"] =
                            json!(list_value["coin_times"].as_u64().unwrap() + 1);
                    }
                    for row in list_value["order_list"].as_array_mut().unwrap() {
                        if row["status"] == 1 {
                            row["order_id"] = json!(row["order_id"].as_u64().unwrap() + 1000);
                            if resource_fault == ResourceFault::RefreshToAssignment {
                                row["order_bid"] = json!(10205);
                            }
                        }
                    }
                    let mut frames = Vec::new();
                    if ticket_refresh {
                        tickets -= 1;
                        if resource_fault != ResourceFault::MissingTicketDelta {
                            let mut delta = ticket(tickets);
                            delta["storage"] = json!(1);
                            delta["gemstones"] = json!([]);
                            delta["holy_eqm_attr"] = json!([]);
                            frames.extend(frame(codec, 10512, &json!({"item_list":[delta]})));
                        }
                    } else if !free {
                        let before = asset_value["gold"].as_u64().unwrap();
                        let cost = if resource_fault == ResourceFault::WrongDiamonds {
                            29
                        } else {
                            30
                        };
                        asset_value["gold"] = json!(before - cost);
                        if resource_fault == ResourceFault::DiamondOffset {
                            let mut lower = asset_value.clone();
                            lower["gold"] = json!(before - 60);
                            frames.extend(frame(codec, 10302, &lower));
                        }
                        frames.extend(frame(codec, 10302, &asset_value));
                    }
                    frames.extend(frame(codec, 23804, &json!({"flag":1,"msg":""})));
                    frames
                }
                _ => Vec::new(),
            };
            if !response.is_empty() && stream.write_all(&response).await.is_err() {
                break;
            }
            response.clear();
        }
    });
    let cancel = CancellationToken::new();
    let session = Session::connect(
        address,
        Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
        &cancel,
    )
    .await
    .unwrap();
    let clock = session.observe_clock(&cancel).await.unwrap();
    let now = clock.server_time(&session).unwrap();
    let scope = RunScope::from_native(&session, &selected, now, &clock).unwrap();
    let authority = fixture::selected(lease_root.path(), &prepared, &session, &scope, &clock);
    (
        Input {
            execution,
            source: imported_source,
            destination,
            _lease_root: lease_root,
            session,
            authority,
            rules,
            scope,
            commands,
            pushed,
            action,
            server,
        },
        prepared,
    )
}

impl Input {
    pub(super) async fn read_recovery_pair(
        mut self,
        mut other: Self,
        store: crate::care::runtime_store::Store,
        accounts: Vec<crate::accounts::Summary>,
    ) -> (FinishedBatch, FinishedBatch, crate::batch::Snapshot) {
        assert_eq!(accounts.len(), 2);
        let identities = accounts
            .iter()
            .map(|account| {
                let binding = account.primary_role.as_ref().unwrap();
                crate::spending::identity(
                    &account.account,
                    account.channel.id(),
                    binding.rid,
                    &binding.server_id,
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let accounts = accounts
            .into_iter()
            .map(|account| {
                let login = crate::accounts::LoginAccount {
                    account: zeroize::Zeroizing::new(account.account.clone()),
                    password: zeroize::Zeroizing::new("fixture-password".into()),
                    channel: account.channel,
                    binding: account.primary_role.clone(),
                };
                (account, login)
            })
            .collect();
        let held = vec![
            (
                self.session,
                self._lease_root.path().to_owned(),
                self.authority.account_lease.take().unwrap(),
                self.authority.role_lease.take().unwrap(),
            ),
            (
                other.session,
                other._lease_root.path().to_owned(),
                other.authority.account_lease.take().unwrap(),
                other.authority.role_lease.take().unwrap(),
            ),
        ];
        let state = crate::login::service::LoginService::recovery_multi_fixture(
            held,
            crate::batch::Request {
                accounts: crate::accounts::BatchSelection::fixture(accounts),
                mode: crate::batch::Mode::LoginOnly,
                concurrency: 12,
                keys: vec![],
                admission: self.execution.clone(),
            },
            store,
        )
        .await;
        (
            FinishedBatch {
                _source: self.source,
                destination: self.destination,
                commands: self.commands,
                identity: identities[0].clone(),
                server: self.server,
            },
            FinishedBatch {
                _source: other.source,
                destination: other.destination,
                commands: other.commands,
                identity: identities[1].clone(),
                server: other.server,
            },
            state,
        )
    }
    pub(super) async fn recover(
        self,
        original: crate::economic_callers::ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
    ) -> (
        Self,
        Result<crate::care::runtime_store::recovery::ReadResult, String>,
    ) {
        let Self {
            execution,
            source,
            destination,
            _lease_root,
            session,
            mut authority,
            rules,
            scope,
            commands,
            pushed,
            action,
            server,
        } = self;
        let (session, result) = crate::login::service::LoginService::dispatch_recovery_fixture(
            session,
            original,
            authority.admission.role().clone(),
            _lease_root.path(),
            authority.account_lease.take().unwrap(),
            authority.role_lease.take().unwrap(),
            prepared,
        )
        .await;
        (
            Self {
                execution,
                source,
                destination,
                _lease_root,
                session,
                authority,
                rules,
                scope,
                commands,
                pushed,
                action,
                server,
            },
            result,
        )
    }
    pub(super) async fn maintenance_batch(
        self,
        store: crate::care::runtime_store::Store,
        plan: &crate::care::planner::Plan,
        account: crate::accounts::Summary,
        denied: bool,
    ) -> (FinishedBatch, crate::batch::Snapshot) {
        self.caretaker_batch(store, Some(plan), account, denied)
            .await
    }
    pub(super) async fn read_recovery_batch(
        self,
        store: crate::care::runtime_store::Store,
        account: crate::accounts::Summary,
        denied: bool,
    ) -> (FinishedBatch, crate::batch::Snapshot) {
        self.caretaker_batch(store, None, account, denied).await
    }
    async fn caretaker_batch(
        mut self,
        store: crate::care::runtime_store::Store,
        plan: Option<&crate::care::planner::Plan>,
        account: crate::accounts::Summary,
        denied: bool,
    ) -> (FinishedBatch, crate::batch::Snapshot) {
        let login = crate::accounts::LoginAccount {
            account: zeroize::Zeroizing::new(account.account.clone()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: account.channel,
            binding: account.primary_role.clone(),
        };
        let binding = account.primary_role.as_ref().unwrap();
        let identity = crate::spending::identity(
            &account.account,
            account.channel.id(),
            binding.rid,
            &binding.server_id,
        )
        .unwrap();
        let state = crate::login::service::LoginService::maintenance_batch_fixture(
            self.session,
            self._lease_root.path(),
            self.authority.account_lease.take().unwrap(),
            self.authority.role_lease.take().unwrap(),
            crate::batch::Request {
                accounts: crate::accounts::BatchSelection::fixture(vec![(account, login)]),
                mode: crate::batch::Mode::LoginOnly,
                concurrency: 1,
                keys: vec![],
                admission: self.execution.clone(),
            },
            store,
            plan,
            denied,
        )
        .await;
        (
            FinishedBatch {
                _source: self.source,
                destination: self.destination,
                commands: self.commands,
                identity,
                server: self.server,
            },
            state,
        )
    }
    pub(super) async fn public(
        self,
        keys: Vec<String>,
    ) -> (Self, Result<crate::tasks::Batch, String>) {
        // The public task coordinator starts after the ordinary login asset push.
        let native = crate::dispatch_execute::tests::Fixture::assignment(0);
        let assets = native.cache[1].data.clone().unwrap();
        let (sent, received) = std::sync::mpsc::channel();
        self.pushed
            .send((frame(Codec::bundled().unwrap(), 10302, &assets), sent))
            .unwrap();
        tokio::task::spawn_blocking(move || received.recv_timeout(Duration::from_secs(2)))
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while self.session.latest_assets().await.is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let Self {
            execution,
            source,
            destination,
            _lease_root,
            session,
            mut authority,
            rules,
            scope,
            commands,
            pushed,
            action,
            server,
        } = self;
        let (session, result) = crate::login::service::LoginService::dispatch_public_fixture(
            session,
            execution.clone(),
            authority.admission.role().clone(),
            _lease_root.path(),
            authority.account_lease.take().unwrap(),
            authority.role_lease.take().unwrap(),
            keys,
        )
        .await;
        (
            Self {
                execution,
                source,
                destination,
                _lease_root,
                session,
                authority,
                rules,
                scope,
                commands,
                pushed,
                action,
                server,
            },
            result,
        )
    }

    pub(super) async fn composed(self, entry: Entry) -> (Self, crate::free_rewards::ResultSummary) {
        let (input, result) = self.composed_observed(entry).await;
        (input, result.summary)
    }
    pub(super) async fn composed_observed(
        self,
        entry: Entry,
    ) -> (Self, crate::login::service::DispatchRun) {
        self.reserved_composed(entry, None).await
    }
    pub(super) async fn reserved_composed(
        self,
        entry: Entry,
        prepared: Option<Box<crate::economic_callers::dispatch_plan::read_admission::PreparedRead>>,
    ) -> (Self, crate::login::service::DispatchRun) {
        let guard = prepared.as_ref().and_then(|selected| selected.account_guard().cloned());
        self.composed_with_account(entry, prepared, guard).await
    }
    pub(super) async fn account_composed(
        self,
        entry: Entry,
        prepared: &crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
    ) -> (Self, crate::login::service::DispatchRun) {
        assert_ne!(entry, Entry::Maintenance);
        self.composed_with_account(entry, None, prepared.account_guard().cloned()).await
    }
    async fn composed_with_account(
        self,
        entry: Entry,
        prepared: Option<Box<crate::economic_callers::dispatch_plan::read_admission::PreparedRead>>,
        account_guard: Option<crate::accounts::AccountGuard>,
    ) -> (Self, crate::login::service::DispatchRun) {
        let Self {
            execution,
            source,
            destination,
            _lease_root,
            session,
            mut authority,
            rules,
            scope,
            commands,
            pushed,
            action,
            server,
        } = self;
        let role = authority.admission.role().clone();
        let (session, result) = crate::login::service::LoginService::dispatch_composition_fixture(
            session,
            execution.clone(),
            role,
            _lease_root.path(),
            authority.account_lease.take().unwrap(),
            authority.role_lease.take().unwrap(),
            entry,
            prepared,
            account_guard,
        )
        .await;
        (
            Self {
                execution,
                source,
                destination,
                _lease_root,
                session,
                authority,
                rules,
                scope,
                commands,
                pushed,
                action,
                server,
            },
            result,
        )
    }
    pub(super) async fn before(&self) -> Result<BeforeRead, Error> {
        self.session
            .capture_dispatch_before(
                self.authority.admission.clone(),
                self.rules.clone(),
                &self.authority.cancel,
            )
            .await
    }

    pub(super) async fn assignment(&self, before: &BeforeRead) -> (Draft, WireBinding, Packet) {
        let (draft, binding) = self.prepared_assignment(before).await;
        let guard = binding.guard();
        let assets = self.session.latest_assets().await;
        let cursor = self.session.cached().await.last().unwrap().sequence;
        // Test-only preparation. Production write authority is not implemented in this owner.
        guard.record_wire_assets(cursor, assets.as_ref()).unwrap();
        let body = draft
            .read_expected_body(Codec::bundled().unwrap())
            .unwrap();
        let command = draft.kind().command();
        let ack = self
            .session
            .request_raw(
                RequestSpec {
                    command,
                    expected: command,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(2),
                },
                body,
                &self.authority.cancel,
            )
            .await
            .unwrap();
        (draft, binding, ack)
    }

    pub(super) async fn prepared_assignment(&self, before: &BeforeRead) -> (Draft, WireBinding) {
        let draft = match Draft::next(
            before.saved.plan(),
            &before.saved.plan().remaining(),
            &before.context,
            &self.rules,
            u32::try_from(
                crate::dispatch_execute::bag::ticket_quantity(before.bag.page()).unwrap(),
            )
            .unwrap(),
        )
        .unwrap()
        {
            crate::dispatch_execute::Next::Action(draft) => draft,
            _ => panic!("Expected a test dispatch action"),
        };
        assert_eq!(draft.kind(), self.action);
        let guard = self
            .scope
            .prepare(
                &self.session,
                &Constraints::role_day(),
                &self.authority.cancel,
            )
            .await
            .unwrap();
        let binding = WireBinding::capture(&draft, &guard).unwrap();
        (draft, binding)
    }

    pub(super) fn no_business_files(&self) {
        assert!(!self.source.path().join("diamond_spending.sqlite3").exists());
        assert!(!self
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
        assert!(!self
            .destination
            .path()
            .join("run-history-v1.sqlite3")
            .exists());
    }

    pub(super) async fn close(self) {
        self.session.close().await;
        self.server.await.unwrap();
    }
}

#[path = "stonedun_clock_dispatch_fixture.rs"]
pub(crate) mod stonedun_clock_fixture;


// The original RuntimeStore persists encrypted events and a protected anchor.
// Its legacy checkpoint may remain absent. Compare the entire original sibling
// set, preserving absence as well as bytes, without creating any checkpoint.
pub(super) fn complete_daily_runtime_bytes(path:&std::path::Path)->std::collections::BTreeMap<&'static str,Option<Vec<u8>>>{
    assert_eq!(path.file_name().and_then(|name|name.to_str()),Some("caretaker.protected"));
    let parent=path.parent().unwrap();
    let mut bytes=std::collections::BTreeMap::new();
    for name in["caretaker.protected","caretaker-events.sqlite3","caretaker-journal.protected","caretaker-events.sqlite3-journal","caretaker-events.sqlite3-wal","caretaker-events.sqlite3-shm"]{
        let raw=match std::fs::read(parent.join(name)){
            Ok(raw)=>Some(raw),Err(cause)if cause.kind()==std::io::ErrorKind::NotFound=>None,
            Err(cause)=>panic!("Original runtime sibling {name} could not be read: {cause}"),
        };bytes.insert(name,raw);
    }
    assert!(bytes["caretaker-events.sqlite3"].as_ref().is_some_and(|raw|!raw.is_empty()));
    assert!(bytes["caretaker-journal.protected"].as_ref().is_some_and(|raw|!raw.is_empty()));
    bytes
}

pub(super) struct CompleteJointFixtureResult{
    pub(super) dispatch:Result<crate::login::service::CompleteDailyStepRun,String>,
    pub(super) hangji:Option<Result<crate::login::service::CompleteDailyStepRun,String>>,
    pub(super) reported_dispatch:bool,pub(super) reported_hangji:bool,pub(super) still_pending:bool,pub(super) proof_valid_before:bool,pub(super) proof_valid_after:bool,pub(super) hangji_native_at:Option<i64>,pub(super) last_native_at:Option<i64>,pub(super) restart_preserves_pending:bool,pub(super) next_day_does_not_reserve:bool,pub(super) alias_cannot_rebind:bool,pub(super) idle_lock_released_after_settlement:bool,pub(super) replacement_pending_preserved:bool,
}
impl Input{
    pub(super) async fn manual_daily_joint(
        mut self,
        guard: crate::accounts::AccountGuard,
        refresh_diamonds: bool,
        unknown: bool,
    ) -> (Self, Result<crate::login::service::CompleteDailyStepRun, String>) {
        let role = self.authority.admission.role().clone();
        let owner = crate::care::runtime_store::daily190::DailyRole190::manual(
            &self.execution, guard.clone(), "account", "gjx", &role, self.session.scope_nonce(),
            crate::dispatch_execute::tests::NOW, refresh_diamonds,
        ).unwrap();
        let (session, (dispatch, hangji)) = crate::login::service::LoginService::dispatch_joint_complete_v8_fixture(
            self.session, self.execution.clone(), role, self._lease_root.path(),
            self.authority.account_lease.take().unwrap(), self.authority.role_lease.take().unwrap(),
            guard, owner.clone(), unknown,
        ).await;
        self.session = session;
        assert_eq!(owner.complete_step_reported_v8("dispatch").unwrap().is_some(), !unknown);
        assert_eq!(owner.complete_step_reported_v8("hangji").unwrap().is_some(), !unknown);
        if unknown {
            assert!(hangji.is_none());
        } else {
            assert!(!hangji.unwrap().unwrap().pending);
        }
        assert_eq!(owner.close_manual().is_ok(), !unknown);
        (self, dispatch)
    }

    pub(super) async fn complete_daily_joint(mut self,accounts:crate::accounts::BatchSelection,store:&crate::accounts::Store,expect_unknown:bool,terminal_fault:u8)->(Self,CompleteJointFixtureResult){
        let role=self.authority.admission.role().clone();let all=store.snapshot().unwrap();let saved=crate::settings::Store::new(self.destination.path().join("settings.protected")).snapshot().unwrap();
        let runtime=crate::care::runtime_store::Store::new(self.destination.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();let before=runtime.snapshot().unwrap();
        let original=self.execution.daily_complete_original().unwrap();let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,crate::dispatch_execute::tests::NOW,&original).unwrap().unwrap();
        let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&accounts).unwrap();let bound=runtime.bind_daily190(&reservation,&plan,&self.execution,&accounts).unwrap();
        let identity=crate::spending::identity("account","gjx",role.rid,&role.server_id).unwrap();let guard=accounts.guard_for(&all.accounts[0].id).unwrap().unwrap();let owner=bound.select(guard.clone(),"account","gjx",&role).unwrap();
        for key in owner.complete_keys_v8().unwrap().to_vec().iter().take_while(|key|key.as_str()!="dispatch"){owner.complete_step_not_started_v8(key).unwrap();}
        if terminal_fault==3{crate::login::service::dispatch_daily_v8::set_after_dispatch_fixture(Box::new(|cancel|cancel.cancel()));}
        if terminal_fault==4{let source=self.source.path().join("task_params.json");crate::login::service::dispatch_daily_v8::set_after_dispatch_fixture(Box::new(move |_|{let raw=std::fs::read(&source).unwrap();let retained=source.with_extension("retained-original");std::fs::rename(&source,&retained).unwrap();std::fs::write(&source,&raw).unwrap();assert_eq!(std::fs::read(retained).unwrap(),raw);}));}
        if terminal_fault==5||terminal_fault==6{
            let folder=self.source.path().to_path_buf();let journal=crate::receipts::Journal::new(&self.destination.path().join("free-rewards-v1.sqlite3"));let identity=identity.clone();let rid=role.rid;let server=role.server_id.clone();
            crate::login::service::dispatch_daily_v8::set_after_dispatch_fixture(Box::new(move |_|{
                let escaped=serde_json::to_string(&server).unwrap();let digest=format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(format!("[{rid}, {escaped}]").as_bytes()));
                let receipt=folder.join("idle_reward_receipts").join(format!("{digest}.json"));let lock=receipt.with_extension("lock");assert!(lock.is_file());
                assert!(crate::legacy_idle::Guard::acquire(&folder,rid,&server,journal,&identity).is_err());
                if terminal_fault==5{std::fs::write(&lock,b"foreign-replaced-owner").unwrap();}
                else{std::fs::write(&receipt,serde_json::to_vec(&json!({"version":1,"role":[rid,server],"pending":{"command":13018,"day":1,"pool":{"hook_time":600,"list":[{"bid":7,"num":1}]}}})).unwrap()).unwrap();}
            }));
        }
        #[cfg(all(test,windows))] crate::transport::arena235::begin_cost235_test();
        let(session,result)=crate::login::service::LoginService::dispatch_joint_complete_v8_fixture(self.session,self.execution.clone(),role.clone(),self._lease_root.path(),self.authority.account_lease.take().unwrap(),self.authority.role_lease.take().unwrap(),guard,owner.clone(),expect_unknown).await;
        #[cfg(all(test,windows))] crate::transport::arena235::report_cost235_test();
        self.session=session;
        let hangji_native_at=owner.reported_native_time_for_test_v8("hangji").unwrap();
        let last_native_at=self.session.cached().await.iter().rev().find(|packet|packet.command==1199).and_then(|packet|packet.data.as_ref()).and_then(|value|value["time"].as_i64());
        let proof_valid_before=owner.recheck_reported_complete_prefix_v8().is_ok();
        let receipt_path=self.destination.path().join("free-rewards-v1.sqlite3");
        if terminal_fault==1{let db=rusqlite::Connection::open(&receipt_path).unwrap();let raw:String=db.query_row("SELECT after_json FROM dispatch_claim_receipts_v1 WHERE state='confirmed' AND before_json LIKE '%dispatch-mutation-original-v1%' LIMIT 1",[],|row|row.get(0)).unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();value["receipt_id"]=json!("00000000000000000000000000000000");db.execute("UPDATE dispatch_claim_receipts_v1 SET after_json=? WHERE after_json=?",rusqlite::params![serde_json::to_string(&value).unwrap(),raw]).unwrap();}
        if terminal_fault==2{let bytes=std::fs::read(&receipt_path).unwrap();let old=receipt_path.with_extension("retained-original");std::fs::rename(&receipt_path,&old).unwrap();std::fs::write(&receipt_path,&bytes).unwrap();assert_eq!(std::fs::read(old).unwrap(),bytes);}
        let proof_valid_after=owner.recheck_reported_complete_prefix_v8().is_ok();let reported_dispatch=owner.complete_step_reported_v8("dispatch").unwrap().is_some();let reported_hangji=owner.complete_step_reported_v8("hangji").unwrap().is_some();let still_pending=if terminal_fault==7{
            // Only unstarted remaining producers are explicitly interrupted.
            // No NotStarted record replaces either real dispatch/hangji fact.
            for key in owner.complete_keys_v8().unwrap().to_vec(){if owner.complete_step_reported_v8(&key).unwrap().is_none(){owner.complete_step_not_started_v8(&key).unwrap();}}
            assert!(!bound.settle(&reservation).unwrap().has_pending());false
        }else{bound.settle(&reservation).is_err()};
        let idle_lock_released_after_settlement=if terminal_fault==7{
            let held=crate::legacy_idle::Guard::acquire(self.source.path(),role.rid,&role.server_id,crate::receipts::Journal::new(&receipt_path),&identity).unwrap();held.check(role.rid,&role.server_id).unwrap();drop(held);true
        }else{false};
        let replacement_pending_preserved=if expect_unknown{
            let settings=crate::settings::Store::new(self.destination.path().join("settings.protected"));let saved=settings.snapshot().unwrap();
            let protected=std::fs::read(self.destination.path().join("settings.protected")).unwrap();let receipts=std::fs::read(&receipt_path).unwrap();
            let target=tempfile::tempdir().unwrap();for key in["task_params.json","gui_state.json","unattended_settings.json","daily_presets.json","task_param_presets.json"]{let from=self.source.path().join(key);if from.exists(){std::fs::copy(from,target.path().join(key)).unwrap();}}
            let switched=settings.import_folder(saved.revision.as_deref(),target.path()).err().expect("Original native pending must refuse source switch");assert!(switched.contains("pending blocks"),"{switched}");
            let update=settings.guildboss_replacement_guard().err().expect("Original native pending must refuse replacement");assert!(update.contains("pending blocks"),"{update}");
            assert_eq!(std::fs::read(self.destination.path().join("settings.protected")).unwrap(),protected);assert_eq!(std::fs::read(&receipt_path).unwrap(),receipts);true
        }else{false};
        let runtime_path=self.destination.path().join("caretaker.protected");let runtime_bytes=complete_daily_runtime_bytes(&runtime_path);
        let reopened=crate::care::runtime_store::Store::new(runtime_path.clone()).unwrap();let reopened_state=reopened.snapshot().unwrap();
        let restart_preserves_pending=reopened_state.has_pending()&&reopened.reserve_selected(reopened_state.revision.as_deref(),&plan,&accounts).is_err();
        let following=reopened_state.ledger.plan_native_complete_v8(&all.accounts,&saved.care,crate::dispatch_execute::tests::NOW+86400,&original);
        let next_day_does_not_reserve=if terminal_fault==7{false}else{match following{Ok(Some(next))=>reopened.reserve_selected(reopened_state.revision.as_deref(),&next,&accounts).is_err(),Ok(None)|Err(_)=>true}};
        assert_eq!(complete_daily_runtime_bytes(&runtime_path),runtime_bytes);
        let alias_root=tempfile::tempdir().unwrap();let alias_store=crate::accounts::Store::new(alias_root.path().join("alias.protected"));
        let mut alias=crate::accounts::NewAccount::temporary("same-role-alias".into(),"fixture-password".into(),crate::login::Channel::Gjx);alias.binding=Some(crate::accounts::Binding{rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone()});
        let alias_saved=alias_store.add(None,alias).unwrap();let alias_selection=alias_store.select_batch(alias_saved.revision.as_deref(),&[alias_saved.accounts[0].id.clone()]).unwrap();let alias_guard=alias_selection.guard_for(&alias_saved.accounts[0].id).unwrap().unwrap();
        let alias_cannot_rebind=bound.select(alias_guard,"same-role-alias","gjx",&role).is_err();
        assert_eq!(complete_daily_runtime_bytes(&runtime_path),runtime_bytes);
        assert_eq!(plan.daily_native_keys315(&identity).unwrap().iter().filter(|key|["dispatch","hangji"].contains(&key.as_str())).count(),2);
        (self,CompleteJointFixtureResult{dispatch:result.0,hangji:result.1,reported_dispatch,reported_hangji,still_pending,proof_valid_before,proof_valid_after,hangji_native_at,last_native_at,restart_preserves_pending,next_day_does_not_reserve,alias_cannot_rebind,idle_lock_released_after_settlement,replacement_pending_preserved})
    }
}

pub(super) struct StandaloneHangjiFixtureResult{pub(super) run:Result<crate::login::service::CompleteDailyStepRun,String>,pub(super) reported:bool,pub(super) prefix_valid:bool,pub(super) idle_lock:std::path::PathBuf,pub(super) restart_refuses:bool}
impl Input{
    pub(super) async fn complete_standalone_hangji(mut self,accounts:crate::accounts::BatchSelection,store:&crate::accounts::Store,foreign_lock:bool)->(Self,StandaloneHangjiFixtureResult){
        let role=self.authority.admission.role().clone();let all=store.snapshot().unwrap();let saved=crate::settings::Store::new(self.destination.path().join("settings.protected")).snapshot().unwrap();
        let runtime_path=self.destination.path().join("caretaker.protected");let runtime=crate::care::runtime_store::Store::new(runtime_path.clone()).unwrap();runtime.set_enabled(None,true).unwrap();let before=runtime.snapshot().unwrap();
        let original=self.execution.daily_complete_original().unwrap();let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,crate::dispatch_execute::tests::NOW,&original).unwrap().unwrap();
        let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&accounts).unwrap();let bound=runtime.bind_daily190(&reservation,&plan,&self.execution,&accounts).unwrap();
        let identity=crate::spending::identity("account","gjx",role.rid,&role.server_id).unwrap();let guard=accounts.guard_for(&all.accounts[0].id).unwrap().unwrap();let owner=bound.select(guard.clone(),"account","gjx",&role).unwrap();
        let native_keys=plan.daily_native_keys315(&identity).unwrap();assert!(!native_keys.iter().any(|key|key=="dispatch"));assert!(native_keys.iter().any(|key|key=="hangji"));
        for key in owner.complete_keys_v8().unwrap().to_vec().iter().take_while(|key|key.as_str()!="hangji"){owner.complete_step_not_started_v8(key).unwrap();}
        let escaped=serde_json::to_string(&role.server_id).unwrap();let digest=format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(format!("[{}, {escaped}]",role.rid).as_bytes()));
        let idle_lock=self.source.path().join("idle_reward_receipts").join(format!("{digest}.lock"));
        if foreign_lock{std::fs::create_dir_all(idle_lock.parent().unwrap()).unwrap();std::fs::write(&idle_lock,b"original-python-owner").unwrap();}
        let(session,run)=crate::login::service::LoginService::standalone_hangji_complete_v8_fixture(self.session,self.execution.clone(),role,self._lease_root.path(),self.authority.account_lease.take().unwrap(),self.authority.role_lease.take().unwrap(),guard,owner.clone()).await;
        self.session=session;let reported=owner.complete_step_reported_v8("hangji").unwrap().is_some();let prefix_valid=owner.recheck_reported_complete_prefix_v8().is_ok();
        let raw=complete_daily_runtime_bytes(&runtime_path);let reopened=crate::care::runtime_store::Store::new(runtime_path.clone()).unwrap();let state=reopened.snapshot().unwrap();let restart_refuses=state.has_pending()&&reopened.reserve_selected(state.revision.as_deref(),&plan,&accounts).is_err();assert_eq!(complete_daily_runtime_bytes(&runtime_path),raw);
        (self,StandaloneHangjiFixtureResult{run,reported,prefix_valid,idle_lock,restart_refuses})
    }
}

#[cfg(all(test,windows))]
pub(crate) async fn joint_unknown_replacement_donor(idle:bool)->tempfile::TempDir{
    let accounts_root=tempfile::tempdir().unwrap();let accounts=crate::accounts::Store::new(accounts_root.path().join("accounts.protected"));let role=crate::dispatch_execute::tests::Fixture::assignment(0).context.role().clone();
    let mut row=crate::accounts::NewAccount::temporary("account".into(),"fixture-password".into(),crate::login::Channel::Gjx);row.binding=Some(crate::accounts::Binding{rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone()});let saved=accounts.add(None,row).unwrap();let selection=accounts.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();let guard=selection.guard_for(&saved.accounts[0].id).unwrap().unwrap();
    let mut care=crate::care::defaults();care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);for key in["gem","goldtouch","exploration"]{care[key]["enabled"]=json!(false);}care["dispatch"]["enabled"]=json!(true);care["dispatch"]["idle_enabled"]=json!(true);
    let rows=json!({"dispatch":{"max_orders":if idle{0}else{1},"refresh_max":0},"hangji":{"dry_run":false,"idle_headroom":0},"actchain":{"claim_passes":false,"claim_festival":false}});
    if idle{care["dispatch"]["idle_headroom"]=json!(0);}
    let input=Box::pin(complete_daily_input(rows,care,guard,idle,idle,!idle)).await;let(input,result)=Box::pin(input.complete_daily_joint(selection,&accounts,true,0)).await;
    assert!(result.replacement_pending_preserved);assert!(result.restart_preserves_pending);assert!(result.dispatch.unwrap().pending);assert_eq!(input.commands.lock().unwrap().iter().copied().filter(|cmd|matches!(cmd,13018|23806|23802|23804)).collect::<Vec<_>>(),if idle{vec![13018]}else{vec![23806]});let Input{destination,session,server,..}=input;session.close().await;server.await.unwrap();destination
}

#[path="dispatch_idle_confirm_fixture.rs"]
pub(crate) mod idle_confirm_wait;
