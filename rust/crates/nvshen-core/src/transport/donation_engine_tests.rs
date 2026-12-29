use super::*;
#[path = "donation_fixture297.rs"]
pub(in crate::transport) mod donation_fixture297;
use crate::{
    donation::{
        engine::{testing, Engine},
        Rules,
    },
    economic::{Guild, Journal as EconomicJournal, Quote, Revisions},
    economic_callers::{EconomicSelection, EconomicWriteAdmission, ExecutionAdmission},
    free_rewards::{Kind, ResultSummary},
    settings::{Snapshot as SettingsSnapshot, Store},
};
use std::{
    cell::Cell,
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
};

const NOW: i64 = 1793621877;

fn selected() -> crate::login::gateway::Role {
    crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn identity() -> String {
    crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
}

struct Settings {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: Store,
    saved: SettingsSnapshot,
    admission: ExecutionAdmission,
    selected: EconomicSelection,
    held: Option<EconomicWriteAdmission>,
}

impl Settings {
    fn new(row: Value) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"donate":row})).unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let selected = admission.select(&["donate".into()]).unwrap();
        let held = admission.prepare_economic(&selected, &identity()).unwrap();
        Self {
            source,
            destination,
            store,
            saved,
            admission,
            selected,
            held,
        }
    }

    fn path(&self) -> PathBuf {
        self.source.path().join("diamond_spending.sqlite3")
    }

    fn rows(&self) -> Vec<Row> {
        rows(&self.path())
    }

    fn no_free_ledger(&self) {
        assert!(!self
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
        assert!(!self
            .destination
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
    }
}

struct Row {
    state: String,
    quote: Value,
    after: Option<Value>,
    resolutions: Vec<Value>,
}

fn rows(path: &Path) -> Vec<Row> {
    if !path.is_file() {
        return vec![];
    }
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='economic_actions')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    if !exists {
        return vec![];
    }
    let mut statement = db.prepare(
        "SELECT state,quote_json,after_json,resolution_json FROM economic_actions ORDER BY rowid",
    ).unwrap();
    let mapped = statement
        .query_map([], |row| {
            let quote: String = row.get(1)?;
            let after: Option<String> = row.get(2)?;
            let resolutions: String = row.get(3)?;
            Ok(Row {
                state: row.get(0)?,
                quote: serde_json::from_str(&quote).unwrap(),
                after: after.map(|raw| serde_json::from_str(&raw).unwrap()),
                resolutions: serde_json::from_str(&resolutions).unwrap(),
            })
        })
        .unwrap();
    mapped.collect::<Result<Vec<_>, _>>().unwrap()
}

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}

fn role(gid: u32) -> Vec<u8> {
    frame(
        10301,
        json!({
            "rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,
            "gid":gid,"gsrv_id":if gid == 0 { "" } else { "ns_300" },
        }),
    )
}

fn guild(gid: u32) -> Vec<u8> {
    frame(
        13518,
        json!({"gid":gid,"gsrv_id":if gid == 0 { "" } else { "ns_300" }}),
    )
}

fn full(coin: u32) -> Vec<u8> {
    frame(10302, json!({"coin":coin,"gold":500,"red_gold":30}))
}

fn delta(coin: u32) -> Vec<u8> {
    frame(10305, json!({"assets":[{"label":1,"val":coin}]}))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    Normal,
    SharedGrowth,
    StaleAck,
    PreflightOwnChange,
    PreflightCoinChange,
    ActorRefusal,
    Rejected,
    RejectedChangedOwn,
    RejectedChangedCoin,
    MalformedAck,
    UnknownAck,
    LostBoxReply,
    WrongBoxAck,
    PostEof,
    BusinessRoundTrip,
    CoinMask,
    LaterFailure,
    PostGuildSwitch,
    MalformedGuild,
    PrefixRegression,
    PostDayAdvance,
    ClockEof,
    InitialReadEof,
    PreflightReadEof,
    PreflightCoinEof,
    PostReadEof,
}

struct Model {
    gid: u32,
    own: [u8; 3],
    claimed: BTreeSet<u8>,
    activity: u32,
    coin: u32,
    scenario: Scenario,
    manual_day: Option<u32>,
    workspace_lock: Option<PathBuf>,
}

impl Model {
    fn new(scenario: Scenario) -> Self {
        Self {
            gid: 9,
            own: [0, 0, 0],
            claimed: BTreeSet::new(),
            activity: 3000,
            coin: 50000,
            scenario,
            manual_day: None,
            workspace_lock: None,
        }
    }

    fn own_frame(&self) -> Vec<u8> {
        frame(
            13523,
            json!({
                "donate_list":self.own.iter().enumerate().map(|(index, count)| {
                    json!({"type":index + 1,"num":count})
                }).collect::<Vec<_>>(),
                "boxes":self.claimed.iter().map(|id| json!({"box_id":id})).collect::<Vec<_>>(),
                "donate_exp":self.activity,"day_send_num":0,"day_recv_num":0,
            }),
        )
    }
}

#[derive(Debug)]
struct PeerReport {
    commands: Vec<(u16, Value)>,
    mutations: Vec<(u16, Value)>,
    coin: u32,
}

async fn wire(peer: &mut TcpStream) -> Option<(u16, Vec<u8>)> {
    let size = match peer.read_u32().await {
        Ok(size) => size as usize,
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return None,
        Err(error) => panic!("loopback read failed: {error}"),
    };
    assert!((2..=MAX_BODY + 2).contains(&size));
    let command = peer.read_u16().await.unwrap();
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await.unwrap();
    Some((command, body))
}

async fn request(peer: &mut TcpStream, index: &mut u32) -> Option<(u16, Value)> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let (mut command, mut body) = wire(peer).await?;
    let signature = if command == 1197 {
        let mut used = 0;
        let value = codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
        assert_eq!(used, body.len());
        *index += 1;
        let (next, values) = wire(peer).await.expect("signed request follows signature");
        command = next;
        body = values;
        Some(value)
    } else {
        None
    };
    if needs_signature(command) {
        let signature = signature.expect("signed command must include1197");
        assert_eq!(signature["idx"], *index);
        assert_eq!(
            signature,
            signing_fields(command, *index, signature["time"].as_u64().unwrap() as u32,)
        );
    } else {
        assert!(signature.is_none());
    }
    let mut used = 0;
    let values = codec::decode_fields(
        &codec.schema.send[&command.to_string()],
        &body,
        &mut used,
        0,
    )
    .unwrap();
    assert_eq!(used, body.len());
    Some((command, values))
}

