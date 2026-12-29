use super::*;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    codec::{self, Field},
    economic_callers::ExecutionAdmission,
    login::{
        gateway::Role,
        service::stonedun_read_admission::fixture::{self as selected, Authority},
        Channel,
    },
    settings::Store,
};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant as StdInstant,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: u32 = 1793621877;
const WAIT: Duration = Duration::from_secs(12);
const ACCOUNT: &str = "executor11";

struct SqlHook {
    phase: &'static str,
    callback: Box<dyn FnOnce(&Path)>,
}

thread_local! {
    static SQL_BOUNDARY: std::cell::RefCell<Option<SqlHook>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn sql_boundary(path: &Path, phase: &str) {
    let callback = SQL_BOUNDARY.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|hook| hook.phase == phase) {
            slot.take().map(|hook| hook.callback)
        } else {
            None
        }
    });
    if let Some(callback) = callback { callback(path); }
}

struct SqlBoundary;

impl Drop for SqlBoundary {
    fn drop(&mut self) {
        SQL_BOUNDARY.with(|slot| { slot.borrow_mut().take(); });
    }
}

fn sql_boundary_hook(
    phase: &'static str, callback: impl FnOnce(&Path) + 'static,
) -> SqlBoundary {
    SQL_BOUNDARY.with(|slot| {
        assert!(slot.borrow_mut().replace(SqlHook { phase, callback:Box::new(callback) }).is_none());
    });
    SqlBoundary
}

fn defaults(fields: &[Field]) -> Value {
    fields.iter().map(|field| {
        (field.name.clone(), match field.kind.as_str() {
            "string" => json!(""),
            "array" => json!([]),
            _ => json!(0),
        })
    }).collect()
}

fn frame(command: u16, patch: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let mut value = defaults(fields);
    value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    codec::frame(command, &codec::encode_fields(fields, &value, 0).unwrap()).unwrap()
}

fn role(vip: u32, rid: u32) -> Vec<u8> {
    role_at_level(vip, rid, 80)
}

fn role_at_level(vip: u32, rid: u32, level: u16) -> Vec<u8> {
    frame(10301, json!({
        "rid":rid,"srv_id":"ns_300","name":"Fixture","lev":level,
        "vip_lev":vip,"power":1,"max_power":1_000_000
    }))
}

fn wallet(gold: u32, red_gold: u32, coin: u32) -> Vec<u8> {
    frame(10302, json!({"lev":80,"gold":gold,"red_gold":red_gold,"coin":coin,"activity":1}))
}

fn gold(value: u32) -> Vec<u8> {
    frame(10305, json!({"assets":[{"label":3,"val":value}]}))
}

fn state(kind: u8, used: u8, passed: &[u32]) -> Value {
    json!({
        "list":(1..=6).map(|value| json!({
            "type":value,"day_num":if value == kind {used} else {0}
        })).collect::<Vec<_>>(),
        "pass_list":passed.iter().map(|id| json!({"id":id})).collect::<Vec<_>>()
    })
}

fn initialization() -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv["20027"];
    let objects = &fields.iter().find(|field| field.name == "objects").unwrap().fields;
    let mut own = defaults(objects);
    own["owner_id"] = json!(7);
    own["owner_srv_id"] = json!("ns_300");
    own["pos"] = json!(1);
    own["group"] = json!(1);
    own["hp"] = json!(18446744073709551600u64);
    own["hp_max"] = json!(18446744073709551615u64);
    own["camp_type"] = json!(-1);
    own["face_id"] = json!(-1);
    frame(20027, json!({
        "combat_type":14,"objects":[own],"current_wave":1,"total_wave":1
    }))
}

fn original_options(kind: u8) -> Value {
    json!({
        "star_full":kind == 6,"clear_free":true,"sweep":true,"do_challenge":true,
        "max_sweep":1,"dun_id":1,"dry_run":false,"wait_seconds":60,"types":[kind],
        "future":{"kept":[1,2,3],"source":"original-executor11"}
    })
}

fn explicit_care() -> Value {
    let mut care = crate::care::defaults();
    care["spending"]["day_limit"] = json!(100);
    care["spending"]["reserve"] = json!(100);
    care["spending"]["categories"]["stargod"] = json!(100);
    care
}

#[derive(Clone)]
struct Scenario {
    kind: u8,
    used: u8,
    other_used: Vec<(u8,u8)>,
    passed: Vec<u32>,
    challenge: bool,
    result: u8,
    vip: u32,
    level: u16,
    options: Value,
    care: Option<Value>,
}

impl Scenario {
    fn free_sweep() -> Self {
        Self {
            kind:1, used:0, other_used:vec![], passed:vec![101], challenge:false, result:1, vip:13, level:80,
            options:original_options(1), care:None,
        }
    }

    fn free_challenge(result: u8) -> Self {
        Self { passed:vec![], challenge:true, result, ..Self::free_sweep() }
    }

    fn paid() -> Self {
        Self {
            kind:6, used:2, other_used:vec![], passed:vec![601], challenge:false, result:1, vip:13, level:80,
            options:original_options(6), care:Some(explicit_care()),
        }
    }

    fn stage(&self) -> u32 {
        match self.kind { 1=>101,4=>201,2=>301,3=>401,5=>501,6=>601,_=>unreachable!() }
    }
    fn command(&self) -> u16 { if self.challenge { 13031 } else { 13032 } }
    fn paid_gold(&self) -> u32 { if self.kind == 6 && self.used >= 2 { 100 } else { 0 } }
    fn after_gold(&self) -> u32 { 10_000 - self.paid_gold() }
    fn full_state(&self, used: u8, passed: &[u32]) -> Value {
        let mut state = state(self.kind,used,passed);
        for (kind,used) in &self.other_used {
            let row = state["list"].as_array_mut().unwrap().iter_mut()
                .find(|row|row["type"] == *kind).unwrap();
            row["day_num"] = json!(used);
        }
        state
    }

    fn before(&self) -> Value { self.full_state(self.used, &self.passed) }

    fn after(&self) -> Value {
        let mut passed = self.passed.clone();
        if self.challenge && self.result == 1 { passed.push(self.stage()); }
        self.full_state(self.used + 1, &passed)
    }

