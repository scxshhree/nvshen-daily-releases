//! Actual native pass pending row in the same original physical journal.
use super::*;
use crate::transport::battlepass_executor::tests::pass_fixture274;

async fn fixture274(rid: u32, now: u32) -> (Fixture, pass_fixture274::Pending274) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    fs::create_dir(&source).unwrap();
    fs::write(
        source.join("task_params.json"),
        serde_json::to_vec(&json!({
            "arena": options235(1),
            "battlepass": pass_fixture274::options274(),
        }))
        .unwrap(),
    )
    .unwrap();
    let mut care = crate::care::defaults();
    care["spending"]["reserve"] = json!(0);
    fs::write(
        source.join("unattended_settings.json"),
        serde_json::to_vec(&care).unwrap(),
    )
    .unwrap();
    fs::write(source.join("unattended.lock"), b"").unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    settings.import_folder(None, &source).unwrap();
    // This row is created by the original pass writer, before arena selection.
    let pending = pass_fixture274::leave_pending274(&settings, root.path(), &source).await;
    let directory = root.path().join("accounts");
    fs::create_dir(&directory).unwrap();
    let accounts = directory.join("accounts.protected");
    let store = AccountStore::new(accounts.clone());
    let mut row = NewAccount::temporary(
        "recruit71".into(),
        "synthetic-password".into(),
        Channel::Gjx,
    );
    row.binding = Some(Binding {
        rid,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
    });
    store.add(None, row).unwrap();
    let snapshot = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        &settings,
        snapshot.revision.as_deref(),
        &root.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let saved = store.snapshot().unwrap();
    let id = saved.accounts[0].id.clone();
    let guard = store
        .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
        .unwrap()
        .guard_for(&id)
        .unwrap()
        .unwrap();
    let (session, mut actor, peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(rid, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(session.scope_nonce())
        .unwrap();
    let role = crate::login::gateway::Role {
        rid,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let authority = Authority::selected_role274(
        &root.path().join("leases"),
        session,
        scope,
        clock,
        Constraints::role_day(),
        execution,
        guard,
        Purpose::Manual,
        role,
    )
    .await;
    (
        Fixture {
            root,
            source,
            accounts,
            settings,
            authority,
            actor: Some(actor),
            peer: Some(peer),
            native_started,
        },
        pending,
    )
}

#[tokio::test]
async fn arena274_actual_native_zero_cost_pass_pending_blocks_same_role_alias_both_days() {
    for now in [NOW, NOW + 86400] {
        let (fixture, original) = fixture274(7, now).await;
        let alias = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
        assert_ne!(original.identity274(), alias);
        assert!(states235(&fixture.journal()).is_empty());
        let mut world = ArenaWorld235::new(1);
        world.now = now;
        let run = run235(fixture, world, ArenaFault235::None).await;
        let report = run.report.unwrap();
        assert_eq!(report.settled, 0);
        assert!(!report.goal_reached);
        assert!(report.stopped.is_some());
        assert!(run.trace.draws.is_empty());
        assert!(!run.trace.commands.contains(&20203));
        assert!(!run.trace.commands.iter().any(|command| [20206, 20207, 20209].contains(command)));
        for command in [20200, 20208, 20201, 20222] {
            assert!(run.trace.commands.contains(&command));
        }
        assert!(states235(&run.source.join("diamond_spending.sqlite3")).is_empty());
        assert_eq!(pass_fixture274::pending274(&run.source), original);
    }
}

#[tokio::test]
async fn arena274_actual_native_pass_pending_different_role_keeps_first_free_match_usable() {
    let (fixture, original) = fixture274(9, NOW).await;
    let mut world = ArenaWorld235::new(1);
    world.rid = 9;
    let run = run235(fixture, world, ArenaFault235::None).await;
    let report = run.report.unwrap();
    assert_eq!(report.settled, 1);
    assert_eq!(report.wins, 1);
    assert!(!report.pending);
    assert_eq!(run.trace.draws.len(), 1);
    assert_eq!(run.trace.draws[0]["is_auto"], 1);
    assert!(!run.trace.commands.iter().any(|command| [20206, 20207, 20209].contains(command)));
    let rows = states235(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(rows.len(), 1);
    let row: Value = serde_json::from_str(&rows[0].1).unwrap();
    assert_eq!(row["state"], "complete");
    assert_eq!(pass_fixture274::pending274(&run.source), original);
}
