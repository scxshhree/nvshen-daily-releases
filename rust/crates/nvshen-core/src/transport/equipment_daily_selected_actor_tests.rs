use super::*;
#[path = "equipment_fixture297.rs"]
pub(in crate::transport) mod equipment_fixture297;
use crate::{
    economic_callers::{EconomicSelection, ExecutionAdmission},
    login::gateway::Role,
    settings::{Snapshot as SettingsSnapshot, Store},
};

pub(crate) const NOW: i64 = 1_793_621_877;
const WAIT: Duration = Duration::from_secs(9);
fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}
fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}
fn daily(value: u32, finish: u8) -> Value {
    json!({"quest_list":[{"id":90024,"finish":finish,"accept_time":NOW,
        "progress":[{"id":-7,"finish":u8::from(value>0),"target":0,"target_val":1,
            "value":value,"ext_data":[]}]}]})
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    None,
    Cancel,
    Eof,
    Partial,
    Timeout,
    ServerClose,
    Role,
    Settings,
    Source,
    StalePreview,
    StaleAck,
    DuplicateAck,
    NoAck,
    NegativeAck,
    NoDaily,
    ProgressId,
    Submitted,
    NetCost,
    GoldRestore,
    HistoryOverflow,
    StrayInventoryFrame,
}
pub(crate) struct Spec {
    pub(crate) ready: Option<u32>,
    pub(crate) coin: u32,
    pub(crate) capacity: u16,
    pub(crate) batch_coin: u32,
    pub(crate) before_daily: Value,
    pub(crate) hook: u16,
    pub(crate) fault: Fault,
    pub(crate) post: bool,
}
impl Default for Spec {
    fn default() -> Self {
        Self {
            ready: Some(40102),
            coin: 50000,
            capacity: 1,
            batch_coin: 1056,
            before_daily: daily(0, 0),
            hook: 0,
            fault: Fault::None,
            post: false,
        }
    }
}
struct Settings {
    source: tempfile::TempDir,
    _destination: tempfile::TempDir,
    store: Store,
    saved: SettingsSnapshot,
    execution: ExecutionAdmission,
    selected: EconomicSelection,
    original: Vec<u8>,
}
impl Settings {
    fn new(row:Value)->Self{Self::with_imported_lock(row,false)}
    fn with_imported_lock(row: Value, seed_original_lock:bool) -> Self {
        let source = tempfile::tempdir().unwrap();
        if seed_original_lock {std::fs::write(source.path().join("unattended.lock"),b"").unwrap();}
        let destination = tempfile::tempdir().unwrap();
        let original = serde_json::to_vec(&json!({"equipmake":row})).unwrap();
        std::fs::write(source.path().join("task_params.json"), &original).unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let execution = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let selected = execution.select(&["equipmake".into()]).unwrap();
        Self {
            source,
            _destination: destination,
            store,
            saved,
            execution,
            selected,
            original,
        }
    }
}
struct Control {
    cancel: CancellationToken,
    stop: CancellationToken,
    store: Store,
    revision: Option<String>,
    source: std::path::PathBuf,
}
#[derive(Debug, Default)]
pub(crate) struct PeerReport {
    pub(crate) requests: Vec<(u16, Value)>,
    signatures: usize,
    errors: Vec<String>,
    clean_end: bool,
}
async fn wire(peer: &mut TcpStream, codec: &Codec) -> Result<Option<(u16, Value)>, String> {
    let mut header = [0; 4];
    if peer
        .read(&mut header[..1])
        .await
        .map_err(|error| error.to_string())?
        == 0
    {
        return Ok(None);
    }
    peer.read_exact(&mut header[1..])
        .await
        .map_err(|error| error.to_string())?;
    let size = u32::from_be_bytes(header) as usize;
    if !(2..=4096).contains(&size) {
        return Err("fixture outbound frame limit".into());
    }
    let mut body = vec![0; size];
    peer.read_exact(&mut body)
        .await
        .map_err(|error| error.to_string())?;
    let command = u16::from_be_bytes(body[..2].try_into().unwrap());
    let fields = codec
        .schema
        .send
        .get(&command.to_string())
        .ok_or("unknown outbound command")?;
    let mut position = 0;
    let data = codec::decode_fields(fields, &body[2..], &mut position, 0)
        .map_err(|error| error.to_string())?;
    if position != size - 2 {
        return Err("fixture outbound tail".into());
    }
    Ok(Some((command, data)))
}
async fn serve(peer: TcpStream, spec: Spec, control: Control) -> PeerReport {
    serve_with_origin(peer, spec, control, tokio::time::Instant::now()).await
}
async fn serve_with_origin(
    mut peer: TcpStream,
    spec: Spec,
    control: Control,
    started: tokio::time::Instant,
) -> PeerReport {
    let codec = Codec::bundled().unwrap();
    let mut report = PeerReport::default();
    let mut attempted = false;
    let mut fired = false;
    loop {
        let (command, data) = match tokio::time::timeout(WAIT, wire(&mut peer, codec)).await {
            Ok(Ok(Some(value))) => value,
            Ok(Ok(None)) => {
                report.clean_end = true;
                break;
            }
            Ok(Err(error)) => {
                report.errors.push(error);
                break;
            }
            Err(_) => {
                report.errors.push("peer cleanup deadline".into());
                break;
            }
        };
        if command == 1197 {
            report.signatures += 1;
            continue;
        }
        report.requests.push((command, data.clone()));
        let was_post = attempted;
        let now = NOW + i64::try_from(started.elapsed().as_secs()).unwrap();
        let mut response = match command {
            10400 => {
                let value = if !attempted {
                    spec.before_daily.clone()
                } else {
                    match spec.fault {
                        Fault::NoDaily => daily(0, 0),
                        Fault::Submitted => daily(1, 2),
                        Fault::ProgressId => {
                            let mut value = daily(1, 1);
                            value["quest_list"][0]["progress"][0]["id"] = json!(8);
                            value
                        }
                        _ => daily(1, 1),
                    }
                };
                frame(10400, value)
            }
            10300 => frame(
                10302,
                json!({
                    "lev":80,"coin":if attempted {spec.coin.saturating_sub(1056)}else{spec.coin},
                    "gold":100,"red_gold":7,
                }),
            ),
            1199 => frame(1199, json!({"time":now})),
            10501 => {
                assert_eq!(data, json!({}));
                let materials = native::ROOTS
                    .iter()
                    .enumerate()
                    .filter(|(_, root)| !attempted || spec.ready != Some(**root))
                    .map(|(index, root)| json!({"id":index+1,"base_id":root-1,"quantity":3}))
                    .collect::<Vec<_>>();
                let mut bytes = frame(
                    10501,
                    json!({"volume":100,"open_times":0,"item_list":materials}),
                );
                if let Some(product) = spec.ready.filter(|_| attempted) {
                    bytes.extend(frame(
                        10505,
                        json!({"item_list":[{"id":5,"base_id":product,"quantity":1}]}),
                    ));
                }
                bytes
            }
            11079 => {
                let root = data["base_id"]
                    .as_u64()
                    .and_then(|root| u32::try_from(root).ok())
                    .unwrap();
                if !native::ROOTS.contains(&root) || data["num"] != 1 {
                    report.errors.push("invalid fixed preview".into());
                    break;
                }
                let ready = spec.ready == Some(root);
                frame(
                    11079,
                    json!({"type":if ready {0}else{1},
                    "coin":if ready {spec.batch_coin}else{0},
                    "list":[{"bid":root,"num":if ready {spec.capacity}else{0}}]}),
                )
            }
            11080 => {
                attempted = true;
                if data["num"] != 1 || data["base_id"] != json!(spec.ready) {
                    report.errors.push("invalid fixed mutation".into());
                    break;
                }
                let mut bytes = vec![];
                if spec.fault == Fault::StrayInventoryFrame {
                    bytes.extend(frame(
                        10505,
                        json!({"item_list":[{"id":999,"base_id":40101,"quantity":8}]}),
                    ));
                    bytes.extend(frame(
                        10512,
                        json!({"item_list":[{"id":888,"base_id":40102,"quantity":47}]}),
                    ));
                }
                if spec.fault == Fault::NetCost {
                    bytes.extend(frame(
                        10305,
                        json!({"assets":[{"label":1,"val":spec.coin-2000}]}),
                    ));
                }
                if spec.fault == Fault::GoldRestore {
                    bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":99}]})));
                }
                bytes.extend(frame(
                    10305,
                    json!({"assets":[{"label":1,"val":spec.coin-1056}]}),
                ));
                if spec.fault == Fault::GoldRestore {
                    bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":100}]})));
                }
                if spec.fault != Fault::NoAck {
                    bytes.extend(frame(
                        11080,
                        json!({
                            "result":u8::from(spec.fault!=Fault::NegativeAck),"msg":"",
                        }),
                    ));
                }
                if spec.fault == Fault::DuplicateAck {
                    bytes.extend(frame(11080, json!({"result":1,"msg":""})));
                }
                if spec.fault == Fault::HistoryOverflow {
                    for _ in 0..129 {
                        bytes.extend(frame(12741, json!({"msg":""})));
                    }
                }
                bytes
            }
            _ => {
                report.errors.push(format!("unexpected command{command}"));
                break;
            }
        };
        if !fired && command == spec.hook && was_post == spec.post {
            fired = true;
            match spec.fault {
                Fault::Cancel => control.cancel.cancel(),
                Fault::Settings => {
                    control
                        .store
                        .save_task(
                            control.revision.as_deref(),
                            "equipmake",
                            json!({"dry_run":true}),
                        )
                        .unwrap();
                }
                Fault::Source => {
                    std::fs::write(&control.source, b"{}").unwrap();
                }
                Fault::Eof => {
                    let _ = peer.shutdown().await;
                    report.clean_end = true;
                    break;
                }
                Fault::Partial => {
                    peer.write_all(&[0, 0, 0, 10, 0]).await.unwrap();
                    let _ = peer.shutdown().await;
                    report.clean_end = true;
                    break;
                }
                Fault::Timeout | Fault::NoAck => {
                    if spec.fault == Fault::NoAck {
                        peer.write_all(&response).await.unwrap();
                    }
                    control.stop.cancelled().await;
                    continue;
                }
                Fault::ServerClose => {
                    response = frame(10310, json!({"is_show":1,"msg":"fixture-close"}));
                }
                Fault::Role => {
                    let mut prefix = frame(
                        10301,
                        json!({"rid":8,"srv_id":"ns_300","name":"Other","lev":80}),
                    );
                    prefix.extend(response);
                    response = prefix;
                }
                Fault::StalePreview => {
                    let mut prefix = frame(
                        11079,
                        json!({"type":0,"coin":1056,
                        "list":[{"bid":40102,"num":1}]}),
                    );
                    prefix.extend(response);
                    response = prefix;
                }
                Fault::StaleAck => {
                    response.extend(frame(11080, json!({"result":1,"msg":""})));
                }
                _ => {}
            }
        }
        if let Err(error) = peer.write_all(&response).await {
            report.errors.push(error.to_string());
            break;
        }
    }
    report
}
pub(crate) struct Harness {
    settings: Settings,
    pub(crate) session: Session,
    pub(crate) cancel: CancellationToken,
    pub(crate) admission: ServerSelectedDailyAdmission,
    actor: tokio::task::JoinHandle<()>,
    peer: tokio::task::JoinHandle<PeerReport>,
}
pub(crate) struct Run {
    pub(crate) result: Result<Value, Error>,
    pub(crate) peer: PeerReport,
    pub(crate) states: Vec<String>,
    pub(crate) diagnostic: Option<CloseDiagnostic>,
    pub(crate) joined: bool,
    pub(crate) ledger_exists: bool,
    pub(crate) storage_readable: bool,
    source_unchanged: bool,
    _settings: Settings,
}
impl Harness {
    pub(crate) async fn start(row: Value, spec: Spec) -> Self {
        Self::start_inner(row, spec, true).await
    }
    pub(crate) async fn start_unleased(row: Value, spec: Spec) -> Self {
        Self::start_inner(row, spec, false).await
    }
    async fn start_inner(row: Value, spec: Spec, acquire: bool) -> Self {
        let settings = Settings::with_imported_lock(row,spec.fault==Fault::Settings);
        let (session, mut actor, mut peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(3600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        if !acquire {
            let initial_assets = frame(
                10302,
                json!({"lev":80,"coin":spec.coin,"gold":100,"red_gold":7}),
            );
            peer.write_all(&initial_assets).await.unwrap();
            tokio::time::timeout(WAIT, actor.stream.readable())
                .await
                .unwrap()
                .unwrap();
            actor.drain_scope_input().unwrap();
        }
        let clock = actor
            .native_clock
            .as_ref()
            .unwrap()
            .observation(actor.session_nonce)
            .unwrap();
        let admission = settings
            .execution
            .server_selected_equipment_daily(&settings.selected, &session, &role(), &scope, &clock)
            .unwrap();
        let admission =
            if !acquire || admission.options().dry_run() || admission.options().disabled() {
                admission
            } else {
                admission.acquire_write("fixture", "gjx").unwrap()
            };
        let cancel = CancellationToken::new();
        let control = Control {
            cancel: cancel.clone(),
            stop: session.stop.clone(),
            store: settings.store.clone(),
            revision: settings.saved.revision.clone(),
            source: settings.source.path().join("task_params.json"),
        };
        let actor = tokio::spawn(actor.run());
        let peer = tokio::spawn(serve_with_origin(peer, spec, control, started));
        Self {
            settings,
            session,
            cancel,
            admission,
            actor,
            peer,
        }
    }
    pub(crate) fn journal(&self) -> crate::economic::Journal {
        self.admission.journal().unwrap().clone()
    }
    pub(crate) fn execution(&self) -> &ExecutionAdmission {
        &self.settings.execution
    }
    pub(crate) fn selected(&self) -> &EconomicSelection {
        &self.settings.selected
    }
    pub(crate) fn path(&self) -> std::path::PathBuf {
        self.settings.source.path().join("diamond_spending.sqlite3")
    }
    pub(crate) fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.path()).unwrap()
    }
    pub(crate) async fn run(&self) -> Result<Value, Error> {
        self.session
            .run_selected_equipment_daily(self.admission.clone(), &self.cancel)
            .await
    }
    pub(crate) async fn finish(mut self, result: Result<Value, Error>) -> Run {
        let path = self.path();
        let first = self.session.close_diagnostic();
        let closed = tokio::time::timeout(WAIT, self.session.close())
            .await
            .is_ok();
        let actor_joined = match tokio::time::timeout(WAIT, &mut self.actor).await {
            Ok(value) => value.is_ok(),
            Err(_) => {
                self.actor.abort();
                let _ = self.actor.await;
                false
            }
        };
        let (peer, peer_joined) = match tokio::time::timeout(WAIT, &mut self.peer).await {
            Ok(Ok(value)) => (value, true),
            Ok(Err(error)) => (
                PeerReport {
                    errors: vec![error.to_string()],
                    ..PeerReport::default()
                },
                false,
            ),
            Err(_) => {
                self.peer.abort();
                let _ = self.peer.await;
                (PeerReport::default(), false)
            }
        };
        let ledger_exists = path.exists();
        let stored = (|| -> Result<Vec<String>, rusqlite::Error> {
            if !ledger_exists {
                return Ok(vec![]);
            }
            let db = rusqlite::Connection::open(&path)?;
            let present: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master
                WHERE type='table' AND name='equipment_daily_selected_v1')",
                [],
                |row| row.get(0),
            )?;
            if !present {
                return Ok(vec![]);
            }
            let mut statement =
                db.prepare("SELECT state FROM equipment_daily_selected_v1 ORDER BY rowid")?;
            let values = statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(values)
        })();
        let storage_readable = stored.is_ok();
        let states = stored.unwrap_or_default();
        let diagnostic = self.session.close_diagnostic();
        if let Some(first) = first {
            assert_eq!(Some(first), diagnostic);
        }
        let source_unchanged = std::fs::read(self.settings.source.path().join("task_params.json"))
            .ok()
            == Some(self.settings.original.clone());
        Run {
            result,
            peer,
            states,
            diagnostic,
            joined: closed && actor_joined && peer_joined,
            ledger_exists,
            storage_readable,
            source_unchanged,
            _settings: self.settings,
        }
    }
}
pub(crate) fn check(run: &Run) {
    assert!(run.joined);
    assert!(run.storage_readable);
    assert!(run.peer.clean_end);
    assert!(run.peer.errors.is_empty(), "{:?}", run.peer.errors);
    assert!(run
        .peer
        .requests
        .iter()
        .all(|(command, _)| [10400, 10300, 1199, 10501, 11079, 11080].contains(command)));
    assert!(
        run.peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11080)
            .count()
            <= 1
    );
    assert_eq!(run.diagnostic.as_ref().unwrap().heartbeat_clocks_started, 0);
}
fn commands(run: &Run) -> Vec<u16> {
    run.peer
        .requests
        .iter()
        .map(|(command, _)| *command)
        .collect()
}
#[cfg(windows)]
impl Harness {
    pub(crate) fn session_for_equipment_public_tests(&self) -> Session {
        Session {
            messages: self.session.messages.clone(),
            stop: self.session.stop.clone(),
            connected: self.session.connected.clone(),
            activity_epoch: self.session.activity_epoch.clone(),
            inventory_epoch: self.session.inventory_epoch.clone(),
            clock_sequence: self.session.clock_sequence.clone(),
            role_sequence: self.session.role_sequence.clone(),
            session_nonce: self.session.session_nonce,
            diagnostic: self.session.diagnostic.clone(),
        }
    }
    pub(crate) fn public_source(&self) -> &std::path::Path {
        self.settings.source.path()
    }
    pub(crate) fn public_destination(&self) -> &std::path::Path {
        self.settings._destination.path()
    }
    pub(crate) fn public_store(&self) -> &Store {
        &self.settings.store
    }
    pub(crate) fn public_execution(&self) -> ExecutionAdmission {
        let revision = self.settings.store.snapshot().unwrap().revision;
        ExecutionAdmission::load(
            &self.settings.store,
            revision.as_deref(),
            &self
                .settings
                ._destination
                .path()
                .join("free-rewards-v1.sqlite3"),
        )
        .unwrap()
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_one_fixed_write_confirms_product_and_material_in_bag() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    let evidence = run.result.as_ref().unwrap();
    assert_eq!(evidence["confirmedCompositions"], 1);
    assert_eq!(evidence["confirmedItems"], 1);
    assert_eq!(evidence["productIncrement"], 1);
    assert_eq!(evidence["materialDebit"], 3);
    assert_eq!(evidence["confirmedCoinDebit"], 1056);
    assert_eq!(run.states, vec!["confirmed"]);
    assert_eq!(
        commands(&run),
        vec![10400, 10300, 1199, 10501, 11079, 11080, 10501, 10400, 10300, 1199]
    );
    assert_eq!(run.peer.signatures, 8);
    assert!(run.source_unchanged);
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_first_ready_prefix_and_explicit_root_keep_num_one() {
    for (root, row) in [
        (40302, json!({"dry_run":false})),
        (40402, json!({"dry_run":false,"base_id":40402})),
    ] {
        let h = Harness::start(
            row,
            Spec {
                ready: Some(root),
                capacity: 10,
                batch_coin: 10560,
                ..Spec::default()
            },
        )
        .await;
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        assert_eq!(run.result.as_ref().unwrap()["root"], root);
        let preview = run
            .peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11079)
            .map(|(_, data)| data["base_id"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            preview,
            if root == 40302 {
                vec![40102, 40202, 40302]
            } else {
                vec![40402]
            }
        );
        assert!(run
            .peer
            .requests
            .iter()
            .filter(|(command, _)| [11079, 11080].contains(command))
            .all(|(_, data)| data["num"] == 1));
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_default_zero_ready_and_four_nonready_have_no_write_or_ledger() {
    for (row, spec, reads) in [
        (json!({}), Spec::default(), 5),
        (json!({"num":0,"dry_run":false}), Spec::default(), 0),
        (json!({"times":0,"dry_run":false}), Spec::default(), 0),
        (
            json!({"dry_run":false}),
            Spec {
                before_daily: daily(1, 1),
                ..Spec::default()
            },
            1,
        ),
        (
            json!({"dry_run":false}),
            Spec {
                before_daily: daily(1, 2),
                ..Spec::default()
            },
            1,
        ),
        (
            json!({"dry_run":true}),
            Spec {
                before_daily: daily(1, 2),
                ..Spec::default()
            },
            5,
        ),
        (
            json!({"dry_run":true}),
            Spec {
                ready: None,
                ..Spec::default()
            },
            8,
        ),
        (
            json!({"dry_run":false}),
            Spec {
                coin: 1055,
                ..Spec::default()
            },
            3,
        ),
    ] {
        let h = Harness::start(row, spec).await;
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        assert!(run.result.is_ok());
        assert_eq!(run.peer.requests.len(), reads);
        assert!(run.states.is_empty());
        assert!(!run.ledger_exists);
        assert!(!commands(&run).contains(&11080));
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_1056_boundary_and_independent_post_daily_are_required() {
    let h = Harness::start(
        json!({"dry_run":false}),
        Spec {
            coin: 1056,
            ..Spec::default()
        },
    )
    .await;
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(run.result.as_ref().unwrap()["coinAfter"], 0);
    for fault in [
        Fault::NoDaily,
        Fault::ProgressId,
        Fault::Submitted,
        Fault::NetCost,
        Fault::GoldRestore,
        Fault::NegativeAck,
        Fault::DuplicateAck,
        Fault::HistoryOverflow,
        Fault::StrayInventoryFrame,
    ] {
        let h = Harness::start(
            json!({"dry_run":false}),
            Spec {
                fault,
                ..Spec::default()
            },
        )
        .await;
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        assert_eq!(
            run.result.as_ref().unwrap_err().outcome,
            Outcome::UnknownWrite,
            "{fault:?}"
        );
        assert_eq!(run.states, vec!["attempted"]);
        assert_eq!(
            run.peer
                .requests
                .iter()
                .filter(|(command, _)| *command == 11080)
                .count(),
            1
        );
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_prequeue_cancel_and_prewire_drift_never_send11080() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    h.cancel.cancel();
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(run.result.as_ref().unwrap_err().outcome, Outcome::NotSent);
    assert!(run.peer.requests.is_empty());
    for fault in [
        Fault::Cancel,
        Fault::Settings,
        Fault::Source,
        Fault::Role,
        Fault::StalePreview,
        Fault::StaleAck,
    ] {
        let h = Harness::start(
            json!({"dry_run":false}),
            Spec {
                fault,
                hook: 11079,
                ..Spec::default()
            },
        )
        .await;
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        assert!(run.result.is_err(), "{fault:?}");
        assert!(!commands(&run).contains(&11080));
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_midread_and_postwire_failures_keep_diagnostic_and_pending() {
    for (hook, post) in [(10400, false), (11080, false), (10400, true), (1199, true)] {
        for fault in [
            Fault::Cancel,
            Fault::Eof,
            Fault::Partial,
            Fault::ServerClose,
            Fault::Timeout,
        ] {
            let h = Harness::start(
                json!({"dry_run":false}),
                Spec {
                    fault,
                    hook,
                    post,
                    ..Spec::default()
                },
            )
            .await;
            let result = h.run().await;
            let run = h.finish(result).await;
            check(&run);
            let error = run.result.as_ref().unwrap_err();
            if hook == 10400 && !post {
                assert_eq!(error.outcome, Outcome::UnconfirmedRead);
                assert!(run.states.is_empty());
            } else {
                assert_eq!(error.outcome, Outcome::UnknownWrite);
                assert_eq!(run.states, vec!["attempted"]);
            }
            if fault == Fault::ServerClose {
                assert_eq!(
                    run.diagnostic.as_ref().unwrap().reason,
                    CloseReason::ServerClosed
                );
                assert!(run
                    .diagnostic
                    .as_ref()
                    .unwrap()
                    .first_server_close
                    .is_some());
            }
            if fault == Fault::Partial {
                assert_eq!(
                    run.diagnostic.as_ref().unwrap().reason,
                    CloseReason::PeerEof
                );
                assert!(run.diagnostic.as_ref().unwrap().buffered_bytes > 0);
            }
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_foreign_arc_origin_equal_nonce_and_content_is_refused() {
    let settings = Settings::new(json!({"dry_run":false}));
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admitted = settings
        .execution
        .server_selected_equipment_daily(&settings.selected, &session, &role(), &scope, &clock)
        .unwrap();
    let mut foreign = session;
    foreign.diagnostic = Arc::new(CloseState::new());
    let actor = tokio::spawn(actor.run());
    let result = foreign
        .run_selected_equipment_daily(admitted, &CancellationToken::new())
        .await;
    foreign.close().await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    drop(peer);
    assert_eq!(result.unwrap_err().outcome, Outcome::NotSent);
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_actor_queued_cancel_and_missing_ack_never_allow_another_write() {
    let settings = Settings::new(json!({"dry_run":false}));
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = settings
        .execution
        .server_selected_equipment_daily(&settings.selected, &session, &role(), &scope, &clock)
        .unwrap()
        .acquire_write("fixture", "gjx")
        .unwrap();
    let cancel = CancellationToken::new();
    let (reply, receive) = oneshot::channel();
    assert!(session
        .messages
        .send(Message::SelectedEquipmentDaily {
            admission: Box::new(admission.clone()),
            cancel: cancel.clone(),
            reply,
        })
        .await
        .is_ok());
    cancel.cancel();
    let control = Control {
        cancel: cancel.clone(),
        stop: session.stop.clone(),
        store: settings.store.clone(),
        revision: settings.saved.revision.clone(),
        source: settings.source.path().join("task_params.json"),
    };
    let actor = tokio::spawn(actor.run());
    let peer = tokio::spawn(serve(peer, Spec::default(), control));
    let h = Harness {
        settings,
        session,
        cancel,
        admission,
        actor,
        peer,
    };
    let result = receive.await.unwrap().map(|result| result.evidence);
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(run.result.as_ref().unwrap_err().outcome, Outcome::NotSent);
    assert!(run.peer.requests.is_empty());
    assert!(run.states.is_empty());
    let h = Harness::start(
        json!({"dry_run":false}),
        Spec {
            fault: Fault::NoAck,
            hook: 11080,
            ..Spec::default()
        },
    )
    .await;
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(
        run.result.as_ref().unwrap_err().outcome,
        Outcome::UnknownWrite
    );
    assert_eq!(run.states, vec!["attempted"]);
    assert_eq!(
        run.diagnostic.as_ref().unwrap().reason,
        CloseReason::Timeout
    );
    assert_eq!(
        run.peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11080)
            .count(),
        1
    );
}