    fn before_order(&self) -> Vec<u16> {
        let mut order = vec![1199,10300,13030];
        if self.challenge { order.push(20030); }
        order.push(1199);
        order
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    BeforeOnly,
    BeforeMoneyRoundTrip,
    BeforeForeignRole,
    EditBeforeFinal { account: bool },
    CancelBeforeFinal,
    AckLost,
    WrongSweepAck,
    MissingNativeDebit,
    HiddenDebitAndIncome,
    MissingPostState,
    WrongPostState,
    MissingNewWallet,
    TrailingMoney,
    PartialFinal,
    FinalClockRollback,
    RedGoldChanged,
    CoinDecreased,
    TranscriptOverflow,
    CancelAfterWire,
    DelayedAckDuringClock,
    OriginalDeadlineDuringBattle,
    SourceEditedAfterKnown,
}

#[derive(Clone, Debug)]
struct Request {
    command: u16,
    values: Value,
    body: Vec<u8>,
}

async fn request(peer: &mut TcpStream, signatures: &mut usize) -> Option<Request> {
    loop {
        let length = tokio::time::timeout(WAIT, peer.read_u32()).await.unwrap();
        let size = match length {
            Ok(size) => size as usize,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return None,
            Err(error) => panic!("native request length: {error}"),
        };
        assert!((2..=65536).contains(&size));
        let command = peer.read_u16().await.unwrap();
        let mut body = vec![0; size - 2];
        peer.read_exact(&mut body).await.unwrap();
        let codec = Codec::bundled().unwrap();
        let fields = codec.schema.send.get(&command.to_string())
            .unwrap_or_else(|| panic!("unexpected native command {command}"));
        let mut used = 0;
        let values = codec::decode_fields(fields, &body, &mut used, 0).unwrap();
        assert_eq!(used, body.len(), "native request must have no unparsed tail");
        if command == 1197 {
            *signatures += 1;
            continue;
        }
        return Some(Request { command, values, body });
    }
}

#[derive(Clone, Debug)]
struct Row {
    id: String,
    identity: String,
    kind: u8,
    attempt: u8,
    run: String,
    before: Value,
    state: String,
    handoff: Option<Value>,
    ack: Option<Value>,
    known: Option<Value>,
    known_raw: Option<String>,
    cost: Option<Value>,
    cost_raw: Option<String>,
    terminal: Option<Value>,
    debit: Option<String>,
}

fn read_rows(path: &Path) -> Vec<Row> {
    if !path.exists() { return vec![]; }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='stonedun_attempts_v1')",
        [], |row| row.get(0),
    ).unwrap();
    if !exists { return vec![]; }
    let mut statement = db.prepare(
        "SELECT id,identity,kind,attempt_index,run_owner,before_json,state,handoff_json,
        ack_json,known_json,cost_json,terminal_json,debit_id
        FROM stonedun_attempts_v1 ORDER BY rowid",
    ).unwrap();
    let rows = statement.query_map([], |row| {
        let before: String = row.get(5)?;
        let handoff: Option<String> = row.get(7)?;
        let ack: Option<String> = row.get(8)?;
        let known: Option<String> = row.get(9)?;
        let cost: Option<String> = row.get(10)?;
        let terminal: Option<String> = row.get(11)?;
        Ok(Row {
            id:row.get(0)?, identity:row.get(1)?, kind:row.get(2)?, attempt:row.get(3)?,
            run:row.get(4)?, before:serde_json::from_str(&before).unwrap(), state:row.get(6)?,
            handoff:handoff.map(|raw| serde_json::from_str(&raw).unwrap()),
            ack:ack.map(|raw| serde_json::from_str(&raw).unwrap()),
            known:known.as_deref().map(|raw| serde_json::from_str(raw).unwrap()),
            known_raw:known,
            cost:cost.as_deref().map(|raw| serde_json::from_str(raw).unwrap()),
            cost_raw:cost,
            terminal:terminal.map(|raw| serde_json::from_str(&raw).unwrap()),
            debit:row.get(12)?,
        })
    }).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
    rows
}

fn entries(path: &Path) -> Vec<(String, i64, Option<i64>, i64, String)> {
    if !path.exists() { return vec![]; }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",
        [], |row| row.get(0),
    ).unwrap();
    if !exists { return vec![]; }
    let mut statement = db.prepare("SELECT category,reserved,spent,income,state FROM entries ORDER BY rowid").unwrap();
    let rows = statement.query_map([], |row| {
        Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?))
    }).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
    rows
}

fn pending_before_peer_ack(path: &Path, scenario: &Scenario, outgoing: &Request) -> Row {
    let rows = read_rows(path);
    assert!(!rows.is_empty(), "the original pending must already be durable before peer action receipt");
    assert_eq!(rows.iter().filter(|row|row.terminal.is_none()).count(),1);
    assert!(rows.iter().take(rows.len()-1).all(|row|row.state == "complete"));
    let row = rows.into_iter().last().unwrap();
    assert_eq!(row.state, "handed");
    assert!(row.handoff.is_some());
    assert!(row.ack.is_none() && row.known.is_none() && row.cost.is_none() && row.terminal.is_none());
    assert_eq!(row.kind, scenario.kind);
    assert_eq!(row.attempt, scenario.used + 1);
    assert_eq!(row.identity, crate::spending::identity(ACCOUNT, "gjx", 7, "ns_300").unwrap());
    assert!(!uuid::Uuid::parse_str(&row.run).unwrap().is_nil());
    assert_eq!(row.before["attempt_owner"].as_str().unwrap().replace('-', ""), row.id);
    assert_eq!(row.before["run_owner"], row.run);
    assert_eq!(row.before["origin"]["saved_options"]["future"], scenario.options["future"]);
    assert_eq!(row.before["origin"]["rid"], 7);
    assert_eq!(row.before["origin"]["server"], "ns_300");
    assert_eq!(row.before["proposal"]["round"], 0);
    assert_eq!(outgoing.command, scenario.command());
    assert_eq!(outgoing.values, json!({"id":scenario.stage()}));
    assert_eq!(row.before["request_body"], json!(outgoing.body));
    assert_eq!(outgoing.body, Codec::bundled().unwrap()
        .encode(outgoing.command, &outgoing.values).unwrap());
    if scenario.paid_gold() == 0 {
        assert!(row.debit.is_none());
        assert!(entries(path).is_empty());
    } else {
        assert!(row.debit.is_some());
        assert_eq!(entries(path), vec![("stargod".into(),100,None,0,"pending".into())]);
    }
    row
}

struct HeldLock {
    started: StdInstant,
    released: Arc<AtomicBool>,
    worker: std::thread::JoinHandle<()>,
}

fn hold_original_sql_lock(path: PathBuf, constraints: &Constraints) -> HeldLock {
    let mut constraints = constraints.clone();
    let (acquired, wait) = std::sync::mpsc::channel();
    let released = Arc::new(AtomicBool::new(false));
    let done = released.clone();
    let worker = std::thread::spawn(move || {
        let db = Connection::open(path).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let started = StdInstant::now();
        acquired.send(started).unwrap();
        std::thread::sleep(Duration::from_millis(350));
        db.execute_batch("COMMIT").unwrap();
        done.store(true, Ordering::SeqCst);
    });
    let started = wait.recv_timeout(WAIT).unwrap();
    constraints.bound_deadline(Instant::now() + Duration::from_millis(80));
    HeldLock { started, released, worker }
}

#[derive(Default)]
struct Served {
    requests: Vec<Request>,
    signatures: usize,
    pending: Vec<Row>,
    known_before_edit: Option<String>,
}

impl Served {
    fn commands(&self) -> Vec<u16> { self.requests.iter().map(|row|row.command).collect() }
    fn actions(&self) -> usize {
        self.requests.iter().filter(|row| matches!(row.command,13031|13032)).count()
    }
    fn controls(&self) -> Vec<u16> {
        self.requests.iter().filter(|row| matches!(row.command,20001|20028|20019|20005))
            .map(|row|row.command).collect()
    }
}

struct PeerContext {
    source: PathBuf,
    accounts: PathBuf,
    journal: PathBuf,
    constraints: Constraints,
    cancel: CancellationToken,
    native_started: Instant,
}

