//! Child of edges127; original111 fixtures produce every pending row on wire.
use super::super::*;
use std::collections::BTreeMap;
use std::cell::RefCell;
use rusqlite::types::Value as SqlValue;

#[derive(Clone, Debug, PartialEq)]
struct ExistingRows(BTreeMap<String, Vec<Vec<SqlValue>>>);

struct ActiveWriter {
    tag: &'static str,
    actual: Option<Arc<ActualPending>>,
    entered: u32,
    observed_identity: Option<String>,
    clock_origin:Option<(u32,Instant)>,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActiveWriter>> = const { RefCell::new(None) };
}

struct ActiveReset;
impl Drop for ActiveReset {
    fn drop(&mut self) { ACTIVE.with(|active| { active.borrow_mut().take(); }); }
}

fn install(tag: &'static str) -> ActiveReset {
    ACTIVE.with(|active| {
        assert!(active.borrow().is_none());
        *active.borrow_mut() = Some(ActiveWriter { tag, actual: None, entered: 0, observed_identity: None,clock_origin:None });
    });
    ActiveReset
}

pub(in crate::transport::recruit_native_read::action) fn retain_clock(tag:&'static str,time:u32,at:Instant) {
    ACTIVE.with(|active| {if let Some(active)=active.borrow_mut().as_mut().filter(|active|active.tag==tag) {
        assert!(active.clock_origin.replace((time,at)).is_none());
    }});
}
pub(in crate::transport::recruit_native_read::action) fn current_peer_clock()->Option<u32> {
    ACTIVE.with(|active| {let active=active.borrow();let active=active.as_ref()?;
        if !matches!(active.tag,"quick-free"|"quick-paid") {return None;}
        let (time,at)=active.clock_origin.expect("original quick fixture1199 sample is retained before competing work");
        Some(time.checked_add(u32::try_from(at.elapsed().as_secs()).unwrap()).unwrap())
    })
}

/// Test-fixture bridge only, after the old real selection and before native
/// queries. It performs a real queued competitor; no row is manually inserted.
pub(in crate::transport::recruit_native_read::action) async fn prepare_selected(
    tag: &'static str, source: &Path,
) {
    let selected = ACTIVE.with(|active| active.borrow().as_ref().is_some_and(|active| active.tag == tag));
    if !selected { return; }
    let actual = Box::pin(ActualPending::at_source(source)).await;
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        let active = active.as_mut().unwrap();
        assert_eq!(active.tag, tag); assert!(active.actual.is_none());
        active.actual = Some(Arc::new(actual));
    });
}

/// Passive observer at the actual old writer entry. It cannot admit a write,
/// create an owner or alter the actual return value/guard/SQL ordering.
pub(in crate::transport::recruit_native_read::action) fn writer_entered(
    tag: &'static str, journal: &Path, identity: &str,
) {
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        let Some(active) = active.as_mut().filter(|active| active.tag == tag) else { return; };
        let actual = active.actual.as_ref().expect("actual queued competing attempt must precede the writer");
        assert_eq!(journal.canonicalize().unwrap(), actual.fixture.journal().canonicalize().unwrap());
        let original = actual.before();
        let native_identity = crate::spending::identity(original["account"].as_str().unwrap(),
            original["channel"].as_str().unwrap(), original["rid"].as_u64().unwrap() as u32,
            original["server"].as_str().unwrap()).unwrap();
        assert_ne!(identity, native_identity, "the old writer exercises a native-role account alias");
        active.entered += 1; active.observed_identity = Some(identity.into());
        assert_eq!(active.entered, 1);
        actual.assert_preserved();
    });
}

fn assert_active_preserved(tag: &'static str) {
    ACTIVE.with(|active| {
        let active = active.borrow(); let active = active.as_ref().unwrap();
        assert_eq!(active.tag, tag); assert_eq!(active.entered, 1);
        assert!(active.observed_identity.is_some());
        active.actual.as_ref().unwrap().assert_preserved();
    });
}

fn attach(actual: Arc<ActualPending>) {
    ACTIVE.with(|active| {
        let mut active=active.borrow_mut();let active=active.as_mut().unwrap();
        assert!(active.actual.is_none());active.actual=Some(actual);
    });
}

