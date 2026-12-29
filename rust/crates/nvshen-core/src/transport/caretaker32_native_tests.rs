use super::*;
#[path="source_lifecycle_care_tests.rs"]
mod source_lifecycle;
use crate::{
    accounts::{Binding, NewAccount},
    batch::{CaretakerRequest, CaretakerSnapshot, Controller},
    care::runtime_store::Store as RuntimeStore,
    login::{auth::origin_staged, gateway::Role, service::LoginService, Channel},
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{atomic::AtomicBool, Mutex},
};
use tokio::{net::TcpListener, task::JoinSet};

const NOW: i64 = 1_793_621_877;
const WAIT: Duration = Duration::from_secs(15);
const PASSWORD: &str = "caretaker32-selected-password";

#[derive(Clone)]
struct Logged {
    commands: Vec<(u16, Value)>,
    closed: bool,
}

struct Model {
    role: Role,
    role_value: Value,
    assets: Value,
    roster: Value,
    activity: Value,
    orders: Value,
    assigned: BTreeSet<u64>,
    unknown_first_assignment: bool,
    gold_used:u8,
}

impl Model {
    fn new(unknown_first_assignment: bool) -> Self {
        let native = crate::dispatch_execute::tests::Fixture::assignment(0);
        let mut orders = native.cache[4].data.clone().unwrap();
        let mut second = orders["order_list"][0].clone();
        second["order_id"] = json!(101);
        orders["order_list"].as_array_mut().unwrap().push(second);
        Self {
            role: native.context.role().clone(),
            role_value: native.cache[0].data.clone().unwrap(),
            assets: native.cache[1].data.clone().unwrap(),
            roster: native.cache[2].data.clone().unwrap(),
            activity: native.cache[3].data.clone().unwrap(),
            orders,
            assigned: BTreeSet::new(),
            unknown_first_assignment,gold_used:0,
        }
    }
}

struct World {
    model: Mutex<Model>,
    logs: Mutex<Vec<Logged>>,
    started: std::time::Instant,
    clock_pause: Option<Arc<ClockPause>>,
}

struct ClockPause {
    first: AtomicBool,
    reached: tokio::sync::Semaphore,
    released: tokio::sync::Semaphore,
}
impl ClockPause {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            first: AtomicBool::new(true),
            reached: tokio::sync::Semaphore::new(0),
            released: tokio::sync::Semaphore::new(0),
        })
    }
    async fn wait(&self) {
        tokio::time::timeout(WAIT, self.reached.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
    }
    fn release(&self) {
        self.released.add_permits(1);
    }
    async fn before_reply(&self) {
        if self.first.swap(false, Ordering::SeqCst) {
            self.reached.add_permits(1);
            tokio::time::timeout(WAIT, self.released.acquire())
                .await
                .unwrap()
                .unwrap()
                .forget();
        }
    }
}

