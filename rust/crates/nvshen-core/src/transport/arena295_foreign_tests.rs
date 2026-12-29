//! Real original native writers leave unresolved rows before fresh arena selection.
use super::*;

#[derive(Clone, Copy, Debug)]
enum ForeignKind295 {
    QuickFree,
    TowerFree,
    TowerPaid,
}

type Snapshot295 = Vec<(String, Vec<Vec<rusqlite::types::Value>>)>;

fn snapshot295(path: &Path) -> Snapshot295 {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    [
        "quickbattle_actions", "tower_sweeps", "tower_first_buys",
        "tower_funding_links", "entries", "economic_actions",
    ]
    .into_iter()
    .map(|table| {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [table], |row| row.get(0),
        ).unwrap();
        let rows = if exists {
            let mut statement = db.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).unwrap();
            let columns = statement.column_count();
            let rows = statement.query_map([], |row| {
                (0..columns).map(|column| row.get(column)).collect::<rusqlite::Result<Vec<_>>>()
            }).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            rows
        } else {
            Vec::new()
        };
        (table.into(), rows)
    })
    .collect()
}

async fn pending295(kind: ForeignKind295) -> (tempfile::TempDir, tempfile::TempDir) {
    let options = options235(1);
    match kind {
        ForeignKind295::QuickFree =>
            crate::transport::quickbattle::tests::arena_pending295(options).await,
        ForeignKind295::TowerFree =>
            crate::transport::tower_sweep_tests::Harness::arena_pending295(options).await,
        ForeignKind295::TowerPaid =>
            crate::transport::tower_first_buy_tests::Harness::arena_pending295(options).await,
    }
}