fn existing_rows(path: &Path) -> ExistingRows {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let names = {
        let mut statement = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").unwrap();
        let names = statement.query_map([], |row| row.get::<_, String>(0)).unwrap()
            .collect::<std::result::Result<Vec<_>, _>>().unwrap();
        names
    };
    let mut tables = BTreeMap::new();
    for name in names {
        let quoted = name.replace('"', "\"\"");
        let mut statement = db.prepare(&format!("SELECT * FROM \"{quoted}\"")).unwrap();
        let count = statement.column_count();
        let values = statement.query_map([], |row| (0..count).map(|index| row.get::<_, SqlValue>(index)).collect::<std::result::Result<Vec<_>, _>>())
            .unwrap().collect::<std::result::Result<Vec<_>, _>>().unwrap();
        if !values.is_empty() { tables.insert(name, values); }
    }
    ExistingRows(tables)
}

struct ActualPending {
    fixture: Fixture,
    run: Run,
    snapshot: ExistingRows,
    raw_task: Vec<u8>,
}

impl ActualPending {
    async fn at_source(source: &Path) -> Self {
        let source = source.canonicalize().unwrap();
        assert!(source.join("task_params.json").is_file());
        let raw_task = fs::read(source.join("task_params.json")).unwrap();
        let root = tempfile::tempdir().unwrap();
        let settings = Store::new(root.path().join("reverse127.protected"));
        settings.import_folder(None, &source).unwrap();
        let saved = settings.snapshot().unwrap();
        settings.save_task(saved.revision.as_deref(), "recruit", Route::HighTicket.options()).unwrap();
        save_care(&settings, 0);
        let directory = root.path().join("accounts");
        fs::create_dir(&directory).unwrap();
        let accounts = directory.join("accounts.protected");
        let store = AccountStore::new(accounts.clone());
        let mut account = NewAccount::temporary("recruit71".into(), "synthetic-password".into(), Channel::Gjx);
        account.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        store.add(None, account).unwrap();
        let mut fixture = Fixture::bind(root, source.clone(), accounts, settings, Purpose::Manual).await;
        let run = fixture.run(Route::HighTicket, Fault::Tip, None).await;
        run.pending();
        assert_eq!(run.trace.draws().len(), 1);
        assert!(run.trace.draws()[0].complete);
        assert_eq!(run.rows[0].state, "wire_entered");
        assert!(run.rows[0].ack.is_none() && run.rows[0].known.is_none() && run.rows[0].terminal.is_none());
        assert!(run.entries.is_empty());
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), raw_task);
        let snapshot = existing_rows(&fixture.journal());
        Self { fixture, run, snapshot, raw_task }
    }

    async fn standalone() -> Self {
        let mut fixture = Fixture::new(Route::HighTicket, Purpose::Manual).await;
        let raw_task = fs::read(fixture.source.join("task_params.json")).unwrap();
        let run = fixture.run(Route::HighTicket, Fault::MissingAck, None).await;
        run.pending();
        assert_eq!(run.trace.draws().len(), 1);
        assert_eq!(run.rows[0].state, "wire_entered");
        assert!(run.entries.is_empty());
        let snapshot = existing_rows(&fixture.journal());
        Self { fixture, run, snapshot, raw_task }
    }

    fn before(&self) -> Value { serde_json::from_str(&self.run.rows[0].before).unwrap() }

    fn assert_preserved(&self) {
        assert_eq!(existing_rows(&self.fixture.journal()), self.snapshot);
        assert_eq!(draw_rows(&self.fixture.journal()), self.run.rows);
        assert_eq!(ledger(&self.fixture.journal()), self.run.entries);
        assert_eq!(fs::read(self.fixture.source.join("task_params.json")).unwrap(), self.raw_task);
        let journal = original_journal(&self.fixture, &self.run.rows[0]);
        let pending = journal.recruit_pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["id"], self.run.rows[0].id);
        assert_eq!(pending[0]["replayAuthorized"], false);
    }
}

fn role_from_actual(before: &Value) -> crate::login::gateway::Role {
    let actual = &before["source"]["selection"]["role"];
    let rid = actual["rid"].as_u64().or_else(|| before["rid"].as_u64()).unwrap();
    let server = actual["server"].as_str().or_else(|| before["server"].as_str()).unwrap();
    crate::login::gateway::Role {
        rid: u32::try_from(rid).unwrap(), server_id: server.into(),
        name: actual["name"].as_str().unwrap_or("Fixture").into(), level: 80,
    }
}