impl PeerContext {
    fn clock(&self) -> Vec<u8> {
        frame(1199, json!({"time":NOW + self.native_started.elapsed().as_secs() as u32}))
    }

    fn edit(&self, account: bool) {
        let path = if account { self.accounts.clone() } else { self.source.join("task_params.json") };
        let mut bytes = fs::read(&path).unwrap();
        bytes.push(b' ');
        fs::write(path, bytes).unwrap();
    }
}

async fn serve(
    peer: &mut TcpStream, scenario: &Scenario, fault: Fault, mut context: PeerContext,
    finished: &mut oneshot::Receiver<()>,
) -> Served {
    let mut served = Served::default();
    let mut before_index = 0;
    let before_order = scenario.before_order();
    let mut action_seen = false;
    let mut post_seen = false;
    let mut post_clocks = 0;
    let mut endpoint_seen = false;
    let mut controls = 0;
    let mut delayed_ack = None;
    loop {
        let next = tokio::select! {
            biased;
            _ = &mut *finished => break,
            next = request(peer, &mut served.signatures) => next,
        };
        let Some(outgoing) = next else { break };
        served.requests.push(outgoing.clone());
        if before_index < before_order.len() {
            assert_eq!(outgoing.command, before_order[before_index], "fixed original BEFORE query order");
            assert!(outgoing.body.is_empty());
            let final_before = before_index + 1 == before_order.len();
            let mut bytes = match outgoing.command {
                1199 => context.clock(),
                10300 => {
                    let mut bytes = role(scenario.vip, 7);
                    bytes.extend(wallet(10_000,0,5000));
                    bytes
                }
                13030 => frame(13030, scenario.before()),
                20030 => frame(20030, json!({"is_in_combat":0})),
                _ => unreachable!(),
            };
            if outgoing.command == 13030 && fault == Fault::BeforeMoneyRoundTrip {
                bytes.extend(gold(9900));
                bytes.extend(gold(10000));
            }
            if final_before {
                match fault {
                    Fault::BeforeForeignRole => bytes.extend(role(scenario.vip, 8)),
                    Fault::EditBeforeFinal { account } => context.edit(account),
                    Fault::CancelBeforeFinal => context.cancel.cancel(),
                    _ => {}
                }
            }
            before_index += 1;
            peer.write_all(&bytes).await.unwrap();
            continue;
        }
        match outgoing.command {
            13031 | 13032 => {
                assert_ne!(fault, Fault::BeforeOnly, "a non-consuming invocation sent a gameplay action");
                assert!(!action_seen, "one original single-attempt cannot send a second action");
                action_seen = true;
                served.pending.push(pending_before_peer_ack(&context.journal, scenario, &outgoing));
                if fault == Fault::AckLost {
                    peer.shutdown().await.unwrap();
                    break;
                }
                if fault == Fault::CancelAfterWire { context.cancel.cancel(); }
                let mut bytes = Vec::new();
                if scenario.paid_gold() != 0 && fault != Fault::MissingNativeDebit {
                    bytes.extend(gold(scenario.after_gold()));
                }
                if fault == Fault::HiddenDebitAndIncome {
                    bytes.extend(gold(scenario.after_gold() - 100));
                    bytes.extend(gold(scenario.after_gold()));
                }
                if fault == Fault::TranscriptOverflow {
                    for _ in 0..=HISTORY_FRAMES {
                        bytes.extend(codec::frame(65000, &[]).unwrap());
                    }
                }
                let mut ack = json!({"code":1,"msg":""});
                if !scenario.challenge {
                    ack["id"] = json!(scenario.stage() + u32::from(fault == Fault::WrongSweepAck));
                }
                let native_ack = frame(scenario.command(),ack);
                if fault == Fault::DelayedAckDuringClock {
                    assert!(!scenario.challenge);
                    delayed_ack = Some(native_ack);
                    // The original final-BEFORE sample precedes the actual action.
                    // Wake its already-pending read only after that sample is older
                    // than MutationPreparation's strict nine-second reuse limit.
                    tokio::time::sleep(Duration::from_millis(9100)).await;
                    if bytes.is_empty() { bytes.extend(gold(scenario.after_gold())); }
                    peer.write_all(&bytes).await.unwrap();
                    continue;
                }
                bytes.extend(native_ack);
                if scenario.challenge {
                    if fault == Fault::OriginalDeadlineDuringBattle {
                        context.constraints.bound_deadline(Instant::now() + Duration::from_millis(80));
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                    bytes.extend(initialization());
                }
                peer.write_all(&bytes).await.unwrap();
            }
            20001 => {
                assert!(action_seen && scenario.challenge);
                assert_eq!(controls, 0);
                assert!(outgoing.body.is_empty());
                controls = 1;
                let mut bytes = frame(20001, json!({"code":1,"msg":""}));
                bytes.extend(frame(20002, json!({"combat_type":14,"action_count":1})));
                peer.write_all(&bytes).await.unwrap();
            }
            20019 => {
                assert_eq!(controls, 1);
                assert!(outgoing.body.is_empty());
                controls = 2;
                peer.write_all(&frame(20004, json!({"combat_type":14,"action_count":1}))).await.unwrap();
            }
            20005 => {
                assert_eq!(controls, 2);
                assert!(outgoing.body.is_empty());
                controls = 3;
                peer.write_all(&frame(20006, json!({"combat_type":14,"result":scenario.result}))).await.unwrap();
            }
            13030 => {
                assert!(action_seen && !post_seen);
                if scenario.challenge { assert_eq!(controls, 3); }
                assert!(outgoing.body.is_empty());
                post_seen = true;
                if fault == Fault::MissingPostState {
                    peer.write_all(&codec::frame(65000, &[]).unwrap()).await.unwrap();
                    peer.shutdown().await.unwrap();
                    break;
                }
                let after = if fault == Fault::WrongPostState { scenario.before() } else { scenario.after() };
                peer.write_all(&frame(13030, after)).await.unwrap();
            }
            1199 if action_seen && !post_seen => {
                assert_eq!(fault,Fault::DelayedAckDuringClock);
                assert!(outgoing.body.is_empty());
                let mut bytes = delayed_ack.take().expect("the unique original ACK is still held by peer");
                bytes.extend(context.clock());
                peer.write_all(&bytes).await.unwrap();
            }
            1199 if post_seen => {
                assert!(outgoing.body.is_empty());
                post_clocks += 1;
                if fault == Fault::SourceEditedAfterKnown && post_clocks == 2 {
                    let rows = read_rows(&context.journal);
                    assert_eq!(rows.len(), 1);
                    assert_eq!(rows[0].state, "known");
                    assert!(rows[0].ack.is_some());
                    served.known_before_edit = rows[0].known_raw.clone();
                    assert!(served.known_before_edit.is_some());
                    context.edit(false);
                }
                let mut bytes = context.clock();
                if endpoint_seen {
                    assert!(post_clocks >= 3);
                    match fault {
                        Fault::TrailingMoney => bytes.extend(gold(scenario.after_gold())),
                        Fault::PartialFinal => bytes.extend([0,0]),
                        Fault::FinalClockRollback => {
                            bytes = frame(1199, json!({"time":NOW + 100}));
                            bytes.extend(context.clock());
                        }
                        _ => {}
                    }
                }
                peer.write_all(&bytes).await.unwrap();
            }
            10300 if post_seen => {
                assert!(post_clocks >= 2 && !endpoint_seen);
                assert!(outgoing.body.is_empty());
                endpoint_seen = true;
                if fault == Fault::MissingNewWallet {
                    peer.write_all(&role(scenario.vip,7)).await.unwrap();
                    peer.shutdown().await.unwrap();
                    break;
                }
                let bytes = match fault {
                    Fault::RedGoldChanged => {
                        let mut bytes = frame(10305, json!({"assets":[{"label":4,"val":1}]}));
                        bytes.extend(wallet(scenario.after_gold(),1,5000));
                        bytes
                    }
                    Fault::CoinDecreased => {
                        let mut bytes = frame(10305, json!({"assets":[{"label":1,"val":4999}]}));
                        bytes.extend(wallet(scenario.after_gold(),0,4999));
                        bytes
                    }
                    // A resource endpoint deliberately sends NEW10302 only.
                    _ => wallet(scenario.after_gold(),0,5000),
                };
                peer.write_all(&bytes).await.unwrap();
            }
            command => panic!("unexpected post-BEFORE native command {command}"),
        }
    }
    served
}

struct Fixture {
    session: Session,
    actor: Actor,
    peer: TcpStream,
    authority: Authority,
    source: PathBuf,
    account_path: PathBuf,
    protected_path: PathBuf,
    journal: PathBuf,
    constraints: Constraints,
    native_started: Instant,
    scenario: Scenario,
    _store: Store,
    root: tempfile::TempDir,
}

impl Fixture {
    async fn new(scenario: Scenario) -> Self {
        Self::with_source(scenario, false).await
    }

    async fn with_source(scenario: Scenario, workspace: bool) -> Self {
        Box::pin(Self::with_role_budget(scenario, workspace, None)).await
    }

    async fn with_role_budget(scenario: Scenario, workspace: bool, role_budget: Option<Value>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let protected_path = root.path().join(if workspace { "settings-v1.protected" } else { "settings.protected" });
        let store = Store::new(protected_path.clone());
        let (source, saved) = if workspace {
            let created = store.create_local_workspace(None).unwrap();
            let mut row = scenario.options.as_object().unwrap().clone();
            for key in ["types", "wait_seconds", "future"] { row.remove(key); }
            let saved = store.save_task(created.revision.as_deref(), "stonedun", Value::Object(row)).unwrap();
            let saved = match &scenario.care {
                Some(care) => store.save_care(saved.revision.as_deref(), None, care.clone()).unwrap(),
                None => saved,
            };
            let saved = match role_budget {
                Some(care) => {
                    let identity = crate::spending::identity(ACCOUNT, "gjx", 7, "ns_300").unwrap();
                    store.save_care(saved.revision.as_deref(), Some(&identity), care).unwrap()
                }
                None => saved,
            };
            (store.legacy_source().unwrap().unwrap(), saved)
        } else {
            let source = root.path().join("original-legacy");
            fs::create_dir(&source).unwrap();
            fs::write(source.join("task_params.json"),
                serde_json::to_vec(&json!({"stonedun":scenario.options})).unwrap()).unwrap();
            if let Some(care) = &scenario.care {
                fs::write(source.join("unattended_settings.json"), serde_json::to_vec(care).unwrap()).unwrap();
            }
            let saved = store.import_folder(None, &source).unwrap();
            (source, saved)
        };
        let account_path = root.path().join(if workspace { "accounts-v1.json" } else { "accounts.json" });
        let accounts = AccountStore::new(account_path.clone());
        let mut account = NewAccount::temporary(
            ACCOUNT.into(), "executor11-temporary-secret".into(), Channel::Gjx,
        );
        account.binding = Some(Binding { rid:7,server_id:"ns_300".into(),name:"Fixture".into() });
        let saved_accounts = accounts.add(None, account).unwrap();
        let id = saved_accounts.accounts[0].id.clone();
        let saved_accounts = if workspace {
            let mut alias = NewAccount::temporary(
                "executor11-local-alias".into(), "synthetic-local-alias".into(), Channel::Gjx,
            );
            alias.binding = Some(Binding { rid:7,server_id:"ns_300".into(),name:"Fixture".into() });
            accounts.add(saved_accounts.revision.as_deref(), alias).unwrap()
        } else {
            saved_accounts
        };
        let guard = accounts.select_batch(saved_accounts.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap().guard_for(&id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(
            &store, saved.revision.as_deref(), &root.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let (session, mut actor, mut peer, scope, _) =
            crate::transport::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(600);
        peer.write_all(&role_at_level(scenario.vip, 7, scenario.level)).await.unwrap();
        tokio::time::timeout(WAIT, actor.stream.readable()).await.unwrap().unwrap();
        actor.drain_scope_input().unwrap();
        let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:scenario.level };
        let constraints = Constraints::role_day();
        let authority = selected::selected(
            &root.path().join("leases"), execution, guard, ACCOUNT, &role,
            selected::SelectedContext { session: &session, scope: &scope, clock: &clock, constraints: &constraints },
        );
        let journal = source.canonicalize().unwrap().join("diamond_spending.sqlite3");
        Self {
            session,actor,peer,authority,source,account_path,protected_path,journal,
            constraints,native_started,scenario,_store:store,root,
        }
    }

    fn invocation(&self) -> Invocation {
        self.session.begin_stonedun_invocation(
            self.authority.admission.clone(), &self.authority.cancel,
        ).unwrap()
    }

    fn peer_context(&self) -> PeerContext {
        PeerContext {
            source:self.source.clone(), accounts:self.account_path.clone(), journal:self.journal.clone(),
            constraints:self.constraints.clone(), cancel:self.authority.cancel.clone(),
            native_started:self.native_started,
        }
    }

    async fn run(
        &mut self, invocation: &Invocation, fault: Fault,
    ) -> (Result<ActionReport, Error>, Served, StdInstant) {
        let context = self.peer_context();
        let (mut reply, _receive) = oneshot::channel();
        let (done, mut finished) = oneshot::channel();
        let work = async {
            let result = self.actor.stonedun_single_in_actor(
                invocation.clone(), &self.authority.cancel, &mut reply,
            ).await;
            let ended = StdInstant::now();
            let _ = done.send(());
            (result, ended)
        };
        let server = serve(&mut self.peer, &self.scenario, fault, context, &mut finished);
        let ((result, ended), served) = tokio::join!(work, server);
        assert!(!self.root.path().join("diamond_spending.sqlite3").exists());
        assert!(!self.root.path().join("free-rewards-v1.sqlite3").exists());
        assert!(!self.source.join("free-rewards-v1.sqlite3").exists());
        (result, served, ended)
    }

    async fn no_bytes(&mut self) {
        assert!(tokio::time::timeout(Duration::from_millis(30), self.peer.read_u8()).await.is_err());
    }
}

fn confirmed(result: Result<ActionReport, Error>, served: &Served, outcome: &str) -> ActionReport {
    let report = result.unwrap();
    assert!(report.confirmed(), "{}", report.evidence());
    assert_eq!(report.evidence()["outcome"], outcome);
    assert_eq!(report.evidence()["receiptPending"], false);
    assert_eq!(report.evidence()["notSentSaved"], false);
    assert_eq!(report.evidence()["wireStarted"], true);
    assert!(report.evidence()["failure"].is_null());
    assert_eq!(served.actions(), 1);
    assert_eq!(served.pending.len(), 1);
    assert!(served.signatures > 0);
    report
}

fn refused(result: Result<ActionReport, Error>) {
    if let Ok(report) = result {
        assert!(!report.confirmed(), "{}", report.evidence());
        assert_ne!(report.evidence()["wireStarted"], true);
    }
}

fn pending_after_wire(result: Result<ActionReport, Error>, fixture: &Fixture) -> Row {
    let report = result.unwrap();
    assert!(!report.confirmed());
    assert!(report.must_stop_run());
    assert_eq!(report.evidence()["receiptPending"], true);
    assert_eq!(report.evidence()["wireStarted"], true);
    assert_eq!(report.evidence()["notSentSaved"], false);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(), 1);
    let row = rows.into_iter().next().unwrap();
    assert!(row.terminal.is_none());
    assert_ne!(row.state, "not_sent");
    row
}

fn complete_row(fixture: &Fixture, outcome: &str) -> Row {
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(), 1);
    let row = rows.into_iter().next().unwrap();
    assert_eq!(row.state, "complete");
    assert!(row.ack.is_some() && row.known.is_some() && row.cost.is_some());
    let terminal = row.terminal.as_ref().unwrap();
    assert_eq!(terminal["kind"], "Complete");
    assert_eq!(terminal["outcome"], outcome);
    let seal = &terminal["final_resources"];
    assert_eq!(seal["cost_sha256"], format!("{:X}", Sha256::digest(row.cost_raw.as_ref().unwrap().as_bytes())));
    assert_eq!(seal["known_sha256"], format!("{:X}", Sha256::digest(row.known_raw.as_ref().unwrap().as_bytes())));
    let mut sequence = row.before["wallet"]["sequence"].as_u64().unwrap();
    for packet in seal["packets"].as_array().unwrap() {
        sequence += 1;
        assert_eq!(packet["sequence"], sequence, "the final seal must contain every original frame");
    }
    assert_eq!(seal["native_clock"]["sequence"], sequence);
    assert_eq!(seal["after_wallet"]["command"], 10302);
    assert_eq!(seal["after_wallet"]["data"]["gold"], fixture.scenario.after_gold());
    assert!(seal["post_state_request_cursor"].as_u64().unwrap()
        < seal["wallet_request_cursor"].as_u64().unwrap());
    row
}

#[tokio::test]
async fn executor11_free_no_policy_sweep_pending_before_wire_new_wallet_only_and_exact_final_seal() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    assert!(!fixture.source.join("unattended_settings.json").exists());
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation, Fault::None).await;
    let report = confirmed(result,&served,"Sweep");
    assert!(!report.must_stop_run());
    assert_eq!(served.commands(), vec![1199,10300,13030,1199,13032,13030,1199,1199]);
    let row = complete_row(&fixture,"Sweep");
    let wallet=&row.terminal.as_ref().unwrap()["final_resources"]["after_wallet"];
    assert_eq!(wallet["command"],10302);
    assert_eq!(wallet["data"]["gold"],row.before["wallet"]["data"]["gold"]);
    assert_eq!(row.before["origin"]["saved_options"]["future"], fixture.scenario.options["future"]);
    assert!(row.before["origin"]["saved_policy"].is_null());
    assert_eq!(row.before["origin"]["policy_sha256"],format!("{:X}",Sha256::digest(b"null")));
    assert!(row.debit.is_none());
    assert!(entries(&fixture.journal).is_empty());
}