async fn serve(mut peer: TcpStream, mut model: Model, started: Instant) -> PeerReport {
    let mut index = 0;
    let mut guild_reads = 0;
    let mut coin_reads = 0;
    let mut report = PeerReport {
        commands: vec![],
        mutations: vec![],
        coin: model.coin,
    };
    while let Some((command, values)) = request(&mut peer, &mut index).await {
        report.commands.push((command, values.clone()));
        let mut response = Vec::new();
        match command {
            1199 => {
                if model.scenario == Scenario::ClockEof {
                    break;
                }
                response.extend(frame(
                    1199,
                    json!({
                        "time":model.manual_day.map(i64::from).unwrap_or(NOW)
                            + i64::try_from(started.elapsed().as_secs()).unwrap(),
                    }),
                ));
            }
            10400 if model.manual_day.is_some() => {
                assert_eq!(values, json!({}));
                response.extend(frame(10400, json!({"quest_list":[
                    {"id":90014,"finish":0,"accept_time":model.manual_day.unwrap(),
                     "progress":[{"id":-7,"finish":0,"target":0,"target_val":1,"value":0,"ext_data":[]}]}
                ]})));
            }
            13518 => {
                assert_eq!(values, json!({}));
                guild_reads += 1;
                if matches!(
                    (model.scenario, guild_reads),
                    (Scenario::InitialReadEof, 1)
                        | (Scenario::PreflightReadEof, 2)
                        | (Scenario::PostReadEof, 3)
                ) {
                    break;
                }
                if model.scenario == Scenario::MalformedGuild {
                    response.extend(codec::frame(13518, &[0]).unwrap());
                } else {
                    if model.scenario == Scenario::PreflightOwnChange && guild_reads == 2 {
                        model.own[1] = 1;
                    }
                    if model.scenario == Scenario::PostGuildSwitch && !report.mutations.is_empty() {
                        model.gid = 10;
                        response.extend(role(10));
                    }
                    if model.scenario == Scenario::PrefixRegression && guild_reads == 4 {
                        model.own[0] = 0;
                    }
                    response.extend(guild(model.gid));
                }
                if model.scenario == Scenario::PostDayAdvance && guild_reads == 3 {
                    response.extend(frame(1199, json!({"time":NOW + 86400})));
                }
                if model.scenario == Scenario::StaleAck && guild_reads == 2 {
                    response.extend(frame(13524, json!({"code":1,"msg":""})));
                }
                if model.scenario == Scenario::ActorRefusal && guild_reads == 3 {
                    model.own[1] = 1;
                    response.extend(model.own_frame());
                }
            }
            13523 => {
                assert!(
                    model.gid > 0,
                    "no own-state read without positively observed guild"
                );
                assert_eq!(values, json!({}));
                response.extend(model.own_frame());
            }
            10300 => {
                assert_eq!(values, json!({}));
                coin_reads += 1;
                if model.scenario == Scenario::PreflightCoinEof && coin_reads == 2 {
                    break;
                }
                if model.scenario == Scenario::PreflightCoinChange && coin_reads == 2 {
                    model.coin -= 1;
                }
                response.extend(full(model.coin));
            }
            13524 | 13574 => {
                if let Some(lock) = &model.workspace_lock {
                    let competing = std::fs::File::options()
                        .read(true)
                        .write(true)
                        .open(lock)
                        .unwrap();
                    assert!(
                        fs2::FileExt::try_lock_exclusive(&competing).is_err(),
                        "donation writes must hold the original workspace lock"
                    );
                }
                report.mutations.push((command, values.clone()));
                let negative = matches!(
                    model.scenario,
                    Scenario::Rejected
                        | Scenario::RejectedChangedOwn
                        | Scenario::RejectedChangedCoin
                );
                let unknown = model.scenario == Scenario::UnknownAck
                    || model.scenario == Scenario::LaterFailure && report.mutations.len() == 2;
                let code = if negative {
                    0
                } else if unknown {
                    2
                } else {
                    1
                };
                if command == 13524 {
                    assert_eq!(values, json!({"type":1}));
                    if model.scenario == Scenario::MalformedAck {
                        response.extend(codec::frame(13524, &[1]).unwrap());
                    } else {
                        response.extend(frame(13524, json!({"code":code,"msg":""})));
                    }
                    if model.scenario == Scenario::RejectedChangedOwn {
                        model.own[1] = 1;
                        response.extend(model.own_frame());
                    }
                    if model.scenario == Scenario::RejectedChangedCoin {
                        model.coin -= 1;
                        response.extend(delta(model.coin));
                    }
                    if !negative && !unknown && model.scenario != Scenario::MalformedAck {
                        model.own[0] = 1;
                        model.coin -= 20000;
                        model.activity += 50;
                        if model.scenario == Scenario::SharedGrowth {
                            model.activity += 3000;
                            response.extend(frame(13575, json!({"donate_exp":model.activity})));
                        }
                        if model.scenario == Scenario::BusinessRoundTrip {
                            response.extend(model.own_frame());
                            model.own[0] = 0;
                            response.extend(model.own_frame());
                            model.own[0] = 1;
                            response.extend(model.own_frame());
                        }
                        if model.scenario == Scenario::CoinMask {
                            response.extend(delta(model.coin - 10000));
                        }
                        response.extend(delta(model.coin));
                    }
                } else {
                    let id = values["box_id"].as_u64().unwrap() as u8;
                    assert!((1..=3).contains(&id));
                    assert!(!model.claimed.contains(&id));
                    let ack_id = if model.scenario == Scenario::WrongBoxAck {
                        id + 1
                    } else {
                        id
                    };
                    response.extend(frame(13574, json!({"code":code,"msg":"","box_id":ack_id})));
                    if !negative && !unknown {
                        model.claimed.insert(id);
                        model.coin += match id {
                            1 => 10000,
                            2 => 15000,
                            _ => 20000,
                        };
                        response.extend(delta(model.coin));
                    }
                    if model.scenario == Scenario::LostBoxReply {
                        break;
                    }
                }
                peer.write_all(&response).await.unwrap();
                if model.scenario == Scenario::PostEof {
                    break;
                }
                continue;
            }
            other => panic!("unregistered engine request {other}"),
        }
        peer.write_all(&response).await.unwrap();
    }
    report.coin = model.coin;
    report
}

fn remember(actor: &mut Actor, mut bytes: Vec<u8>) {
    while let Some(packet) =
        take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence).unwrap()
    {
        actor.remember(packet).unwrap();
    }
    assert!(bytes.is_empty());
}

struct Executed {
    result: Result<ResultSummary, String>,
    peer: PeerReport,
}

#[derive(Clone, Copy)]
enum Initial {
    Normal,
    StaleClock,
    OtherRoleScope,
}

