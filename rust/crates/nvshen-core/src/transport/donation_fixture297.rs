//! Original native donation writer with an unresolved, non-diamond action.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(in crate::transport) enum Kind297 { Box, Coin }

pub(in crate::transport) fn options297(kind: Kind297) -> Value {
    match kind {
        Kind297::Box => json!({"do_donate":false,"claim":true}),
        Kind297::Coin => json!({"do_donate":true,"claim":false,"types":[1]}),
    }
}

pub(in crate::transport) async fn leave_pending297(
    settings: &Store,
    destination: &Path,
    source: &Path,
    kind: Kind297,
) -> String {
    let snapshot = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        settings,
        snapshot.revision.as_deref(),
        &destination.join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let selection = execution.select(&["donate".into()]).unwrap();
    let identity = identity();
    let selected_role = selected();
    let held = execution.prepare_economic_for_role(&selection, &identity, &selected_role).unwrap().unwrap();
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let model = Model::new(Scenario::UnknownAck);
    let mut initial = role(model.gid);
    initial.extend(full(model.coin));
    remember(&mut actor, initial);
    let cancel = CancellationToken::new();
    let clock = actor.observe_native_clock(&cancel).await.unwrap();
    let role = selected_role;
    let scope = RunScope::from_native(&session, &role, NOW, &clock).unwrap();
    let actor = tokio::spawn(actor.run());
    let server = tokio::spawn(serve(peer, model, started));
    let summary = Engine::new(
        &session, &role, &scope, &clock, &execution, &selection,
        Some(&held), &identity, &cancel,
    ).unwrap().run().await;
    session.close().await;
    tokio::time::timeout(Duration::from_secs(9), actor).await.unwrap().unwrap();
    let trace = tokio::time::timeout(Duration::from_secs(9), server).await.unwrap().unwrap();
    assert_eq!(summary.kind, Kind::Failed, "{}", summary.detail);
    assert_eq!(summary.done, 0);
    assert_eq!(trace.mutations.len(), 1);
    assert_eq!(trace.mutations[0].0, match kind { Kind297::Box => 13574, Kind297::Coin => 13524 });
    assert!(!trace.commands.iter().any(|(command, _)| [13525,13526].contains(command)));
    drop(held);
    drop(execution);
    let journal = EconomicJournal::for_role(
        &source.join("diamond_spending.sqlite3"), &identity, 7, "ns_300",
    ).unwrap();
    let rows = journal.pending().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "attempted");
    assert!(matches!((&rows[0].action, kind),
        (crate::economic::Action::DonationBox { .. }, Kind297::Box)
        | (crate::economic::Action::DonateCoin { .. }, Kind297::Coin)));
    let db = rusqlite::Connection::open_with_flags(
        source.join("diamond_spending.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).unwrap();
    let entries: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",
        [], |row| row.get(0),
    ).unwrap();
    if entries {
        assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |row|row.get(0)).unwrap(), 0);
    }
    identity
}