#[tokio::test]
async fn executor11_free_challenge_actual_causal_controls_and_independent_win_receipt() {
    let mut fixture = Fixture::new(Scenario::free_challenge(1)).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation, Fault::None).await;
    let report = confirmed(result,&served,"Win");
    assert!(!report.must_stop_run());
    assert_eq!(served.controls(), vec![20001,20019,20005]);
    assert_eq!(served.commands(), vec![
        1199,10300,13030,20030,1199,13031,20001,20019,20005,13030,1199,1199,10300,1199
    ]);
    let row = complete_row(&fixture,"Win");
    assert_eq!(row.known.as_ref().unwrap()["battle"]["data"]["result"],1);
    assert_eq!(row.known.as_ref().unwrap()["after"]["data"],fixture.scenario.after());
}

#[tokio::test]
async fn executor11_real_challenge_loss_zero_and_two_are_terminal_and_stop_original_run() {
    for (result, outcome) in [(0,"Loss0"),(2,"Loss2")] {
        let mut fixture = Fixture::new(Scenario::free_challenge(result)).await;
        let invocation = fixture.invocation();
        let (result, served, _) = fixture.run(&invocation, Fault::None).await;
        let report = confirmed(result,&served,outcome);
        assert!(report.must_stop_run());
        let row = complete_row(&fixture,outcome);
        assert_eq!(row.known.as_ref().unwrap()["after"]["data"]["pass_list"],json!([]));
        let stable = row.known_raw.clone();
        let (replay, served, _) = fixture.run(&invocation.clone(), Fault::BeforeOnly).await;
        assert!(replay.is_err());
        assert!(served.commands().is_empty());
        assert_eq!(read_rows(&fixture.journal)[0].known_raw,stable);
        fixture.no_bytes().await;
    }
}