#[tokio::test]
async fn recruit127_actual_pending_blocks_all_real_gate_begin_categories_aliases_and_days() {
    let actual = ActualPending::standalone().await;
    let before = actual.before();
    let timestamp = before["timestamp"].as_i64().unwrap();
    let role = role_from_actual(&before);
    let mut policy = crate::spending::Policy::default();
    policy.day_limit = 10_000_000; policy.reserve = 0;
    for value in policy.categories.values_mut() { *value = 10_000_000; }
    for account in ["recruit71", "reverse127-native-role-alias"] {
        let gate = crate::spending::Gate::new(&actual.fixture.journal(), account, "gjx",
            role.rid, &role.server_id, policy.clone()).unwrap();
        for category in crate::spending::CATEGORIES {
            for time in [timestamp, timestamp + 86_400] {
                let outcome = gate.begin(category, 1, 1_000_000, time, crate::spending::Options::default());
                assert!(matches!(outcome, Err(crate::spending::Error::Pending)), "{account}/{category}/{time}");
                actual.assert_preserved();
            }
        }
    }
}

#[tokio::test]
async fn recruit127_actual_pending_blocks_real_economic_reserve_not_only_admission_scan() {
    let actual = ActualPending::standalone().await;
    let before = actual.before(); let role = role_from_actual(&before);
    let timestamp = before["timestamp"].as_i64().unwrap();
    for account in ["recruit71", "reverse127-native-role-alias"] {
        let identity = crate::spending::identity(account, "gjx", role.rid, &role.server_id).unwrap();
        let journal = Journal::for_role(&actual.fixture.journal(), &identity, role.rid, &role.server_id).unwrap();
        for time in [timestamp, timestamp + 86_400] {
            // This is the existing pure coin-reservation API input shape from
            // economic_spending_path_tests::pending_economic, not a native
            // Actor/settlement/permit constructor.
            let quote = crate::economic::Quote::donation(&role,
                crate::economic::Guild::new(9, &role.server_id).unwrap(), time,
                crate::economic::Revisions::new(&hash(b"reverse127-coin-contract").to_ascii_lowercase(), None, None).unwrap(),
                &json!({"business":{"original":true},"resources":{"coin":20000,"material":3}})).unwrap();
            assert!(matches!(journal.reserve(quote), Err(crate::economic::Error::Pending)));
            actual.assert_preserved();
        }
    }
}

#[tokio::test]
async fn recruit127_actual_pending_is_seen_by_real_first_tower_reserve_with_original_native_target() {
    let _reset=install("tower-buy");
    let harness = NativeTower::new(true).await;
    let original = crate::tower::native::first_buy::TowerFirstBuy::capture(
        Codec::bundled().unwrap(), &harness.session,
        harness.session.observe_tower(&harness.cancel).await.unwrap(), &harness.role,
        harness.scope.clone(), harness.execution.tower_funding("fixture", "gjx", &harness.role).unwrap(),
    ).unwrap();
    original.recheck().unwrap();
    let actual = Arc::new(ActualPending::at_source(harness.source.path()).await);
    attach(actual.clone());
    assert_eq!(harness.journal().check_admission(crate::economic::Domain::TowerDaily),Err(crate::economic::Error::Pending));
    harness.execution.tower_options().unwrap();
    let outcome = harness.journal().reserve_first_tower_buy(original);
    // Tower's retained run admission checks shared pending before its SQL body;
    // the actual writer maps that original admission refusal to Changed.
    assert!(matches!(outcome, Err(crate::economic::Error::Changed | crate::economic::Error::Pending)));
    actual.assert_preserved();
    assert_active_preserved("tower-buy");
    harness.finish_no_wire().await;
}

#[tokio::test]
async fn recruit127_actual_pending_is_seen_by_real_tower_sweep_reserve_with_original_native_target() {
    let _reset=install("tower-sweep");
    let harness = NativeTower::new(false).await;
    let original = crate::tower::native::sweep::TowerSweep::capture(
        Codec::bundled().unwrap(), &harness.session,
        harness.session.observe_tower(&harness.cancel).await.unwrap(), harness.scope.clone(),
        harness.execution.tower_run("fixture", "gjx", &harness.role).unwrap(),
    ).unwrap();
    original.recheck().unwrap();
    let actual = Arc::new(ActualPending::at_source(harness.source.path()).await);
    attach(actual.clone());
    assert_eq!(harness.journal().check_admission(crate::economic::Domain::TowerDaily),Err(crate::economic::Error::Pending));
    harness.execution.tower_options().unwrap();
    let outcome = harness.journal().reserve_tower_sweep(original);
    assert!(matches!(outcome, Err(crate::economic::Error::Changed | crate::economic::Error::Pending)));
    actual.assert_preserved();
    assert_active_preserved("tower-sweep");
    harness.finish_no_wire().await;
}