async fn execute(settings: &Settings, model: Model, cancel: &CancellationToken) -> Executed {
    execute_as(
        settings,
        model,
        cancel,
        &settings.admission,
        &settings.selected,
        settings.held.as_ref(),
        Initial::Normal,
    )
    .await
}

async fn execute_as(
    settings: &Settings,
    model: Model,
    cancel: &CancellationToken,
    admission: &ExecutionAdmission,
    selection: &EconomicSelection,
    held: Option<&EconomicWriteAdmission>,
    initial_kind: Initial,
) -> Executed {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let mut initial = role(model.gid);
    initial.extend(full(model.coin));
    remember(&mut actor, initial);
    actor.heartbeat_interval = Duration::from_secs(3600);
    let mut clock = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    let role = selected();
    let scope = match initial_kind {
        Initial::Normal | Initial::StaleClock => {
            RunScope::from_native(&session, &role, NOW, &clock).unwrap()
        }
        Initial::OtherRoleScope => {
            let mut other = role.clone();
            other.rid += 1;
            RunScope::from_native(&session, &other, NOW, &clock).unwrap()
        }
    };
    if matches!(initial_kind, Initial::StaleClock) {
        clock.age_for_test(Duration::from_secs(11));
    }
    if model.scenario == Scenario::ClockEof {
        actor
            .native_clock
            .as_mut()
            .unwrap()
            .age_for_test(Duration::from_secs(11));
    }
    let identity = identity();
    let proxy = if model.scenario == Scenario::ActorRefusal {
        let (forward, receiver) = mpsc::channel(16);
        let mut upstream = std::mem::replace(&mut actor.receiver, receiver);
        let stop = session.stop.clone();
        let codec = actor.codec.clone();
        Some(tokio::spawn(async move {
            let mut held = false;
            loop {
                let message = tokio::select! {
                    biased;
                    _ = stop.cancelled() => break,
                    message = upstream.recv() => match message {
                        Some(message) => message,
                        None => break,
                    },
                };
                if matches!(&message, Message::GuardedDonation { .. }) && !held {
                    held = true;
                    let (reply, receive) = oneshot::channel();
                    forward
                        .send(Message::Request {
                            command: 13518,
                            body: codec.encode(13518, &json!({})).unwrap(),
                            expected: 13518,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(1),
                            after_sequence: None,
                            cancel: CancellationToken::new(),
                            reply,
                        })
                        .await
                        .unwrap();
                    receive.await.unwrap().unwrap();
                }
                if forward.send(message).await.is_err() {
                    break;
                }
            }
        }))
    } else {
        None
    };
    let actor = tokio::spawn(actor.run());
    let server = tokio::spawn(serve(peer, model, started));
    let result = match Engine::new(
        &session, &role, &scope, &clock, admission, selection, held, &identity, cancel,
    ) {
        Ok(engine) => Ok(engine.run().await),
        Err(error) => Err(error),
    };
    session.close().await;
    actor.await.unwrap();
    if let Some(proxy) = proxy {
        proxy.await.unwrap();
    }
    let peer = server.await.unwrap();
    settings.no_free_ledger();
    Executed { result, peer }
}

fn result(run: Executed, kind: Kind, done: usize) -> PeerReport {
    let result = run.result.unwrap();
    assert_eq!(result.task, "donate");
    assert_eq!(result.kind, kind, "{}", result.detail);
    assert_eq!(result.done, done, "{}", result.detail);
    run.peer
}

fn one_unknown(settings: &Settings, confirmed: usize) {
    let rows = settings.rows();
    assert_eq!(rows.len(), confirmed + 1);
    assert!(rows[..confirmed].iter().all(|row| row.state == "confirmed"));
    let tail = &rows[confirmed];
    assert_eq!(tail.state, "attempted");
    assert!(tail.after.is_none());
    assert_eq!(
        tail.resolutions.len(),
        1,
        "only one unknown-evidence update"
    );
    assert_eq!(tail.resolutions[0]["resolution"], "unknown");
    assert_eq!(tail.resolutions[0]["businessConfirmed"], false);
}

fn trigger(path: &Path, predicate: &str) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "CREATE TRIGGER injected_failure BEFORE UPDATE ON economic_actions
         WHEN {predicate} BEGIN SELECT RAISE(ABORT,'engine-injected-failure'); END;",
    ))
    .unwrap();
}

#[tokio::test]
async fn manual_daily_local_workspace_donation_confirms_coin_and_three_boxes() {
    Box::pin(local_workspace_donation(LocalEntry::Daily, Scenario::Normal)).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_donation_preserves_confirmed_coin_and_unknown_box() {
    Box::pin(local_workspace_donation(LocalEntry::Daily, Scenario::LostBoxReply)).await;
}

#[tokio::test]
async fn standalone_local_workspace_donation_confirms_coin_and_three_boxes() {
    Box::pin(local_workspace_donation(LocalEntry::Standalone, Scenario::Normal)).await;
}

#[tokio::test]
async fn standalone_local_workspace_donation_preserves_confirmed_coin_and_unknown_box() {
    Box::pin(local_workspace_donation(LocalEntry::Standalone, Scenario::LostBoxReply)).await;
}

#[tokio::test]
async fn standalone_local_workspace_donation_refuses_missing_or_replaced_original_lock() {
    use std::fs;

    for replace in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (settings, accounts) = local_donation_workspace(root.path(), LocalEntry::Standalone);
        let admission = local_donation_admission(root.path(), &settings);
        let source = root.path().join("legacy");
        let lock = source.join("unattended.lock");
        let original = root.path().join("unattended.original.lock");
        fs::rename(&lock, &original).unwrap();
        if replace {
            fs::write(&lock, b"").unwrap();
        }
        let mut model = Model::new(Scenario::Normal);
        model.manual_day = Some(NOW as u32);
        let (batch, trace) = run_local_workspace_donation(
            root.path(), &accounts, admission, "donation-fixture", LocalEntry::Standalone, model,
        ).await;
        assert!(batch.is_err(), "{batch:?}");
        assert!(trace.commands.is_empty(), "{:?}", trace.commands);
        assert!(!source.join("diamond_spending.sqlite3").exists());
        assert_eq!(lock.exists(), replace);
        assert_eq!(fs::read(&original).unwrap(), b"");
    }
}

#[derive(Clone, Copy)]
enum LocalEntry {
    Daily,
    Standalone,
}