#[tokio::test]
async fn executor11_kind_six_paid_100_uses_exact_original_policy_and_confirms_one_entry() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation, Fault::None).await;
    confirmed(result,&served,"Sweep");
    let row = complete_row(&fixture,"Sweep");
    assert_eq!(row.kind,6);
    assert_eq!(row.attempt,3);
    assert_eq!(row.before["origin"]["saved_policy"]["day_limit"],100);
    assert_eq!(row.before["origin"]["saved_policy"]["reserve"],100);
    assert_eq!(row.before["origin"]["saved_policy"]["categories"]["stargod"],100);
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,Some(100),0,"confirmed".into())]);
}

#[tokio::test]
async fn executor11_paid_endpoint_decrease_cannot_invent_a_missing_native_debit() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation, Fault::MissingNativeDebit).await;
    assert_eq!(served.actions(),1);
    let row = pending_after_wire(result,&fixture);
    assert!(row.known.is_some() && row.cost.is_none());
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,None,0,"pending".into())]);
}

#[tokio::test]
async fn executor11_original_ack_received_during_native_clock_refresh_is_retained_without_resend() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::DelayedAckDuringClock).await;
    confirmed(result,&served,"Sweep");
    assert_eq!(served.commands(),vec![
        1199,10300,13030,1199,13032,1199,13030,1199,1199,10300,1199
    ]);
    let row = complete_row(&fixture,"Sweep");
    let ack = row.ack.unwrap();
    assert_eq!(ack["packet"]["command"],13032);
    assert_eq!(ack["packet"]["data"]["id"],601);
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,Some(100),0,"confirmed".into())]);
}

#[tokio::test]
async fn executor11_paid_without_explicit_policy_cannot_borrow_normalized_defaults() {
    let mut scenario = Scenario::paid();
    scenario.care = None;
    let mut fixture = Fixture::new(scenario).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    refused(result);
    assert_eq!(served.actions(),0);
    assert!(!fixture.journal.exists());
}