struct NativeTower {
    source: tempfile::TempDir,
    _destination: tempfile::TempDir,
    execution: ExecutionAdmission,
    session: Session,
    peer: TcpStream,
    actor: tokio::task::JoinHandle<()>,
    scope: RunScope,
    role: crate::login::gateway::Role,
    cancel: CancellationToken,
}

impl NativeTower {
    async fn new(paid: bool) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        fs::write(source.path().join("task_params.json"), serde_json::to_vec(&json!({"tower":{
            "times":3,"max_buy":1,"daily_only":true,"sweep_to":0,"dry_run":false,"mode":"sweep"
        }})).unwrap()).unwrap();
        fs::write(source.path().join("unattended_settings.json"), serde_json::to_vec(&crate::care::defaults()).unwrap()).unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let execution = ExecutionAdmission::load(&store, saved.revision.as_deref(), &destination.path().join("free-rewards-v1.sqlite3")).unwrap();
        let (session, mut actor, mut peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(600);
        // Exact state shape from the existing tower_first_buy_tests::facts
        // and tower_sweep_tests::seed, sent over the actual loopback stream.
        let mut bytes = frame(10301, json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
        bytes.extend(frame(11320,json!({"result":1,"msg":"","max_tower":77,"count":if paid{0}else{2},
            "buy_count":0,"award_list":[{"id":1,"status":0}]})));
        bytes.extend(frame(10400,json!({"quest_list":[{"id":90012,"finish":0,"accept_time":1_793_600_000u32,
            "progress":[{"id":1,"finish":0,"target":0,"target_val":3,"value":if paid{2}else{0},"ext_data":[]}]}]})));
        bytes.extend(frame(20030,json!({"is_in_combat":0})));
        bytes.extend(frame(10302,json!({"lev":80,"coin":50000,"gold":5000,"red_gold":0})));
        bytes.extend(frame(1199,json!({"time":NOW})));
        peer.write_all(&bytes).await.unwrap();
        tokio::time::timeout(PEER_WAIT, actor.stream.readable()).await.unwrap().unwrap();
        actor.drain_scope_input().unwrap();
        let actor = tokio::spawn(actor.run());
        let role = crate::login::gateway::Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
        Self {source,_destination:destination,execution,session,peer,actor,scope,role,cancel:CancellationToken::new()}
    }

    fn journal(&self) -> Journal {
        let identity = crate::spending::identity("fixture","gjx",self.role.rid,&self.role.server_id).unwrap();
        Journal::for_role(&self.source.path().canonicalize().unwrap().join("diamond_spending.sqlite3"),
            &identity,self.role.rid,&self.role.server_id).unwrap()
    }

    async fn finish_no_wire(mut self) {
        self.session.close().await;
        tokio::time::timeout(PEER_WAIT,self.actor).await.unwrap().unwrap();
        let mut bytes=Vec::new();
        tokio::time::timeout(PEER_WAIT,self.peer.read_to_end(&mut bytes)).await.unwrap().unwrap();
        assert!(bytes.is_empty(),"reservation-only original Tower target emitted native wire");
    }
}

#[tokio::test]
async fn recruit127_actual_pending_blocks_real_quickbattle_free_reserve_after_original_selection() {
    let _reset = install("quick-free");
    let _original_directories=crate::transport::quickbattle::tests::reverse127_case(false).await;
    assert_active_preserved("quick-free");
}

#[tokio::test]
async fn recruit127_actual_pending_blocks_real_quickbattle_paid_reserve_after_original_selection() {
    let _reset = install("quick-paid");
    let _original_directories=crate::transport::quickbattle::tests::reverse127_case(true).await;
    assert_active_preserved("quick-paid");
}

#[tokio::test]
async fn recruit127_actual_pending_blocks_real_pass_free_reserve_with_actual_native_target() {
    let _reset = install("pass-free");
    let _original_directories=crate::transport::battlepass_observation::tests::receipts::reverse127_case(false).await;
    assert_active_preserved("pass-free");
}

#[tokio::test]
async fn recruit127_actual_pending_blocks_real_pass_paid_reserve_with_actual_native_target() {
    let _reset = install("pass-paid");
    let _original_directories=crate::transport::battlepass_observation::tests::receipts::reverse127_case(true).await;
    assert_active_preserved("pass-paid");
}