fn local_donation_workspace(root: &Path, entry: LocalEntry) -> (Store, crate::accounts::Store) {
    use crate::{
        accounts::{Binding, NewAccount, Store as AccountStore},
        login::Channel,
    };

    let settings = Store::new(root.join("settings.protected"));
    let saved = settings.create_local_workspace(None).unwrap();
    let saved = settings.save_task(saved.revision.as_deref(), "donate",
        json!({"do_donate":true,"claim":true,"dry_run":false})).unwrap();
    if matches!(entry, LocalEntry::Daily) {
        // Exercise the complete daily owner with only its donation step selected.
        settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
            document["params"]["actchain"] = json!({"retry_keys":["donate"],"skip_finalization":true});
        }).unwrap();
    }
    let accounts = AccountStore::new(root.join("accounts.protected"));
    for name in ["donation-fixture", "donation-alias"] {
        let mut account = NewAccount::temporary(name.into(), "synthetic-password".into(), Channel::Gjx);
        account.binding = Some(Binding{rid:7, server_id:"ns_300".into(), name:"Fixture".into()});
        accounts.add(accounts.snapshot().unwrap().revision.as_deref(), account).unwrap();
    }
    (settings, accounts)
}

fn local_donation_admission(root: &Path, settings: &Store) -> ExecutionAdmission {
    ExecutionAdmission::load(
        settings,
        settings.snapshot().unwrap().revision.as_deref(),
        &root.join("free-rewards-v1.sqlite3"),
    ).unwrap()
}

async fn local_workspace_donation(entry: LocalEntry, scenario: Scenario) {
    use std::fs;

    let root = tempfile::tempdir().unwrap();
    let (settings, accounts) = local_donation_workspace(root.path(), entry);
    let source = root.path().join("legacy");
    let settings_path = root.path().join("settings.protected");
    let account_path = root.path().join("accounts.protected");
    let settings_bytes = fs::read(&settings_path).unwrap();
    let account_bytes = fs::read(&account_path).unwrap();
    let journal = source.join("diamond_spending.sqlite3");
    let lock = source.join("unattended.lock");
    let original_lock = fs::File::options().read(true).write(true).open(&lock).unwrap();
    let mut model = Model::new(scenario);
    model.manual_day = Some(NOW as u32);
    model.workspace_lock = Some(lock.clone());
    let (batch, trace) = run_local_workspace_donation(
        root.path(), &accounts, local_donation_admission(root.path(), &settings),
        "donation-fixture", entry, model,
    ).await;
    let batch = batch.unwrap();
    let summary = batch.results.iter().find(|summary| summary.task == "donate")
        .unwrap_or_else(|| panic!("Missing donation step: {:?}; {:?}", batch.stop_reason, trace.commands));
    let unknown = scenario == Scenario::LostBoxReply;
    let expected = [(13524, json!({"type":1})), (13574, json!({"box_id":1})),
        (13574, json!({"box_id":2})), (13574, json!({"box_id":3}))];
    assert_eq!(trace.mutations, expected[..if unknown { 2 } else { 4 }], "{}", summary.detail);
    assert_eq!(trace.coin, if unknown { 40000 } else { 75000 });
    assert_eq!(summary.done, if unknown { 1 } else { 4 }, "{}", summary.detail);
    match (entry, unknown) {
        (LocalEntry::Daily, true) => {
            assert_eq!(summary.kind, Kind::Pending, "{}", summary.detail);
            assert_eq!(batch.remaining, ["donate", "actdaily"]);
        }
        (LocalEntry::Daily, false) => {
            assert_eq!(summary.kind, Kind::Completed, "{}", summary.detail);
            assert_eq!(batch.remaining, ["actdaily"]);
        }
        (LocalEntry::Standalone, true) => {
            assert!(matches!(summary.kind, Kind::Failed | Kind::Pending), "{}", summary.detail);
            assert!(summary.evidence.iter().any(|fact| fact["unknown"] == true && fact["unknownWrite"] == true));
        }
        (LocalEntry::Standalone, false) => {
            assert_eq!(summary.kind, Kind::Completed, "{}", summary.detail);
            assert!(batch.remaining.is_empty());
        }
    }
    assert!(!trace.commands.iter().any(|(command, _)| *command == 20300));

    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"));
    let record = history.get(batch.history_id.as_deref().unwrap()).unwrap().unwrap();
    use crate::login::service::ManualDailyPhase::{Completed, Pending, Skipped, Started};
    assert_eq!((record.role.rid, record.role.server_id.as_str()), (7, "ns_300"));
    assert!(record.results.iter().any(|row| row.task == "donate" && row.done == summary.done));
    let phases = record.steps.iter().map(|step| (step.task.as_str(), step.phase)).collect::<Vec<_>>();
    match (entry, unknown) {
        (LocalEntry::Daily, true) => assert_eq!(phases, [("donate", Started), ("donate", Pending)]),
        (LocalEntry::Daily, false) => assert_eq!(
            phases, [("donate", Started), ("donate", Completed), ("actdaily", Skipped)]
        ),
        (LocalEntry::Standalone, false) => {
            assert_eq!(phases, [("donate", Started), ("donate", Completed)]);
        }
        (LocalEntry::Standalone, true) => {
            assert_eq!(phases, [("donate", Started), ("donate", Pending)]);
            assert!(record.verification.iter().any(|proof|
                proof.task == "donate" && proof.write_result_unknown && !proof.mirror_finalization_pending
            ));
        }
    }

    let entries = rows(&journal);
    if unknown {
        assert_eq!(entries.iter().map(|row| row.state.as_str()).collect::<Vec<_>>(), ["confirmed", "attempted"]);
        assert!(entries[1].after.is_none());
        assert_eq!(entries[1].resolutions.len(), 1);
        assert_eq!(entries[1].resolutions[0]["resolution"], "unknown");
        let other_role = crate::spending::identity("donation-other", "gjx", 9, "ns_300").unwrap();
        assert!(crate::economic::Journal::for_role(&journal, &other_role, 9, "ns_300").unwrap()
            .check_admission(crate::economic::Domain::Donation).is_ok());
        let bytes = fs::read(&journal).unwrap();
        let mut next = Model::new(Scenario::Normal);
        next.manual_day = Some(NOW as u32 + 86400);
        let (retry, trace) = run_local_workspace_donation(
            root.path(), &accounts, local_donation_admission(root.path(), &settings),
            "donation-alias", entry, next,
        ).await;
        let retry = retry.unwrap();
        assert!(trace.mutations.is_empty());
        match entry {
            LocalEntry::Daily => {
                assert_eq!(retry.remaining, ["donate", "actdaily"]);
                let record = history.get(retry.history_id.as_deref().unwrap()).unwrap().unwrap();
                assert!(record.steps.iter().any(|step| step.task == "donate" && step.phase == Pending),
                    "{:?}", retry.stop_reason);
            }
            LocalEntry::Standalone => {
                let summary = &retry.results[0];
                assert_eq!(summary.task, "donate");
                assert_eq!(summary.done, 0, "{}", summary.detail);
                assert!(matches!(summary.kind, Kind::Failed | Kind::Pending), "{}", summary.detail);
                assert!(!trace.commands.iter().any(|(command, _)| matches!(*command, 10300 | 13518 | 13523)));
            }
        }
        assert_eq!(fs::read(&journal).unwrap(), bytes);
    } else {
        assert_eq!(entries.len(), 4);
        assert!(entries.iter().all(|row| row.state == "confirmed"));
    }
    let db = rusqlite::Connection::open_with_flags(&journal, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let has_spending_table: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",
        [], |row| row.get(0),
    ).unwrap();
    if has_spending_table {
        assert_eq!(db.query_row::<u32, _, _>("SELECT COUNT(*) FROM entries", [], |row| row.get(0)).unwrap(), 0);
    }
    assert_eq!(fs::read(settings_path).unwrap(), settings_bytes);
    assert_eq!(fs::read(account_path).unwrap(), account_bytes);
    fs2::FileExt::try_lock_exclusive(&original_lock).unwrap();
    assert!(fs2::FileExt::try_lock_shared(&fs::File::open(&lock).unwrap()).is_err());
    fs2::FileExt::unlock(&original_lock).unwrap();
    assert_eq!(fs::read(lock).unwrap(), b"");
    for file in ["task_params.json", "unattended_settings.json", "unattended.json"] {
        assert!(!source.join(file).exists());
    }
}

