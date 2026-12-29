//! Cross-alias fences start from the actual original queued native writers.
use super::*;
use crate::transport::{
    donation_engine_tests::donation_fixture297::{self, Kind297},
    equipment_daily_selected::tests::equipment_fixture297,
};

#[derive(Clone, Copy, Debug)]
enum Foreign297 { Box, Coin, Equipment(bool) }

#[derive(Debug, PartialEq)]
struct Snapshot297 {
    names: Vec<String>,
    rows: Vec<Vec<rusqlite::types::Value>>,
}
fn snapshot297(source: &Path, kind: Foreign297) -> Snapshot297 {
    let db = Connection::open_with_flags(
        source.join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).unwrap();
    let sql = match kind {
        Foreign297::Box | Foreign297::Coin => "SELECT * FROM economic_actions ORDER BY rowid",
        Foreign297::Equipment(_) => "SELECT * FROM equipment_daily_selected_v1 ORDER BY rowid",
    };
    let mut statement = db.prepare(sql).unwrap();
    let names = statement.column_names().into_iter().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(names.len(), match kind { Foreign297::Box | Foreign297::Coin => 18, _ => 13 });
    let count = names.len();
    let rows = statement.query_map([], |row| {
        (0..count).map(|column| row.get(column)).collect::<rusqlite::Result<Vec<_>>>()
    }).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(rows.len(), 1);
    Snapshot297 { names, rows }
}