#[tokio::test]
async fn executor11_exact_explicit_zero_limits_reserve_and_incomplete_policy_refuse_paid_wire() {
    for mode in 0..5 {
        let mut scenario = Scenario::paid();
        let care = scenario.care.as_mut().unwrap();
        match mode {
            0 => care["spending"]["categories"]["stargod"] = json!(0),
            1 => care["spending"]["day_limit"] = json!(99),
            2 => care["spending"]["reserve"] = json!(9950),
            3 => { care["spending"]["categories"].as_object_mut().unwrap().remove("stargod"); }
            _ => {
                let identity = crate::spending::identity(ACCOUNT,"gjx",7,"ns_300").unwrap();
                let mut profile = crate::care::defaults();
                profile.as_object_mut().unwrap().remove("spending");
                profile.as_object_mut().unwrap().remove("roles");
                care["roles"][identity] = profile;
            }
        }
        let mut fixture = Fixture::new(scenario).await;
        let invocation = fixture.invocation();
        let (result, served, _) = fixture.run(&invocation,Fault::BeforeOnly).await;
        refused(result);
        assert_eq!(served.actions(),0);
        assert!(read_rows(&fixture.journal).is_empty());
        assert!(entries(&fixture.journal).is_empty());
    }
}

#[tokio::test]
async fn executor11_paid_ordinary_no_star_no_sweep_and_unpassed_paid_challenge_never_send() {
    for mode in 0..4 {
        let mut scenario = Scenario::paid();
        match mode {
            0 => {
                scenario.kind = 1;
                scenario.passed = vec![101];
                scenario.options["types"] = json!([1]);
            }
            1 => scenario.options["star_full"] = json!(false),
            2 => scenario.options["sweep"] = json!(false),
            _ => { scenario.passed.clear(); }
        }
        let mut fixture = Fixture::new(scenario).await;
        let invocation = fixture.invocation();
        let (result, served, _) = fixture.run(&invocation,Fault::BeforeOnly).await;
        refused(result);
        assert_eq!(served.actions(),0);
        assert!(read_rows(&fixture.journal).is_empty());
    }
}

#[tokio::test]
async fn executor11_actual_native_vip_quota_is_not_replaced_with_saved_or_high_vip_quota() {
    for (vip,used) in [(0,2),(1,3)] {
        let mut scenario = Scenario::paid();
        scenario.vip = vip;
        scenario.used = used;
        let mut fixture = Fixture::new(scenario).await;
        let invocation = fixture.invocation();
        let (result, served, _) = fixture.run(&invocation,Fault::BeforeOnly).await;
        refused(result);
        assert_eq!(served.actions(),0);
        assert!(read_rows(&fixture.journal).is_empty());
    }
}

#[tokio::test]
async fn executor11_saved_dry_run_zero_round_empty_types_and_disabled_modes_are_nonconsuming() {
    for mode in 0..4 {
        let mut scenario = Scenario::free_sweep();
        match mode {
            0 => scenario.options["dry_run"] = json!(true),
            1 => scenario.options["max_sweep"] = json!(0),
            2 => scenario.options["types"] = json!([]),
            _ => {
                scenario.options["sweep"] = json!(false);
                scenario.options["do_challenge"] = json!(false);
            }
        }
        let mut fixture = Fixture::new(scenario).await;
        let invocation = fixture.invocation();
        let (result, served, _) = fixture.run(&invocation,Fault::BeforeOnly).await;
        refused(result);
        assert_eq!(served.actions(),0);
        assert!(!fixture.journal.exists());
    }
}

#[tokio::test]
async fn executor11_original_source_account_and_protected_replacements_refuse_before_queue() {
    for mode in 0..3 {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let path = match mode {
            0 => fixture.source.join("task_params.json"),
            1 => fixture.account_path.clone(),
            _ => fixture.protected_path.clone(),
        };
        let mut bytes = fs::read(&path).unwrap();
        bytes.push(b' ');
        fs::write(path,bytes).unwrap();
        assert!(fixture.session.begin_stonedun_invocation(
            fixture.authority.admission.clone(),&fixture.authority.cancel,
        ).is_err());
        assert!(!fixture.journal.exists());
        fixture.no_bytes().await;
    }
}

#[tokio::test]
async fn executor11_actual_last_before_await_rechecks_original_source_and_account() {
    for account in [false,true] {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        let (result, served, _) = fixture.run(&invocation,Fault::EditBeforeFinal { account }).await;
        refused(result);
        assert_eq!(served.actions(),0);
        assert!(read_rows(&fixture.journal).is_empty());
    }
}

#[tokio::test]
async fn executor11_foreign_role_in_final_before_drain_refuses_pending_and_native_action() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation,Fault::BeforeForeignRole).await;
    refused(result);
    assert_eq!(served.actions(),0);
    assert!(!fixture.journal.exists());
}

#[tokio::test]
async fn executor11_original_cancel_generation_and_operation_life_refuse_without_any_bytes() {
    for mode in 0..3 {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        match mode {
            0 => fixture.authority.cancel.cancel(),
            1 => { fixture.authority.generation.fetch_add(1,Ordering::SeqCst); }
            _ => fixture.authority.active.store(false,Ordering::SeqCst),
        }
        let (result, served, _) = fixture.run(&invocation,Fault::BeforeOnly).await;
        assert!(result.is_err());
        assert!(served.commands().is_empty());
        assert!(!fixture.journal.exists());
        fixture.no_bytes().await;
    }
}

#[tokio::test]
async fn executor11_original_account_and_role_lease_lifetimes_are_held_through_the_action() {
    use crate::login::lease::Lease;
    for account in [false,true] {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        if account {
            let replacement = Lease::account(
                &fixture.root.path().join("leases"),"executor11-unrelated",Channel::Gjx,
            ).unwrap();
            drop(std::mem::replace(&mut fixture.authority._account,replacement));
        } else {
            let replacement = Lease::role(
                &fixture.root.path().join("leases"),8,"ns_300",
            ).unwrap();
            drop(std::mem::replace(&mut fixture.authority._role,replacement));
        }
        let (result,served,_) = fixture.run(&invocation,Fault::BeforeOnly).await;
        assert!(result.is_err());
        assert!(served.commands().is_empty());
        assert!(read_rows(&fixture.journal).is_empty());
        fixture.no_bytes().await;
    }
}

#[tokio::test]
async fn executor11_original_invocation_cannot_be_transferred_to_another_actual_actor() {
    let first = Fixture::new(Scenario::free_sweep()).await;
    let invocation = first.invocation();
    let mut second = Fixture::new(Scenario::free_sweep()).await;
    let (result,served,_) = second.run(&invocation,Fault::BeforeOnly).await;
    assert!(result.is_err());
    assert!(served.commands().is_empty());
    assert!(!first.journal.exists());
    assert!(!second.journal.exists());
    second.no_bytes().await;
}

#[tokio::test]
async fn executor11_cancellation_at_final_before_reply_is_not_permission_to_reserve_or_send() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation,Fault::CancelBeforeFinal).await;
    refused(result);
    assert_eq!(served.actions(),0);
    assert!(read_rows(&fixture.journal).is_empty());
}