#[inline(never)]
fn run_local_workspace_donation<'a>(
    root: &'a Path,
    accounts: &'a crate::accounts::Store,
    admission: ExecutionAdmission,
    account: &'a str,
    entry: LocalEntry,
    model: Model,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (Result<crate::tasks::Batch, String>, PeerReport)> + 'a>> {
    Box::pin(async move {
        use crate::login::service::recruit_read_admission::{fixture::Authority, Purpose};
        let snapshot = accounts.snapshot().unwrap();
        let id = &snapshot.accounts.iter().find(|row| row.account == account).unwrap().id;
        let guard = accounts.select_batch(snapshot.revision.as_deref(), std::slice::from_ref(id))
            .unwrap().guard_for(id).unwrap().unwrap();
        let (session, mut actor, peer, scope, _) =
            close_diagnostic_tests::seeded_actor274(7, model.manual_day.unwrap()).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let mut initial = role(model.gid);
        initial.extend(full(model.coin));
        remember(&mut actor, initial);
        let clock = actor.native_clock.as_ref().unwrap();
        let started = clock.sampled_at_for_test();
        let clock = clock.observation(session.scope_nonce()).unwrap();
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), admission, guard, match entry {
                LocalEntry::Daily => Purpose::Daily,
                LocalEntry::Standalone => Purpose::Manual,
            }, selected(), account).await;
        let (service, admission, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(2);
        let actor = tokio::spawn(actor.run());
        let server = tokio::spawn(serve(peer, model, started));
        let batch = match entry {
            LocalEntry::Daily => service.run_manual_daily(7, 7, "ns_300".into(), admission, false).await,
            LocalEntry::Standalone => service.run_prepared_tasks(
                vec!["donate".into()], 7, 7, "ns_300".into(), admission,
            ).await,
        };
        service.disconnect().await;
        tokio::time::timeout(Duration::from_secs(9), actor).await.unwrap().unwrap();
        let trace = tokio::time::timeout(Duration::from_secs(9), server).await.unwrap().unwrap();
        (batch, trace)
    })
}

#[tokio::test]
async fn donation_engine_one_type1_exact_cost_and_native_cursors_save_before_count() {
    let settings = Settings::new(json!({"do_donate":true,"claim":false,"types":[1]}));
    let run = execute(
        &settings,
        Model::new(Scenario::Normal),
        &CancellationToken::new(),
    )
    .await;
    let summary = run.result.as_ref().unwrap();
    assert_eq!(summary.remaining_rewards, 0);
    let confirmed = summary
        .evidence
        .iter()
        .find(|row| row["confirmed"] == true)
        .unwrap();
    let before = confirmed["wireCursor"].as_u64().unwrap();
    let ack = confirmed["ackCursor"].as_u64().unwrap();
    let after = confirmed["postCursor"].as_u64().unwrap();
    assert!(0 < before && before < ack && ack < after);
    let peer = result(run, Kind::Completed, 1);
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
    assert_eq!(peer.coin, 30000);
    let rows = settings.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "confirmed");
    let native = &rows[0].after.as_ref().unwrap()["native"];
    assert_eq!(native["before_sequence"], before);
    assert_eq!(native["ack"]["sequence"], ack);
    assert_eq!(native["after_sequence"], after);
    assert_eq!(
        native["evidence"]["publicationScope"]["sessionPinned"],
        true
    );
    assert_eq!(
        rows[0].quote["revisions"]["settings"],
        settings.saved.revision.clone().unwrap()
    );
}

#[tokio::test]
async fn donation_engine_each_exact_lowest_remaining_box_uses_a_live_terminal_permit() {
    for target in 1u8..=3 {
        let settings = Settings::new(json!({"do_donate":false,"claim":true}));
        let mut model = Model::new(Scenario::Normal);
        model.activity = u32::from(target) * 1000;
        model.claimed.extend(1..target);
        let peer = result(
            execute(&settings, model, &CancellationToken::new()).await,
            Kind::Completed,
            1,
        );
        assert_eq!(peer.mutations, vec![(13574, json!({"box_id":target}))]);
        assert_eq!(settings.rows()[0].state, "confirmed");
    }
}

#[tokio::test]
async fn donation_engine_confirmed_donation_then_three_boxes_is_finite_and_ordered() {
    let settings = Settings::new(json!({"donate":true,"claim":true,"types":[1]}));
    assert_eq!(
        settings.admission.reward_admission().params["donate"]["do_donate"],
        false
    );
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        )
        .await,
        Kind::Completed,
        4,
    );
    assert_eq!(
        peer.mutations,
        vec![
            (13524, json!({"type":1})),
            (13574, json!({"box_id":1})),
            (13574, json!({"box_id":2})),
            (13574, json!({"box_id":3})),
        ]
    );
    assert_eq!(settings.rows().len(), 4);
    assert!(settings.rows().iter().all(|row| row.state == "confirmed"));
    assert_eq!(peer.coin, 75000);
}

#[tokio::test]
async fn donation_engine_shared_growth_after_wire_can_unlock_later_boxes_without_own_extra_actions()
{
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let mut model = Model::new(Scenario::SharedGrowth);
    model.activity = 0;
    let peer = result(
        execute(&settings, model, &CancellationToken::new()).await,
        Kind::Completed,
        4,
    );
    assert_eq!(peer.mutations.len(), 4);
    assert_eq!(peer.mutations[0], (13524, json!({"type":1})));
    assert_eq!(settings.rows().len(), 4);
}