impl World {
    fn now(&self) -> i64 {
        NOW + self.started.elapsed().as_secs() as i64
    }

    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }

    fn initial(&self, codec: &Codec) -> Vec<u8> {
        let model = self.model.lock().unwrap();
        let mut frames = Self::frame(codec, 10301, &model.role_value);
        frames.extend(Self::frame(codec, 10302, &model.assets));
        frames
    }

    fn response(&self, codec: &Codec, command: u16, sent: &Value) -> Option<Vec<u8>> {
        let mut model = self.model.lock().unwrap();
        Some(match command {
            23606=>Self::frame(codec,23606,&json!({"ref_time":100,"camp_type":0,"list":[{"id":1,"price":0,"gain":100,"num":model.gold_used,"max":2},{"id":2,"price":20,"gain":200,"num":0,"max":10},{"id":3,"price":50,"gain":500,"num":0,"max":10}]})),
            23607=>{assert_eq!(sent,&json!({"id":1}));model.gold_used+=1;Self::frame(codec,23607,&json!({"code":1,"id":1,"msg":"free"}))},
            1199 => Self::frame(codec, 1199, &json!({"time":self.now()})),
            10300 => {
                let mut frames = Self::frame(codec, 10301, &model.role_value);
                frames.extend(Self::frame(codec, 10302, &model.assets));
                frames
            }
            10500 => {
                let mut frames = Self::frame(
                    codec,
                    10500,
                    &json!({"volume":999,"open_times":0,"item_list":[]}),
                );
                frames.extend(Self::frame(codec, 10504, &json!({"item_list":[]})));
                frames
            }
            11000 => Self::frame(codec, 11000, &model.roster),
            23805 => Self::frame(codec, 23805, &model.activity),
            23800 => Self::frame(codec, 23800, &model.orders),
            13017 => Self::frame(codec, 13017, &json!({"hook_time":0,"list":[]})),
            23806 => {
                let claimed = model.orders["order_list"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| row["status"] == 3)
                    .map(|row| json!({"order_id":row["order_id"]}))
                    .collect::<Vec<_>>();
                model.orders["order_list"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|row| row["status"] != 3);
                Self::frame(
                    codec,
                    23806,
                    &json!({"flag":1,"msg":"","order_list":claimed}),
                )
            }
            23802 => {
                let id = sent["order_id"].as_u64().unwrap();
                assert!(
                    model.assigned.insert(id),
                    "The coordinator replayed an original assignment"
                );
                let row = model.orders["order_list"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["order_id"] == id)
                    .unwrap();
                assert_eq!(row["status"], 1);
                row["status"] = json!(2);
                row["end_time"] = json!(self.now() + 3600);
                row["assign_ids"] = sent["assign_ids"].clone();
                let energy = model.assets["energy"].as_u64().unwrap();
                model.assets["energy"] = json!(energy.checked_sub(2000).unwrap());
                if model.unknown_first_assignment {
                    model.unknown_first_assignment = false;
                    return None;
                }
                let mut frames = Self::frame(codec, 10302, &model.assets);
                frames.extend(Self::frame(codec, 23802, &json!({"flag":1,"msg":""})));
                frames
            }
            other => panic!("Unexpected caretaker native command: {other}"),
        })
    }

    fn logs(&self) -> Vec<Logged> {
        self.logs.lock().unwrap().clone()
    }

    fn writes(&self) -> Vec<(usize, u16, Value)> {
        self.logs()
            .into_iter()
            .enumerate()
            .flat_map(|(index, log)| {
                log.commands.into_iter().filter_map(move |(command, sent)| {
                    matches!(command, 13018 | 23806 | 23802 | 23804)
                        .then_some((index, command, sent))
                })
            })
            .collect()
    }
}

struct Server {
    address: SocketAddr,
    world: Arc<World>,
    cancel: CancellationToken,
    returned: tokio::task::JoinHandle<()>,
}

impl Server {
    async fn new(unknown_first_assignment: bool) -> Self {
        Self::with_pause(unknown_first_assignment, None).await
    }

    async fn with_pause(
        unknown_first_assignment: bool,
        clock_pause: Option<Arc<ClockPause>>,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let world = Arc::new(World {
            model: Mutex::new(Model::new(unknown_first_assignment)),
            logs: Mutex::new(Vec::new()),
            started: std::time::Instant::now(),
            clock_pause,
        });
        let cancel = CancellationToken::new();
        let ending = cancel.clone();
        let shared = world.clone();
        let returned = tokio::spawn(async move {
            let mut connected = JoinSet::new();
            loop {
                tokio::select! {
                    _ = ending.cancelled() => break,
                    result = listener.accept() => {
                        let (stream, _) = result.unwrap();
                        let id = {
                            let mut logs = shared.logs.lock().unwrap();
                            let id = logs.len();
                            logs.push(Logged { commands:Vec::new(), closed:false });
                            id
                        };
                        connected.spawn(serve_connection(shared.clone(), stream, id));
                    }
                }
            }
            while let Some(result) = connected.join_next().await {
                result.unwrap();
            }
        });
        Self {
            address,
            world,
            cancel,
            returned,
        }
    }

    async fn services(
        &self,
        sources: &Sources,
        count: usize,
        offset: usize,
    ) -> (Vec<LoginService>, Vec<origin_staged::Transport>) {
        let mut services = Vec::new();
        let mut http = Vec::new();
        for index in offset..offset + count {
            let session = Session::connect_with_heartbeat(
                self.address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &CancellationToken::new(),
                Duration::from_secs(600),
            )
            .await
            .unwrap();
            let (service, transport) = LoginService::caretaker32_preconnected_fixture(
                session,
                sources.destination.join(format!("native-leases-{index}")),
                &sources.role,
            )
            .await;
            services.push(service);
            http.push(transport);
        }
        (services, http)
    }