#[tokio::test]
async fn executor11_clone_keeps_original_round_cap_and_cannot_replan_every_call_as_round_zero() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result, served, _) = fixture.run(&invocation,Fault::None).await;
    confirmed(result,&served,"Sweep");
    let original = complete_row(&fixture,"Sweep");
    fixture.scenario.used = 1;
    let (result, served, _) = fixture.run(&invocation.clone(),Fault::BeforeOnly).await;
    let report = result.unwrap();
    assert!(!report.confirmed());
    assert_eq!(report.evidence()["round"],1);
    assert_eq!(served.actions(),0);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].run,original.run);
    assert_eq!(rows[0].known_raw,original.known_raw);
}

#[tokio::test]
async fn executor11_original_selected_kind_order_and_round_progress_share_one_internal_run() {
    let mut scenario = Scenario::free_sweep();
    scenario.options["types"] = json!([4,1]);
    scenario.passed = vec![101,201];
    let mut fixture = Fixture::new(scenario).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::None).await;
    let first = confirmed(result,&served,"Sweep");
    assert_eq!(first.evidence()["selectedKind"],1);
    assert_eq!(first.evidence()["round"],0);
    fixture.scenario.kind = 4;
    fixture.scenario.other_used = vec![(1,1)];
    let (result,served,_) = fixture.run(&invocation.clone(),Fault::None).await;
    let second = confirmed(result,&served,"Sweep");
    assert_eq!(second.evidence()["selectedKind"],4);
    assert_eq!(second.evidence()["round"],0);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(),2);
    assert_eq!(rows.iter().map(|row|row.kind).collect::<Vec<_>>(),vec![1,4]);
    assert!(rows.iter().all(|row|row.state == "complete" && row.run == rows[0].run));
    assert_ne!(rows[0].id,rows[1].id);
    assert_eq!(rows[0].before["origin"]["saved_options"]["types"],json!([4,1]));
    assert_eq!(rows[1].before["origin"]["saved_options"]["types"],json!([4,1]));
    fixture.scenario.kind = 1;
    fixture.scenario.used = 1;
    fixture.scenario.other_used = vec![(4,1)];
    let (result,served,_) = fixture.run(&invocation,Fault::BeforeOnly).await;
    let capped = result.unwrap();
    assert_eq!(capped.evidence()["selectedKind"],1);
    assert_eq!(capped.evidence()["round"],1);
    assert!(!capped.confirmed());
    assert_eq!(served.actions(),0);
    assert_eq!(read_rows(&fixture.journal).len(),2);
}

#[tokio::test]
async fn executor11_real_queued_session_facade_runs_the_original_single_attempt() {
    let fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let context = fixture.peer_context();
    let Fixture { session,actor,mut peer,authority,scenario,journal,root,.. } = fixture;
    let actor_task = tokio::spawn(actor.run());
    let (done,mut finished) = oneshot::channel();
    let work = async {
        let result = session.run_stonedun_single(&invocation,&authority.cancel).await;
        let _ = done.send(());
        result
    };
    let server = serve(&mut peer,&scenario,Fault::None,context,&mut finished);
    let (result,served) = tokio::join!(work,server);
    confirmed(result,&served,"Sweep");
    assert_eq!(read_rows(&journal)[0].state,"complete");
    session.disconnect();
    actor_task.await.unwrap();
    assert!(root.path().exists());
}

#[tokio::test]
async fn executor11_complete_action_ack_loss_keeps_handed_pending_and_never_mints_unsent() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::AckLost).await;
    assert_eq!(served.actions(),1);
    let row = pending_after_wire(result,&fixture);
    assert_eq!(row.state,"handed");
    assert!(row.ack.is_none() && row.known.is_none() && row.cost.is_none());
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,None,0,"pending".into())]);
    let (replay,served,_) = fixture.run(&invocation,Fault::BeforeOnly).await;
    assert!(replay.is_err());
    assert!(served.commands().is_empty());
    assert_eq!(read_rows(&fixture.journal)[0].id,row.id);
}

#[tokio::test]
async fn executor11_sweep_ack_for_a_different_stage_cannot_be_recorded_as_known_or_complete() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::WrongSweepAck).await;
    assert_eq!(served.actions(),1);
    let row = pending_after_wire(result,&fixture);
    assert!(row.known.is_none() && row.cost.is_none());
}

#[tokio::test]
async fn executor11_missing_or_unchanged_new_post_state_cannot_reuse_before_cache() {
    for fault in [Fault::MissingPostState,Fault::WrongPostState] {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        let (result,served,_) = fixture.run(&invocation,fault).await;
        assert_eq!(served.actions(),1);
        let row = pending_after_wire(result,&fixture);
        assert!(row.ack.is_some() && row.known.is_none());
    }
}

#[tokio::test]
async fn executor11_resource_query_requires_new_10302_and_cannot_reuse_before_full_wallet() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::MissingNewWallet).await;
    assert_eq!(served.commands().iter().filter(|command| **command == 10300).count(),2);
    let row = pending_after_wire(result,&fixture);
    assert!(row.known.is_some() && row.cost.is_none());
}

#[tokio::test]
async fn executor11_currency_after_final_wallet_refuses_terminal_without_erasing_early_facts() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::TrailingMoney).await;
    assert_eq!(served.actions(),1);
    let row = pending_after_wire(result,&fixture);
    assert_eq!(row.state,"known");
    assert!(row.known.is_some() && row.cost.is_some());
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,Some(100),0,"confirmed".into())]);
}

#[tokio::test]
async fn executor11_hidden_debit_and_equal_income_cannot_hide_behind_equal_final_balance() {
    for scenario in [Scenario::free_sweep(),Scenario::paid()] {
        let mut fixture = Fixture::new(scenario).await;
        let invocation = fixture.invocation();
        let (result,served,_) = fixture.run(&invocation,Fault::HiddenDebitAndIncome).await;
        assert_eq!(served.actions(),1);
        let row = pending_after_wire(result,&fixture);
        assert!(row.known.is_some() && row.cost.is_none());
    }
}

#[tokio::test]
async fn executor11_red_gold_change_and_coin_decrease_refuse_full_resource_confirmation() {
    for fault in [Fault::RedGoldChanged,Fault::CoinDecreased] {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        let (result,served,_) = fixture.run(&invocation,fault).await;
        assert_eq!(served.actions(),1);
        let row = pending_after_wire(result,&fixture);
        assert!(row.known.is_some() && row.cost.is_none());
    }
}

#[tokio::test]
async fn executor11_full_attempt_transcript_overflow_is_latched_without_phase_reset_or_eviction() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::TranscriptOverflow).await;
    assert_eq!(served.actions(),1);
    let row = pending_after_wire(result,&fixture);
    assert!(row.known.is_none() && row.terminal.is_none());
    let window = fixture.actor.stonedun_reads.window.as_ref().unwrap();
    assert!(window.frames.len() <= HISTORY_FRAMES && window.bytes <= HISTORY_BYTES);
    assert_eq!(window.frames[0].packet.command,1199);
}