#[tokio::test]
async fn donation_engine_no_guild_queries_overview_and_coin_but_never_own_or_reserve() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let mut model = Model::new(Scenario::Normal);
    model.gid = 0;
    let peer = result(
        execute(&settings, model, &CancellationToken::new()).await,
        Kind::Skipped,
        0,
    );
    assert!(peer.commands.iter().any(|row| row.0 == 13518));
    assert!(peer.commands.iter().any(|row| row.0 == 10300));
    assert!(!peer.commands.iter().any(|row| row.0 == 13523));
    assert!(peer.mutations.is_empty());
    assert!(!settings.path().exists());
}

#[tokio::test]
async fn donation_engine_any_positive_type_count_exhausts_coin_donation_but_not_boxes() {
    for kind in 0..3 {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let mut model = Model::new(Scenario::Normal);
        model.own[kind] = 1;
        model.activity = 1000;
        let peer = result(
            execute(&settings, model, &CancellationToken::new()).await,
            Kind::Completed,
            1,
        );
        assert_eq!(peer.mutations, vec![(13574, json!({"box_id":1}))]);
        assert_eq!(settings.rows().len(), 1);
    }
}

#[tokio::test]
async fn donation_engine_insufficient_coin_does_not_switch_to_an_eligible_box() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let mut model = Model::new(Scenario::Normal);
    model.coin = 19999;
    let peer = result(
        execute(&settings, model, &CancellationToken::new()).await,
        Kind::Skipped,
        0,
    );
    assert!(peer.mutations.is_empty());
    assert!(!settings.path().exists());
}

#[tokio::test]
async fn donation_engine_exact_coin_affordability_is_not_a_stricter_frontend_boundary() {
    let settings = Settings::new(json!({"do_donate":true,"claim":false}));
    let mut model = Model::new(Scenario::Normal);
    model.coin = 20000;
    let peer = result(
        execute(&settings, model, &CancellationToken::new()).await,
        Kind::Completed,
        1,
    );
    assert_eq!(peer.coin, 0);
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
}

#[tokio::test]
async fn donation_engine_saved_disabled_empty_and_dry_options_inspect_without_economic_writes() {
    for row in [
        json!({"do_donate":false,"claim":false}),
        json!({"donate":true,"types":[],"claim":false}),
        json!({"do_donate":false,"donate":true,"claim":false}),
        json!({"donate":true,"types":[1],"claim":true,"dry_run":true}),
    ] {
        let dry = row["dry_run"] == true;
        let settings = Settings::new(row);
        assert!(settings.held.is_none());
        let peer = result(
            execute(
                &settings,
                Model::new(Scenario::Normal),
                &CancellationToken::new(),
            )
            .await,
            if dry { Kind::Queried } else { Kind::Skipped },
            0,
        );
        assert!(peer.commands.iter().any(|row| row.0 == 13523));
        assert!(peer.mutations.is_empty());
        assert!(!settings.path().exists());
    }
}

fn pending(settings: &Settings) -> crate::economic::Permit {
    let journal = EconomicJournal::new(&settings.path(), &identity()).unwrap();
    let quote = Quote::donation(
        &selected(),
        Guild::new(9, "ns_300").unwrap(),
        NOW,
        Revisions::new(
            Rules::bundled().unwrap().revision(),
            settings.saved.revision.as_deref(),
            None,
        )
        .unwrap(),
        &json!({"business":{"fixture":true},"resources":{"fixture":true}}),
    )
    .unwrap();
    journal.reserve(quote).unwrap()
}

#[tokio::test]
async fn donation_engine_existing_pending_blocks_a_write_before_native_reads() {
    let settings = Settings::new(json!({"do_donate":true,"claim":false}));
    let _live = pending(&settings);
    let run = execute(
        &settings,
        Model::new(Scenario::Normal),
        &CancellationToken::new(),
    )
    .await;
    assert!(run.result.is_err());
    assert!(run.peer.commands.is_empty());
    assert_eq!(settings.rows()[0].state, "reserved");
}

#[tokio::test]
async fn donation_engine_readonly_preview_is_not_blocked_by_an_unrelated_pending_consumption() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true,"dry_run":true}));
    let _live = pending(&settings);
    let before = std::fs::read(settings.path()).unwrap();
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        )
        .await,
        Kind::Queried,
        0,
    );
    assert!(peer.mutations.is_empty());
    assert_eq!(std::fs::read(settings.path()).unwrap(), before);
    assert_eq!(settings.rows()[0].resolutions.len(), 0);
}

#[tokio::test]
async fn donation_engine_settings_drift_at_original_boundaries_never_reloads_or_reselects() {
    for label in [
        "before-initial-reads",
        "before-reservation",
        "before-send",
        "before-publication",
    ] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let store = settings.store.clone();
        let revision = settings.saved.revision.clone();
        let fired = Rc::new(Cell::new(false));
        let observed = fired.clone();
        let _hook = testing::install(move |at| {
            if at == label && !observed.get() {
                observed.set(true);
                store.inject_external_change_for_test(revision.as_deref(),|document| {document["params"]["donate"]["dry_run"]=json!(true);}).unwrap();
            }
        });
        let run = execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        )
        .await;
        assert!(fired.get());
        let peer = result(run, Kind::Failed, 0);
        let count = usize::from(label == "before-publication");
        assert_eq!(peer.mutations.len(), count);
        if label == "before-initial-reads" {
            assert!(peer.commands.is_empty());
        }
        if label == "before-send" {
            assert_eq!(settings.rows()[0].state, "not_sent");
        } else if label == "before-publication" {
            one_unknown(&settings, 0);
        } else {
            assert!(settings.rows().is_empty());
        }
    }
}