async fn fixture297(
    kind: Foreign297, rid: u32, server: &str, now: u32,
) -> (Fixture, String, Snapshot297) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    fs::create_dir(&source).unwrap();
    let mut params = json!({"arena":options235(1)});
    match kind {
        Foreign297::Box => params["donate"] = donation_fixture297::options297(Kind297::Box),
        Foreign297::Coin => params["donate"] = donation_fixture297::options297(Kind297::Coin),
        Foreign297::Equipment(_) => params["equipmake"] = json!({"dry_run":false}),
    }
    fs::write(source.join("task_params.json"), serde_json::to_vec(&params).unwrap()).unwrap();
    let mut care = crate::care::defaults();
    care["spending"]["reserve"] = json!(0);
    fs::write(source.join("unattended_settings.json"), serde_json::to_vec(&care).unwrap()).unwrap();
    fs::write(source.join("unattended.lock"), b"").unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    settings.import_folder(None, &source).unwrap();
    let original = match kind {
        Foreign297::Box => donation_fixture297::leave_pending297(&settings, root.path(), &source, Kind297::Box).await,
        Foreign297::Coin => donation_fixture297::leave_pending297(&settings, root.path(), &source, Kind297::Coin).await,
        Foreign297::Equipment(reserved) => equipment_fixture297::leave_pending297(&settings, root.path(), &source, reserved).await,
    };
    let before = snapshot297(&source, kind);
    let directory = root.path().join("accounts");
    fs::create_dir(&directory).unwrap();
    let accounts = directory.join("accounts.protected");
    let store = AccountStore::new(accounts.clone());
    let mut row = NewAccount::temporary("recruit71".into(), "synthetic-password".into(), Channel::Gjx);
    row.binding = Some(Binding { rid, server_id:server.into(), name:"Fixture".into() });
    store.add(None, row).unwrap();
    let saved = store.snapshot().unwrap();
    let id = saved.accounts[0].id.clone();
    let guard = store.select_batch(saved.revision.as_deref(), std::slice::from_ref(&id)).unwrap()
        .guard_for(&id).unwrap().unwrap();
    let snapshot = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        &settings, snapshot.revision.as_deref(), &root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let (session, mut actor, peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor_role297(rid, server, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role {rid, server_id:server.into(), name:"Fixture".into(), level:80};
    let authority = Authority::selected_role274(
        &root.path().join("leases"), session, scope, clock, Constraints::role_day(),
        execution, guard, Purpose::Manual, role,
    ).await;
    (Fixture { root, source, accounts, settings, authority, actor:Some(actor), peer:Some(peer), native_started }, original, before)
}

async fn blocked297(kind: Foreign297) {
    for now in [NOW, NOW + 86400] {
        let (fixture, original, before) = fixture297(kind, 7, "ns_300", now).await;
        let alias = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
        assert_ne!(original, alias);
        let original_api = crate::economic::Journal::for_role(&fixture.journal(), &alias, 7, "ns_300").unwrap();
        assert!(original_api.pending().unwrap().is_empty());
        let equipment_admission = match kind {
            Foreign297::Equipment(_) => Err(crate::economic::Error::Pending),
            Foreign297::Box | Foreign297::Coin => Ok(()),
        };
        assert_eq!(original_api.check_selected_equipment_legacy_admission(), equipment_admission);
        assert!(states235(&fixture.journal()).is_empty());
        let mut world = ArenaWorld235::new(1);
        world.now = now;
        let run = run235(fixture, world, ArenaFault235::None).await;
        let report = run.report.unwrap();
        assert_eq!(report.settled, 0, "{kind:?}");
        assert!(!report.goal_reached);
        assert!(report.stopped.is_some());
        assert!(run.trace.draws.is_empty());
        assert!(!run.trace.commands.contains(&20203));
        assert!(!run.trace.commands.iter().any(|command| [20206,20207,20209].contains(command)));
        assert!(states235(&run.source.join("diamond_spending.sqlite3")).is_empty());
        assert_eq!(snapshot297(&run.source, kind), before);
    }
}

async fn unrelated297(kind: Foreign297) {
    for (rid, server) in [(9, "ns_300"), (7, "ns_302")] {
        let (fixture, original, before) = fixture297(kind, rid, server, NOW).await;
        assert_ne!(original, crate::spending::identity("recruit71", "gjx", rid, server).unwrap());
        let mut world = ArenaWorld235::new(1);
        world.rid = rid;
        world.server = server.into();
        let run = run235(fixture, world, ArenaFault235::None).await;
        let report = run.report.unwrap();
        assert_eq!(report.settled, 1, "{kind:?} {rid}/{server}");
        assert_eq!(report.wins, 1);
        assert!(!report.pending);
        assert_eq!(run.trace.draws.len(), 1);
        assert_eq!(run.trace.draws[0]["is_auto"], 1);
        assert!(!run.trace.commands.iter().any(|command| [20206,20207,20209].contains(command)));
        let rows = states235(&run.source.join("diamond_spending.sqlite3"));
        assert_eq!(rows.len(), 1);
        let record: Value = serde_json::from_str(&rows[0].1).unwrap();
        assert_eq!(record["state"], "complete");
        assert_eq!(snapshot297(&run.source, kind), before);
    }
}

#[tokio::test]
async fn arena297_actual_native_box_pending_blocks_same_role_alias_both_days() {
    blocked297(Foreign297::Box).await;
}
#[tokio::test]
async fn arena297_actual_native_coin_pending_blocks_same_role_alias_both_days() {
    blocked297(Foreign297::Coin).await;
}
#[tokio::test]
async fn arena297_actual_native_selected_pending_blocks_same_role_alias_both_days() {
    for reserved in [true, false] { blocked297(Foreign297::Equipment(reserved)).await; }
}
#[tokio::test]
async fn arena297_actual_native_box_unrelated_rid_and_server_keep_free_arena_usable() {
    unrelated297(Foreign297::Box).await;
}
#[tokio::test]
async fn arena297_actual_native_coin_unrelated_rid_and_server_keep_free_arena_usable() {
    unrelated297(Foreign297::Coin).await;
}
#[tokio::test]
async fn arena297_actual_native_selected_unrelated_rid_and_server_keep_free_arena_usable() {
    for reserved in [true, false] { unrelated297(Foreign297::Equipment(reserved)).await; }
}

#[tokio::test]
async fn arena297_actual_original_malformed_history_is_not_hidden_by_role_selection() {
    for kind in [Foreign297::Box, Foreign297::Coin, Foreign297::Equipment(true)] {
        let (fixture, _, _) = fixture297(kind, 9, "ns_300", NOW).await;
        let db = Connection::open(fixture.journal()).unwrap();
        let sql = match kind {
            Foreign297::Box | Foreign297::Coin => "UPDATE economic_actions SET resolution_json='[{}]'",
            Foreign297::Equipment(_) => "UPDATE equipment_daily_selected_v1 SET unknown_json='[{}]'",
        };
        assert_eq!(db.execute(sql, []).unwrap(), 1);
        drop(db);
        let before = snapshot297(&fixture.source, kind);
        let mut world = ArenaWorld235::new(1);
        world.rid = 9;
        let run = run235(fixture, world, ArenaFault235::None).await;
        let report = run.report.unwrap();
        assert_eq!(report.settled, 0);
        assert!(report.stopped.is_some());
        assert!(run.trace.draws.is_empty());
        assert!(!run.trace.commands.contains(&20203));
        assert!(states235(&run.source.join("diamond_spending.sqlite3")).is_empty());
        assert_eq!(snapshot297(&run.source, kind), before);
    }
}