#[tokio::test]
async fn executor11_baseline_to_arm_debit_and_refund_cannot_be_erased_by_restarting_history() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::BeforeMoneyRoundTrip).await;
    refused(result);
    assert_eq!(served.actions(),0);
    assert!(read_rows(&fixture.journal).is_empty());
    let events: Vec<_> = fixture.actor.stonedun_reads.window.as_ref().unwrap().frames.iter()
        .filter(|row|row.packet.command == 10305)
        .map(|row|row.packet.data.as_ref().unwrap()["assets"][0]["val"].as_u64().unwrap())
        .collect();
    assert_eq!(events,vec![9900,10000]);
}

#[tokio::test]
async fn executor11_collector_cannot_restart_or_widen_original_mutable_deadline() {
    let mut fixture = Fixture::new(Scenario::free_challenge(1)).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::OriginalDeadlineDuringBattle).await;
    assert_eq!(served.actions(),1);
    assert!(served.controls().is_empty());
    let row = pending_after_wire(result,&fixture);
    assert!(row.known.is_none());
    assert!(fixture.authority.admission.deadline().unwrap() <= Instant::now());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn executor11_original_sql_reservation_wait_cannot_publish_stale_prewrite_admission() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let retained = Arc::new(Mutex::new(None));
    let at_boundary = retained.clone();
    let constraints = fixture.constraints.clone();
    let expected = fixture.journal.clone();
    let boundary = sql_boundary_hook("reserve",move |path| {
        assert_eq!(path,expected);
        *at_boundary.lock().unwrap() = Some(hold_original_sql_lock(path.to_path_buf(),&constraints));
    });
    let (result,served,ended) = fixture.run(&invocation,Fault::None).await;
    drop(boundary);
    let held = retained.lock().unwrap().take().expect("the original reserve SQL boundary must execute");
    held.worker.join().unwrap();
    refused(result);
    assert_eq!(served.actions(),0);
    assert!(held.released.load(Ordering::SeqCst));
    assert!(ended.duration_since(held.started) >= Duration::from_millis(250),
        "the Actor must actually await the held original SQLite write lock");
    assert!(read_rows(&fixture.journal).is_empty());
    assert!(entries(&fixture.journal).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn executor11_original_final_sql_wait_rechecks_deadline_and_retains_known_charge() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let retained = Arc::new(Mutex::new(None));
    let at_boundary = retained.clone();
    let constraints = fixture.constraints.clone();
    let expected = fixture.journal.clone();
    let boundary = sql_boundary_hook("final",move |path| {
        assert_eq!(path,expected);
        let row = read_rows(path).pop().unwrap();
        assert!(row.known.is_some() && row.cost.is_some() && row.terminal.is_none());
        *at_boundary.lock().unwrap() = Some(hold_original_sql_lock(path.to_path_buf(),&constraints));
    });
    let (result,served,ended) = fixture.run(&invocation,Fault::None).await;
    drop(boundary);
    let held = retained.lock().unwrap().take().expect("the original final SQL boundary must execute");
    held.worker.join().unwrap();
    let row = pending_after_wire(result,&fixture);
    assert_eq!(served.actions(),1);
    assert!(held.released.load(Ordering::SeqCst));
    assert!(ended.duration_since(held.started) >= Duration::from_millis(250),
        "the actual final SQLite transaction must wait on the original lock");
    assert!(row.known.is_some() && row.cost.is_some() && row.terminal.is_none());
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,Some(100),0,"confirmed".into())]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn executor11_original_handoff_sql_wait_refuses_wire_and_does_not_relabel_reserved_as_unsent() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let retained = Arc::new(Mutex::new(None));
    let at_boundary = retained.clone();
    let constraints = fixture.constraints.clone();
    let expected = fixture.journal.clone();
    let boundary = sql_boundary_hook("handoff",move |path| {
        assert_eq!(path,expected);
        let row = read_rows(path).pop().unwrap();
        assert_eq!(row.state,"reserved");
        assert!(row.handoff.is_none() && row.ack.is_none());
        *at_boundary.lock().unwrap() = Some(hold_original_sql_lock(path.to_path_buf(),&constraints));
    });
    let (result,served,ended) = fixture.run(&invocation,Fault::BeforeOnly).await;
    drop(boundary);
    let held = retained.lock().unwrap().take().expect("the original handoff SQL boundary must execute");
    held.worker.join().unwrap();
    let report = result.unwrap();
    assert!(!report.confirmed());
    assert_eq!(report.evidence()["wireStarted"],false);
    assert_eq!(report.evidence()["notSentSaved"],false);
    assert_eq!(report.evidence()["receiptPending"],true);
    assert_eq!(served.actions(),0);
    assert!(ended.duration_since(held.started) >= Duration::from_millis(250));
    assert!(held.released.load(Ordering::SeqCst));
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].state,"reserved");
    assert!(rows[0].handoff.is_none() && rows[0].terminal.is_none());
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,None,0,"pending".into())]);
}

#[tokio::test]
async fn executor11_source_edit_after_native_known_preserves_readonly_settlement_but_stops_next_work() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::SourceEditedAfterKnown).await;
    confirmed(result,&served,"Sweep");
    let row = complete_row(&fixture,"Sweep");
    assert_eq!(row.known_raw,served.known_before_edit);
    assert!(row.ack.is_some() && row.known.is_some());
    assert_eq!(served.commands().iter().filter(|command| **command == 10300).count(),2);
    let (result,served,_) = fixture.run(&invocation,Fault::BeforeOnly).await;
    assert!(result.is_err());
    assert!(served.commands().is_empty());
    assert_eq!(read_rows(&fixture.journal)[0].known_raw,row.known_raw);
    assert_eq!(read_rows(&fixture.journal)[0].cost_raw,row.cost_raw);
}

#[tokio::test]
async fn executor11_cancellation_after_actual_wire_keeps_unknown_instead_of_releasing_pending() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let (result,served,_) = fixture.run(&invocation,Fault::CancelAfterWire).await;
    assert_eq!(served.actions(),1);
    let row = pending_after_wire(result,&fixture);
    assert!(row.terminal.is_none());
    assert_eq!(entries(&fixture.journal),vec![("stargod".into(),100,None,0,"pending".into())]);
}

#[tokio::test]
async fn executor11_partial_final_input_and_native_clock_forward_then_back_never_publish_terminal() {
    for fault in [Fault::PartialFinal,Fault::FinalClockRollback] {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        let (result,served,_) = fixture.run(&invocation,fault).await;
        assert_eq!(served.actions(),1);
        let row = pending_after_wire(result,&fixture);
        assert!(row.known.is_some() && row.cost.is_some() && row.terminal.is_none());
    }
}

#[tokio::test]
async fn executor11_mutated_outbound_schema_cannot_mint_one_original_action_body() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let mut codec = Codec::new(crate::PROTOCOL).unwrap();
    codec.schema.send.get_mut("13032").unwrap()[0].kind = "uint16".into();
    fixture.actor.codec = Arc::new(codec);
    let (result,served,_) = fixture.run(&invocation,Fault::BeforeOnly).await;
    refused(result);
    assert_eq!(served.actions(),0);
    assert!(read_rows(&fixture.journal).iter().all(|row|row.terminal.is_none() || row.state == "not_sent"));
}
#[path = "stonedun_native_boundaries_tests.rs"]
mod boundaries;
pub(in crate::transport) use boundaries::action_boundary;
#[path = "stonedun_invocation_tests.rs"]
mod invocation13;