#[tokio::test]
async fn donation_engine_cancel_matrix_settles_only_owned_unsent_or_records_one_unknown() {
    for label in [
        "constructor",
        "before-initial-reads",
        "after-guild-read",
        "after-own-read",
        "after-coin-refresh",
        "before-reservation",
        "after-reservation",
        "after-preparation",
        "before-typed-guard",
        "after-typed-guard",
        "before-send",
        "after-ack",
        "before-post-reads",
        "after-publication-pair",
        "before-publication",
        "before-terminal-save",
    ] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let cancel = CancellationToken::new();
        let stopped = cancel.clone();
        let _hook = testing::install(move |at| {
            if at == label {
                stopped.cancel();
            }
        });
        let run = execute(&settings, Model::new(Scenario::Normal), &cancel).await;
        if label == "constructor" {
            assert!(run.result.is_err());
            assert!(run.peer.commands.is_empty());
            continue;
        }
        let peer = result(run, Kind::Failed, 0);
        let sent = matches!(
            label,
            "after-ack"
                | "before-post-reads"
                | "after-publication-pair"
                | "before-publication"
                | "before-terminal-save"
        );
        assert_eq!(peer.mutations.len(), usize::from(sent), "{label}");
        if sent {
            one_unknown(&settings, 0);
            if matches!(label, "after-ack" | "before-post-reads") {
                assert_eq!(peer.commands.iter().filter(|row| row.0 == 13518).count(), 2);
            }
        } else if matches!(
            label,
            "after-reservation"
                | "after-preparation"
                | "before-typed-guard"
                | "after-typed-guard"
                | "before-send"
        ) {
            let rows = settings.rows();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].state, "not_sent");
            assert_eq!(
                rows[0].after.as_ref().unwrap()["kind"],
                "same-live-proven-unsent"
            );
        } else {
            assert!(settings.rows().is_empty());
        }
    }
}

#[tokio::test]
async fn donation_engine_live_reserve_failure_does_not_prepare_or_send() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let path = settings.path();
    let _hook = testing::install(move |at| {
        if at == "before-live-reserve" {
            std::fs::create_dir(&path).unwrap();
        }
    });
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert!(peer.mutations.is_empty());
    assert!(settings.path().is_dir());
}

#[tokio::test]
async fn donation_engine_preparation_save_failure_cancels_the_same_reserved_live_permit() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let path = settings.path();
    let _hook = testing::install(move |at| {
        if at == "after-reservation" {
            trigger(&path, "NEW.state='attempted'");
        }
    });
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert!(peer.mutations.is_empty());
    assert_eq!(settings.rows()[0].state, "not_sent");
}

#[tokio::test]
async fn donation_engine_failed_live_cancel_save_keeps_the_prepared_fence_without_a_send() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let path = settings.path();
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    let _hook = testing::install(move |at| {
        if at == "after-preparation" {
            trigger(&path, "NEW.state='not_sent'");
            stopped.cancel();
        }
    });
    let peer = result(
        execute(&settings, Model::new(Scenario::Normal), &cancel).await,
        Kind::Failed,
        0,
    );
    assert!(peer.mutations.is_empty());
    let rows = settings.rows();
    assert_eq!(rows[0].state, "attempted");
    assert!(rows[0].resolutions.is_empty());
}

#[tokio::test]
async fn donation_engine_failed_confirmation_save_never_counts_the_observed_benefit() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let path = settings.path();
    let _hook = testing::install(move |at| {
        if at == "before-terminal-save" {
            trigger(&path, "NEW.state='confirmed'");
        }
    });
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.mutations.len(), 1);
    assert_eq!(settings.rows()[0].state, "attempted");
    assert!(settings.rows()[0].resolutions.is_empty());
}

#[tokio::test]
async fn donation_engine_failed_unknown_save_stops_without_a_second_resolution_attempt() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let path = settings.path();
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    let _hook = testing::install(move |at| {
        if at == "after-ack" {
            trigger(&path, "NEW.resolution_json<>OLD.resolution_json");
            stopped.cancel();
        }
    });
    let peer = result(
        execute(&settings, Model::new(Scenario::Normal), &cancel).await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.mutations.len(), 1);
    assert_eq!(peer.commands.iter().filter(|row| row.0 == 13518).count(), 2);
    assert_eq!(settings.rows()[0].state, "attempted");
    assert!(settings.rows()[0].resolutions.is_empty());
}

#[tokio::test]
async fn donation_engine_fresh_preflight_change_and_no_id_stale_ack_cancel_without_replanning() {
    for scenario in [
        Scenario::PreflightOwnChange,
        Scenario::PreflightCoinChange,
        Scenario::StaleAck,
    ] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let peer = result(
            execute(&settings, Model::new(scenario), &CancellationToken::new()).await,
            Kind::Failed,
            0,
        );
        assert!(peer.mutations.is_empty(), "{scenario:?}");
        let rows = settings.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, "not_sent");
    }
}

#[tokio::test]
async fn donation_engine_final_actor_refusal_is_durably_not_sent_not_a_fallback_box() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::ActorRefusal),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert!(peer.mutations.is_empty());
    assert_eq!(settings.rows()[0].state, "not_sent");
    assert_eq!(
        settings.rows()[0].after.as_ref().unwrap()["kind"],
        "actor-confirmed-not-sent"
    );
}

#[tokio::test]
async fn donation_engine_negative_ack_is_rejected_only_after_unchanged_native_postproof() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Rejected),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
    assert_eq!(peer.coin, 50000);
    let rows = settings.rows();
    assert_eq!(rows[0].state, "rejected");
    assert_eq!(
        rows[0].after.as_ref().unwrap()["kind"],
        "matched-negative-and-unchanged-state"
    );
}

#[tokio::test]
async fn donation_engine_unknown_or_malformed_ack_and_post_eof_never_replay() {
    for scenario in [
        Scenario::UnknownAck,
        Scenario::MalformedAck,
        Scenario::PostEof,
    ] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let peer = result(
            execute(&settings, Model::new(scenario), &CancellationToken::new()).await,
            Kind::Failed,
            0,
        );
        assert_eq!(
            peer.mutations,
            vec![(13524, json!({"type":1}))],
            "{scenario:?}"
        );
        one_unknown(&settings, 0);
    }
}

#[tokio::test]
async fn donation_engine_box_ack_identity_is_not_substituted_with_a_different_box() {
    let settings = Settings::new(json!({"do_donate":false,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::WrongBoxAck),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.mutations, vec![(13574, json!({"box_id":1}))]);
    one_unknown(&settings, 0);
}

#[tokio::test]
async fn donation_engine_continuous_business_round_trip_coin_mask_and_guild_switch_are_unknown() {
    for scenario in [
        Scenario::BusinessRoundTrip,
        Scenario::CoinMask,
        Scenario::PostGuildSwitch,
    ] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let peer = result(
            execute(&settings, Model::new(scenario), &CancellationToken::new()).await,
            Kind::Failed,
            0,
        );
        assert_eq!(peer.mutations.len(), 1, "{scenario:?}");
        one_unknown(&settings, 0);
    }
}

#[tokio::test]
async fn donation_engine_later_failure_preserves_the_durable_prefix_and_never_tries_box_two() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(
        &settings,
        Model::new(Scenario::LaterFailure),
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(run.result.as_ref().unwrap().remaining_rewards, 3);
    let peer = result(run, Kind::Failed, 1);
    assert_eq!(
        peer.mutations,
        vec![(13524, json!({"type":1})), (13574, json!({"box_id":1})),]
    );
    one_unknown(&settings, 1);
}