async fn fixture295(
    root: tempfile::TempDir, source: PathBuf, rid: u32, now: u32,
) -> Fixture {
    let settings = Store::new(root.path().join("settings.protected"));
    let directory = root.path().join("accounts");
    fs::create_dir(&directory).unwrap();
    let accounts = directory.join("accounts.protected");
    let store = AccountStore::new(accounts.clone());
    let mut row = NewAccount::temporary(
        "recruit71".into(), "synthetic-password".into(), Channel::Gjx,
    );
    row.binding = Some(Binding {
        rid, server_id: "ns_300".into(), name: "Fixture".into(),
    });
    store.add(None, row).unwrap();
    let snapshot = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        &settings, snapshot.revision.as_deref(),
        &root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let saved = store.snapshot().unwrap();
    let id = saved.accounts[0].id.clone();
    let guard = store.select_batch(
        saved.revision.as_deref(), std::slice::from_ref(&id),
    ).unwrap().guard_for(&id).unwrap().unwrap();
    let (session, mut actor, peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(rid, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap()
        .observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role {
        rid, server_id: "ns_300".into(), name: "Fixture".into(), level: 80,
    };
    let authority = Authority::selected_role274(
        &root.path().join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Manual, role,
    ).await;
    Fixture {
        root, source, accounts, settings, authority,
        actor: Some(actor), peer: Some(peer), native_started,
    }
}

fn old_identity295() -> String {
    crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
}

async fn same_role295(kind: ForeignKind295) {
    for now in [NOW, NOW + 86400] {
        let (source_owner, root) = pending295(kind).await;
        let source = source_owner.path().to_path_buf();
        let path = source.join("diamond_spending.sqlite3");
        let original = snapshot295(&path);
        let alias = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
        assert_ne!(
            old_identity295(),
            alias,
        );
        let old_api = crate::economic::Journal::new(&path, &alias).unwrap();
        match kind {
            ForeignKind295::QuickFree => assert!(!old_api.quickbattle_pending().unwrap()),
            ForeignKind295::TowerFree | ForeignKind295::TowerPaid =>
                assert!(old_api.check_tower_owner(None).is_ok()),
        }
        drop(old_api);
        let fixture = fixture295(root, source, 7, now).await;
        assert!(states235(&path).is_empty());
        let mut world = ArenaWorld235::new(1);
        world.now = now;
        let run = run235(fixture, world, ArenaFault235::None).await;
        let report = run.report.unwrap();
        assert_eq!(report.settled, 0, "{kind:?}");
        assert!(!report.goal_reached, "{kind:?}");
        assert!(report.stopped.is_some(), "{kind:?}");
        assert!(run.trace.draws.is_empty(), "{kind:?}");
        assert!(!run.trace.commands.contains(&20203), "{kind:?}");
        assert!(!run.trace.commands.iter()
            .any(|command| [20206, 20207, 20209].contains(command)));
        for command in [20200, 20208, 20201, 20222] {
            assert!(run.trace.commands.contains(&command), "{kind:?} {command}");
        }
        assert!(states235(&path).is_empty(), "{kind:?}");
        assert_eq!(snapshot295(&path), original, "{kind:?}");
        drop(source_owner);
    }
}

async fn different_role295(kind: ForeignKind295) {
    let (source_owner, root) = pending295(kind).await;
    let source = source_owner.path().to_path_buf();
    let path = source.join("diamond_spending.sqlite3");
    let original = snapshot295(&path);
    let fixture = fixture295(root, source, 9, NOW).await;
    let mut world = ArenaWorld235::new(1);
    world.rid = 9;
    let run = run235(fixture, world, ArenaFault235::None).await;
    let report = run.report.unwrap();
    assert_eq!(report.settled, 1, "{kind:?}");
    assert_eq!(report.wins, 1, "{kind:?}");
    assert!(!report.pending, "{kind:?}");
    assert_eq!(run.trace.draws.len(), 1, "{kind:?}");
    assert_eq!(run.trace.draws[0]["is_auto"], 1);
    assert!(!run.trace.commands.iter()
        .any(|command| [20206, 20207, 20209].contains(command)));
    let rows = states235(&path);
    assert_eq!(rows.len(), 1, "{kind:?}");
    let row: Value = serde_json::from_str(&rows[0].1).unwrap();
    assert_eq!(row["state"], "complete");
    assert_eq!(snapshot295(&path), original, "{kind:?}");
    drop(source_owner);
}

#[tokio::test]
async fn arena295_actual_native_free_quickbattle_pending_blocks_same_role_alias_both_days() {
    same_role295(ForeignKind295::QuickFree).await;
}

#[tokio::test]
async fn arena295_actual_native_free_tower_pending_blocks_same_role_alias_both_days() {
    same_role295(ForeignKind295::TowerFree).await;
}

#[tokio::test]
async fn arena295_actual_native_paid_tower_pending_blocks_same_role_alias_both_days() {
    same_role295(ForeignKind295::TowerPaid).await;
}

#[tokio::test]
async fn arena295_actual_native_free_quickbattle_pending_other_role_keeps_free_match_usable() {
    different_role295(ForeignKind295::QuickFree).await;
}

#[tokio::test]
async fn arena295_actual_native_free_tower_pending_other_role_keeps_free_match_usable() {
    different_role295(ForeignKind295::TowerFree).await;
}

#[tokio::test]
async fn arena295_actual_native_paid_tower_pending_other_role_keeps_free_match_usable() {
    different_role295(ForeignKind295::TowerPaid).await;
}

fn coerce_role300(path: &Path, kind: ForeignKind295, field: &str) {
    let db = Connection::open(path).unwrap();
    let (table, column) = match kind {
        ForeignKind295::QuickFree => ("quickbattle_actions", "target_json"),
        ForeignKind295::TowerFree => ("tower_sweeps", "quote_json"),
        ForeignKind295::TowerPaid => ("tower_first_buys", "quote_json"),
    };
    let raw: String = db.query_row(
        &format!("SELECT {column} FROM {table}"), [], |row| row.get(0),
    ).unwrap();
    let mut value: Value = serde_json::from_str(&raw).unwrap();
    match field {
        "rid" => value["rid"] = json!(9),
        "server" => value["server"] = json!("ns_301"),
        "wire" => {
            value["rid"] = json!(9);
            value["before"]["scope"]["rid"] = json!(9);
        }
        _ => panic!("unknown role field"),
    }
    // Re-serialize the original type so canonical decoding still succeeds.
    let changed = match kind {
        ForeignKind295::QuickFree => {
            let target: crate::quickbattle::StoredTarget = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(target.validate().is_ok(), field == "wire");
            serde_json::to_string(&target).unwrap()
        }
        ForeignKind295::TowerFree => {
            let quote: crate::tower::native::sweep::StoredSweep = serde_json::from_value(value.clone()).unwrap();
            assert!(quote.validate().is_err());
            serde_json::to_string(&quote).unwrap()
        }
        ForeignKind295::TowerPaid => {
            let quote: crate::tower::native::first_buy::StoredBuy = serde_json::from_value(value.clone()).unwrap();
            assert!(quote.validate().is_err());
            serde_json::to_string(&quote).unwrap()
        }
    };
    assert_eq!(serde_json::from_str::<Value>(&changed).unwrap(), value);
    assert_eq!(db.execute(
        &format!("UPDATE {table} SET {column}=? WHERE {column}=?"),
        rusqlite::params![changed, raw],
    ).unwrap(), 1);
}

async fn malformed_role300(kind: ForeignKind295) {
    for field in ["rid", "server", "wire"] {
        if field == "wire" && !matches!(kind, ForeignKind295::QuickFree) {
            continue;
        }
        for now in [NOW, NOW + 86400] {
            let (source_owner, root) = pending295(kind).await;
            let source = source_owner.path().to_path_buf();
            let path = source.join("diamond_spending.sqlite3");
            coerce_role300(&path, kind, field);
            let original = snapshot295(&path);
            let old_api = crate::economic::Journal::new(&path, &old_identity295()).unwrap();
            match kind {
                ForeignKind295::QuickFree => assert_eq!(
                    old_api.quickbattle_pending(),
                    Err(if field == "wire" {
                        crate::economic::Error::Proof
                    } else {
                        crate::economic::Error::Storage
                    }),
                ),
                ForeignKind295::TowerFree | ForeignKind295::TowerPaid => assert_eq!(
                    old_api.check_tower_owner(None), Err(crate::economic::Error::Storage),
                ),
            }
            drop(old_api);
            let fixture = fixture295(root, source, 7, now).await;
            let mut world = ArenaWorld235::new(1);
            world.now = now;
            let run = run235(fixture, world, ArenaFault235::None).await;
            let report = run.report.unwrap();
            assert_eq!(report.settled, 0, "{kind:?} {field}");
            assert!(!report.goal_reached, "{kind:?} {field}");
            assert!(report.stopped.is_some(), "{kind:?} {field}");
            assert!(run.trace.draws.is_empty(), "{kind:?} {field}");
            assert!(!run.trace.commands.contains(&20203), "{kind:?} {field}");
            assert!(!run.trace.commands.iter()
                .any(|command| [20206, 20207, 20209].contains(command)));
            assert!(states235(&path).is_empty(), "{kind:?} {field}");
            assert_eq!(snapshot295(&path), original, "{kind:?} {field}");
            drop(source_owner);
        }
    }
}

#[tokio::test]
async fn arena300_native_quick_pending_coerced_role_cannot_bypass_original_proof_both_days() {
    malformed_role300(ForeignKind295::QuickFree).await;
}

async fn malformed_identity309(kind: ForeignKind295) {
    for now in [NOW, NOW + 86400] {
        let (source_owner, root) = pending295(kind).await;
        let source = source_owner.path().to_path_buf();
        let path = source.join("diamond_spending.sqlite3");
        let invalid = "not-a-valid-spending-identity";
        {
            let mut db = Connection::open(&path).unwrap();
            let transaction = db.transaction().unwrap();
            let tables: &[&str] = match kind {
                ForeignKind295::TowerFree => &["tower_sweeps"],
                ForeignKind295::TowerPaid => &["tower_first_buys", "tower_funding_links", "entries"],
                ForeignKind295::QuickFree => panic!("tower-only identity envelope"),
            };
            for table in tables {
                assert_eq!(transaction.execute(
                    &format!("UPDATE {table} SET identity=?"), [invalid],
                ).unwrap(), 1);
            }
            transaction.commit().unwrap();
        }
        assert!(matches!(crate::economic::Journal::new(&path, invalid),
                         Err(crate::economic::Error::Invalid)));
        let original = snapshot295(&path);
        let fixture = fixture295(root, source, 9, now).await;
        let mut world = ArenaWorld235::new(1);
        world.rid = 9;
        world.now = now;
        let run = run235(fixture, world, ArenaFault235::None).await;
        let report = run.report.unwrap();
        assert_eq!(report.settled, 0, "{kind:?} malformed identity");
        assert!(!report.goal_reached, "{kind:?} malformed identity");
        assert!(report.stopped.is_some(), "{kind:?} malformed identity");
        assert!(run.trace.draws.is_empty(), "{kind:?} malformed identity");
        assert!(!run.trace.commands.contains(&20203));
        assert!(!run.trace.commands.iter().any(|command| [20206, 20207, 20209].contains(command)));
        assert!(states235(&path).is_empty());
        assert_eq!(snapshot295(&path), original, "{kind:?} malformed identity");
        drop(source_owner);
    }
}

#[tokio::test]
async fn arena300_native_free_tower_pending_coerced_role_cannot_bypass_original_proof_both_days() {
    malformed_role300(ForeignKind295::TowerFree).await;
    malformed_identity309(ForeignKind295::TowerFree).await;
}

#[tokio::test]
async fn arena300_native_paid_tower_pending_coerced_role_cannot_bypass_original_proof_both_days() {
    malformed_role300(ForeignKind295::TowerPaid).await;
    malformed_identity309(ForeignKind295::TowerPaid).await;
}