    async fn wait_closed(&self, count: usize) {
        tokio::time::timeout(WAIT, async {
            loop {
                if self.world.logs().iter().filter(|row| row.closed).count() >= count {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("An original native caretaker connection was not closed");
    }

    async fn finish(self) {
        self.cancel.cancel();
        tokio::time::timeout(WAIT, self.returned)
            .await
            .expect("The original native caretaker server did not finish")
            .unwrap();
    }
}

async fn serve_connection(world: Arc<World>, mut stream: TcpStream, id: usize) {
    let codec = Codec::bundled().unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    stream.read_exact(&mut preamble).await.unwrap();
    assert_eq!(preamble, PREAMBLE);
    if stream.write_all(&world.initial(codec)).await.is_err() {
        world.logs.lock().unwrap()[id].closed = true;
        return;
    }
    let mut signed = false;
    loop {
        let size = match stream.read_u32().await {
            Ok(size) => size,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::UnexpectedEof
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                break
            }
            Err(error) => panic!("Native caretaker loopback read failed: {error}"),
        };
        assert!((2..=4 * 1024 * 1024).contains(&size));
        let command = stream.read_u16().await.unwrap();
        let mut body = vec![0; size as usize - 2];
        stream.read_exact(&mut body).await.unwrap();
        if command == 1197 {
            assert!(!signed);
            assert_eq!(body.len(), 44);
            signed = true;
            world.logs.lock().unwrap()[id]
                .commands
                .push((1197, Value::Null));
            continue;
        }
        assert_eq!(signed, needs_signature(command), "{command}");
        signed = false;
        let mut used = 0;
        let sent = codec::decode_fields(
            &codec.schema.send[&command.to_string()],
            &body,
            &mut used,
            0,
        )
        .unwrap();
        assert_eq!(used, body.len());
        world.logs.lock().unwrap()[id]
            .commands
            .push((command, sent.clone()));
        if command == 1199 {
            if let Some(pause) = &world.clock_pause {
                pause.before_reply().await;
            }
        }
        let Some(response) = world.response(codec, command, &sent) else {
            break;
        };
        if stream.write_all(&response).await.is_err() {
            break;
        }
    }
    world.logs.lock().unwrap()[id].closed = true;
}

struct Sources {
    _root: tempfile::TempDir,
    source: PathBuf,
    destination: PathBuf,
    accounts: crate::accounts::Store,
    settings: crate::settings::Store,
    runtime: RuntimeStore,
    role: Role,
    identity: String,
    accounts_before: Vec<u8>,
    settings_before: Vec<u8>,
    params_before: Vec<u8>,
    care_before: Vec<u8>,
}

impl Sources {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy-source");
        let destination = root.path().join("native-stores");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(&destination).unwrap();
        let mut care = crate::care::defaults();
        for section in ["daily", "gem", "goldtouch", "exploration"] {
            care[section]["enabled"] = json!(false);
        }
        care["dispatch"]["enabled"] = json!(true);
        care["dispatch"]["idle_enabled"] = json!(false);
        care["dispatch"]["diamond_refresh"] = json!(false);
        care["dispatch"]["unlimited"] = json!(false);
        care["dispatch"]["cycle_gold"] = json!(0);
        care["dispatch"]["day_gold"] = json!(0);
        care["dispatch"]["max_orders"] = json!(1);
        care["dispatch"]["max_refresh"] = json!(0);
        care["dispatch"]["interval_min"] = json!(1);
        care["monitor"]["adaptive"] = json!(false);
        care["monitor"]["max_interval_min"] = json!(1);
        std::fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&json!({"dispatch":{
                "max_orders":1,"claim_first":false,"auto_refresh":false,"dry_run":false
            }}))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            source.join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
        let settings = crate::settings::Store::new(destination.join("settings.protected"));
        settings.import_folder(None, &source).unwrap();
        let role = crate::dispatch_execute::tests::Fixture::assignment(0)
            .context
            .role()
            .clone();
        let identity =
            crate::spending::identity("account", "gjx", role.rid, &role.server_id).unwrap();
        let accounts = crate::accounts::Store::new(destination.join("accounts.json"));
        accounts
            .add(
                None,
                NewAccount {
                    account: "account".into(),
                    password: zeroize::Zeroizing::new(PASSWORD.into()),
                    channel: Channel::Gjx,
                    note: "actual selected caretaker native fixture".into(),
                    enabled: true,
                    binding: Some(Binding::from(&role)),
                },
            )
            .unwrap();
        let runtime = RuntimeStore::new(destination.join("caretaker.protected")).unwrap();
        let head = runtime.snapshot().unwrap();
        runtime.set_enabled(head.revision.as_deref(), true).unwrap();
        Self {
            accounts_before: std::fs::read(destination.join("accounts.json")).unwrap(),
            settings_before: std::fs::read(destination.join("settings.protected")).unwrap(),
            params_before: std::fs::read(source.join("task_params.json")).unwrap(),
            care_before: std::fs::read(source.join("unattended_settings.json")).unwrap(),
            _root: root,
            source,
            destination,
            accounts,
            settings,
            runtime,
            role,
            identity,
        }
    }

    fn request(&self) -> CaretakerRequest {
        CaretakerRequest {
            accounts: self.accounts.clone(),
            settings: self.settings.clone(),
            runtime: self.runtime.clone(),
            reward_journal: self.destination.join("free-rewards-v1.sqlite3"),
        }
    }

    fn row(&self) -> Value {
        self.runtime.snapshot().unwrap().ledger.value()["roles"][&self.identity].clone()
    }

    fn preserved(&self) {
        assert_eq!(
            std::fs::read(self.destination.join("accounts.json")).unwrap(),
            self.accounts_before
        );
        assert_eq!(
            std::fs::read(self.destination.join("settings.protected")).unwrap(),
            self.settings_before
        );
        assert_eq!(
            std::fs::read(self.source.join("task_params.json")).unwrap(),
            self.params_before
        );
        assert_eq!(
            std::fs::read(self.source.join("unattended_settings.json")).unwrap(),
            self.care_before
        );
        assert!(!self.source.join("diamond_spending.sqlite3").exists());
    }

    fn receipts(&self) -> Vec<(String, String, Option<String>)> {
        let db = rusqlite::Connection::open_with_flags(
            self.destination.join("free-rewards-v1.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = db.prepare(
            "SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1 ORDER BY rowid",
        ).unwrap();
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }

    fn events(&self) -> Vec<Value> {
        self.runtime.snapshot().unwrap();
        let db = rusqlite::Connection::open_with_flags(
            self.destination.join("caretaker-events.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = db
            .prepare("SELECT protected FROM caretaker_events ORDER BY sequence")
            .unwrap();
        let encoded = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        encoded
            .into_iter()
            .map(|raw| {
                let plain = crate::credentials::unprotect(&raw).unwrap();
                serde_json::from_slice(&plain).unwrap()
            })
            .collect()
    }
}

async fn wait_rounds(controller: &Controller, count: u64) -> CaretakerSnapshot {
    tokio::time::timeout(Duration::from_secs(150), async {
        loop {
            let state = controller
                .caretaker_snapshot()
                .expect("Original caretaker owner disappeared");
            if state.completed_rounds >= count {
                break state;
            }
            if state.error.is_some() {
                panic!(
                    "Original native caretaker stopped before round {count}: {}",
                    serde_json::to_string(&state).unwrap()
                );
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("The actual native caretaker rounds did not settle")
}

fn safe_snapshot(snapshot: &CaretakerSnapshot) {
    let raw = serde_json::to_string(snapshot).unwrap();
    for secret in [
        PASSWORD,
        "caretaker32-private-code",
        "caretaker32-private-token",
        "caretaker32-private-salt",
        "dpapi-user-v1",
    ] {
        assert!(!raw.contains(secret), "{secret}");
    }
}

fn changes<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter_map(|event| {
            let payload = &event["payload"];
            (payload["kind"] == "change" && payload["value"]["kind"] == kind)
                .then_some(&payload["value"]["value"])
        })
        .collect()
}

#[tokio::test]
async fn care32_native_two_rounds_use_finish_next_at_new_reservations_and_original_disconnects() {
    let sources = Sources::new();
    let server = Server::new(false).await;
    let (services, http) = server.services(&sources, 4, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_caretaker(sources.request()).unwrap();
    let first = wait_rounds(&controller, 1).await;
    safe_snapshot(&first);
    let first_row = sources.row();
    let first_next = first_row["next_at"].as_f64().unwrap().ceil() as i64;
    let first_success = first_row["maintenance_success_at"].as_f64().unwrap() as i64;
    assert_eq!(first_next, first_success + 60);
    assert_eq!(first_row["maintenance_state"], "done");
    assert_eq!(first_row["maintenance_evidence"]["assignmentsConfirmed"], 1);
    assert_eq!(first_row["energy"], 8000);
    server.wait_closed(2).await;
    let requests = server.world.logs();
    assert_eq!(requests.len(), 4);
    assert!(requests[0].closed && requests[1].closed);
    assert!(requests[2].commands.is_empty() && requests[3].commands.is_empty());
    let first_run = first.last_run_id.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(server.world.writes().len(), 1);
    assert_eq!(server.world.logs()[2].commands.len(), 0);
    let second = wait_rounds(&controller, 2).await;
    safe_snapshot(&second);
    assert_eq!(second.completed_rounds, 2);
    assert_ne!(second.last_run_id.as_deref(), Some(first_run.as_str()));
    controller.stop_caretaker(&id).await.unwrap();
    assert!(controller.caretaker_snapshot().is_none());
    assert!(!sources.runtime.snapshot().unwrap().is_enabled());
    assert!(!sources.runtime.snapshot().unwrap().has_pending());
    server.wait_closed(4).await;
    let writes = server.world.writes();
    assert_eq!(
        writes.iter().map(|row| row.1).collect::<Vec<_>>(),
        vec![23802, 23802]
    );
    assert_eq!(
        writes
            .iter()
            .map(|row| row.2["order_id"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![100, 101]
    );
    assert_eq!(
        writes.iter().map(|row| row.0).collect::<Vec<_>>(),
        vec![1, 3]
    );
    let final_row = sources.row();
    assert_eq!(final_row["energy"], 6000);
    assert_eq!(final_row["maintenance_state"], "done");
    assert_eq!(
        final_row["next_at"].as_f64().unwrap(),
        final_row["maintenance_success_at"].as_f64().unwrap() + 60.0
    );
    let receipts = sources.receipts();
    assert_eq!(receipts.len(), 2);
    assert!(receipts
        .iter()
        .all(|row| row.0 == "confirmed" && row.2.is_some()));
    let events = sources.events();
    let reserves = changes(&events, "reserve");
    assert_eq!(reserves.len(), 2);
    assert_ne!(reserves[0]["id"], reserves[1]["id"]);
    assert!(reserves[1]["witness"]["at"].as_i64().unwrap() >= first_next);
    assert_eq!(changes(&events, "finish_tracked").len(), 2);
    assert!(http.iter().all(|transport| transport.completed().0 == 0));
    sources.preserved();
    let state = controller.snapshot().await;
    assert!(!state.active && !state.holds_sessions && state.caretaker_settled);
    assert!(state.cleanup_error.is_none() && state.caretaker_error.is_none());
    drop(controller);
    server.finish().await;
}

#[tokio::test]
async fn care32_native_sleep_stop_and_explicit_restart_preserve_next_at_without_replay() {
    let sources = Sources::new();
    let server = Server::new(false).await;
    let (services, http) = server.services(&sources, 2, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_caretaker(sources.request()).unwrap();
    wait_rounds(&controller, 1).await;
    let row = sources.row();
    let receipts = sources.receipts();
    controller.stop_caretaker(&id).await.unwrap();
    server.wait_closed(2).await;
    assert!(!sources.runtime.snapshot().unwrap().is_enabled());
    assert!(controller.start_caretaker(sources.request()).is_err());
    assert_eq!(server.world.writes().len(), 1);
    assert_eq!(sources.row(), row);
    assert_eq!(sources.receipts(), receipts);
    assert!(http.iter().all(|transport| transport.completed().0 == 0));
    drop(controller);

    let reopened = RuntimeStore::new(sources.destination.join("caretaker.protected")).unwrap();
    let before = reopened.snapshot().unwrap();
    assert!(!before.is_enabled() && !before.has_pending());
    reopened
        .set_enabled(before.revision.as_deref(), true)
        .unwrap();
    let (services, restart_http) = server.services(&sources, 1, 2).await;
    let restarted = Controller::caretaker32_connected_fixture(services);
    let resumed = restarted.start_caretaker(sources.request()).unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            let state = restarted.caretaker_snapshot().unwrap();
            assert_eq!(state.completed_rounds, 0);
            assert!(
                state.error.is_none(),
                "{}",
                serde_json::to_string(&state).unwrap()
            );
            if restart_http[0].completed().0 == 0
                && server.world.logs().get(2).is_some_and(|log| log.closed)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(server.world.writes().len(), 1);
    assert_eq!(sources.row(), row);
    assert_eq!(sources.receipts(), receipts);
    restarted.stop_caretaker(&resumed).await.unwrap();
    assert!(!reopened.snapshot().unwrap().is_enabled());
    sources.preserved();
    drop(restarted);
    server.finish().await;
}

#[tokio::test]
async fn care32_native_unknown_assignment_stays_blocked_across_stop_and_new_controller() {
    let sources = Sources::new();
    let server = Server::new(true).await;
    let (services, http) = server.services(&sources, 2, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_caretaker(sources.request()).unwrap();
    wait_rounds(&controller, 1).await;
    assert_eq!(sources.row()["maintenance_state"], "blocked");
    let receipts = sources.receipts();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].0, "attempted");
    assert_eq!(server.world.writes().len(), 1);
    controller.stop_caretaker(&id).await.unwrap();
    server.wait_closed(2).await;
    assert!(http.iter().all(|transport| transport.completed().0 == 0));
    drop(controller);
    let original = sources.row();
    let before = sources.runtime.snapshot().unwrap();
    sources
        .runtime
        .set_enabled(before.revision.as_deref(), true)
        .unwrap();
    let (services, restart_http) = server.services(&sources, 1, 2).await;
    let restarted = Controller::caretaker32_connected_fixture(services);
    let resumed = restarted.start_caretaker(sources.request()).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let snapshot = restarted.caretaker_snapshot().unwrap();
    assert_eq!(snapshot.completed_rounds, 0);
    assert!(snapshot.error.is_none());
    assert_eq!(sources.row(), original);
    assert_eq!(sources.receipts(), receipts);
    assert_eq!(server.world.writes().len(), 1);
    assert_eq!(restart_http[0].completed().1.len(), 0);
    assert!(server.world.logs()[2].commands.is_empty());
    restarted.stop_caretaker(&resumed).await.unwrap();
    assert!(!sources.runtime.snapshot().unwrap().is_enabled());
    assert_eq!(sources.row(), original);
    assert_eq!(sources.receipts(), receipts);
    sources.preserved();
    drop(restarted);
    server.wait_closed(3).await;
    server.finish().await;
}

#[tokio::test]
async fn care32_native_stop_during_original_clock_wait_closes_probe_without_reserving() {
    let sources = Sources::new();
    let pause = ClockPause::new();
    let server = Server::with_pause(false, Some(pause.clone())).await;
    let (services, http) = server.services(&sources, 1, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_caretaker(sources.request()).unwrap();
    pause.wait().await;
    tokio::time::timeout(WAIT, controller.stop_caretaker(&id))
        .await
        .unwrap()
        .unwrap();
    assert!(controller.caretaker_snapshot().is_none());
    assert!(!sources.runtime.snapshot().unwrap().is_enabled());
    assert!(!sources.runtime.snapshot().unwrap().has_pending());
    pause.release();
    server.wait_closed(1).await;
    assert!(server.world.writes().is_empty());
    assert_eq!(
        server.world.logs()[0]
            .commands
            .iter()
            .map(|row| row.0)
            .collect::<Vec<_>>(),
        vec![1197, 1199],
    );
    assert!(http.iter().all(|transport| transport.completed().0 == 0));
    assert!(changes(&sources.events(), "reserve").is_empty());
    assert!(!sources.destination.join("free-rewards-v1.sqlite3").exists());
    sources.preserved();
    drop(controller);
    server.finish().await;
}

#[path = "caretaker_desktop_native_tests.rs"]
mod desktop;
#[path="care_gold_desktop_tests.rs"]mod care_gold_desktop_tests;