#[tokio::test]
async fn donation_engine_malformed_initial_read_never_acquires_a_live_permit() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::MalformedGuild),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert!(peer.mutations.is_empty());
    assert!(!settings.path().exists());
}

#[tokio::test]
async fn donation_engine_foreign_selection_and_held_origin_or_missing_write_admission_fail_before_reads(
) {
    let settings = Settings::new(json!({"do_donate":true,"claim":false}));
    let independent = ExecutionAdmission::load(
        &settings.store,
        settings.saved.revision.as_deref(),
        &settings.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let foreign = Settings::new(json!({"do_donate":true,"claim":false}));
    let cancel = CancellationToken::new();
    let cases = [
        (&independent, &settings.selected, settings.held.as_ref()),
        (
            &settings.admission,
            &settings.selected,
            foreign.held.as_ref(),
        ),
        (&settings.admission, &settings.selected, None),
    ];
    for (admission, selection, held) in cases {
        let run = execute_as(
            &settings,
            Model::new(Scenario::Normal),
            &cancel,
            admission,
            selection,
            held,
            Initial::Normal,
        )
        .await;
        assert!(run.result.is_err());
        assert!(run.peer.commands.is_empty());
        assert!(settings.rows().is_empty());
        assert!(foreign.rows().is_empty());
    }
}

#[tokio::test]
async fn donation_engine_stale_initial_clock_or_a_scope_for_another_original_role_fail_before_reads(
) {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let cancel = CancellationToken::new();
    for initial in [Initial::StaleClock, Initial::OtherRoleScope] {
        let run = execute_as(
            &settings,
            Model::new(Scenario::Normal),
            &cancel,
            &settings.admission,
            &settings.selected,
            settings.held.as_ref(),
            initial,
        )
        .await;
        assert!(run.result.is_err());
        assert!(run.peer.commands.is_empty());
        assert!(!settings.path().exists());
    }
}

#[tokio::test]
async fn donation_engine_original_settings_drift_in_constructor_is_rejected_before_reads() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let store = settings.store.clone();
    let revision = settings.saved.revision.clone();
    let _hook = testing::install(move |at| {
        if at == "constructor" {
            store.inject_external_change_for_test(revision.as_deref(),|document| {document["params"]["donate"]["do_donate"]=json!(false);}).unwrap();
        }
    });
    let run = execute(
        &settings,
        Model::new(Scenario::Normal),
        &CancellationToken::new(),
    )
    .await;
    assert!(run.result.is_err());
    assert!(run.peer.commands.is_empty());
    assert!(!settings.path().exists());
}

#[tokio::test]
async fn donation_engine_negative_ack_with_changed_own_or_coin_cannot_save_rejected() {
    for scenario in [Scenario::RejectedChangedOwn, Scenario::RejectedChangedCoin] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let peer = result(
            execute(&settings, Model::new(scenario), &CancellationToken::new()).await,
            Kind::Failed,
            0,
        );
        assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
        one_unknown(&settings, 0);
    }
}

#[tokio::test]
async fn donation_engine_failed_rejection_save_retains_attempted_and_stops() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let path = settings.path();
    let _hook = testing::install(move |at| {
        if at == "before-terminal-save" {
            trigger(&path, "NEW.state='rejected'");
        }
    });
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::Rejected),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
    let rows = settings.rows();
    assert_eq!(rows[0].state, "attempted");
    assert!(rows[0].resolutions.is_empty());
}

#[tokio::test]
async fn donation_engine_cancellation_before_second_send_retains_the_confirmed_prefix_and_unsent_tail(
) {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    let mut before_send = 0;
    let _hook = testing::install(move |at| {
        if at == "before-send" {
            before_send += 1;
            if before_send == 2 {
                stopped.cancel();
            }
        }
    });
    let peer = result(
        execute(&settings, Model::new(Scenario::Normal), &cancel).await,
        Kind::Failed,
        1,
    );
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
    let rows = settings.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].state, "confirmed");
    assert_eq!(rows[1].state, "not_sent");
}

#[tokio::test]
async fn donation_engine_regression_after_a_confirmation_does_not_plan_a_second_donation() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::PrefixRegression),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        1,
    );
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
    let rows = settings.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "confirmed");
}

#[tokio::test]
async fn donation_engine_post_ack_day_advance_never_takes_a_new_scope_to_publish() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::PostDayAdvance),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
    one_unknown(&settings, 0);
}

#[tokio::test]
async fn donation_engine_failed_native_clock_read_is_not_replaced_or_retried() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let peer = result(
        execute(
            &settings,
            Model::new(Scenario::ClockEof),
            &CancellationToken::new(),
        )
        .await,
        Kind::Failed,
        0,
    );
    assert_eq!(peer.commands, vec![(1199, json!({}))]);
    assert!(peer.mutations.is_empty());
    assert!(!settings.path().exists());
}

#[tokio::test]
async fn donation_engine_failed_business_or_coin_reads_stop_at_the_original_phase() {
    for scenario in [
        Scenario::InitialReadEof,
        Scenario::PreflightReadEof,
        Scenario::PreflightCoinEof,
        Scenario::PostReadEof,
    ] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let peer = result(
            execute(&settings, Model::new(scenario), &CancellationToken::new()).await,
            Kind::Failed,
            0,
        );
        assert_eq!(
            peer.mutations.len(),
            usize::from(scenario == Scenario::PostReadEof)
        );
        match scenario {
            Scenario::InitialReadEof => assert!(!settings.path().exists()),
            Scenario::PostReadEof => one_unknown(&settings, 0),
            _ => {
                assert_eq!(settings.rows().len(), 1);
                assert_eq!(settings.rows()[0].state, "not_sent");
            }
        }
        assert!(
            peer.commands.len() < 12,
            "no failed-read retry or alternate action"
        );
    }
}

#[cfg(test)]
#[path = "ordinary_guard_clock_tests.rs"]
#[rustfmt::skip]
mod ordinary_guard_clock_tests;

#[cfg(test)]
#[path = "reservation_clock_tests.rs"]
mod reservation_clock_tests;

#[cfg(test)]
#[path = "boundary_age_tests.rs"]
#[rustfmt::skip]
mod boundary_age_tests;

#[cfg(test)]
#[path = "boundary_age_refresh_tests.rs"]
#[rustfmt::skip]
mod boundary_age_refresh_tests;

#[cfg(test)]
#[path = "preparation_window_tests.rs"]
mod preparation_window_tests;
