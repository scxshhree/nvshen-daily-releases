//! Original queued selected-equipment writer retaining its actual10301 frame.
use super::*;
use std::path::Path;

pub(in crate::transport) async fn leave_pending297(
    settings: &Store,
    destination: &Path,
    source: &Path,
    reserved: bool,
) -> String {
    let snapshot = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        settings, snapshot.revision.as_deref(), &destination.join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let selection = execution.select(&["equipmake".into()]).unwrap();
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(actor.session_nonce).unwrap();
    let admission = execution.server_selected_equipment_daily(
        &selection, &session, &role(), &scope, &clock,
    ).unwrap().acquire_write("fixture", "gjx").unwrap();
    let identity = admission.identity().unwrap().to_owned();
    let cancel = CancellationToken::new();
    let cancellation = cancel.clone();
    let journal = admission.journal().unwrap().clone();
    let point = if reserved {
        crate::economic::equipment_daily_selected::testing::Point::Reserved
    } else {
        crate::economic::equipment_daily_selected::testing::Point::Attempted
    };
    let hook = crate::economic::equipment_daily_selected::testing::install(
        &journal, point, move || cancellation.cancel(),
    );
    let control = Control {
        cancel: cancel.clone(), stop: session.stop.clone(), store: settings.clone(),
        revision: snapshot.revision, source: source.join("task_params.json"),
    };
    let actor = tokio::spawn(actor.run());
    let peer = tokio::spawn(serve_with_origin(peer, Spec::default(), control, started));
    let result = session.run_selected_equipment_daily(admission.clone(), &cancel).await;
    assert!(result.is_err(), "{point:?}");
    session.close().await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let trace = tokio::time::timeout(WAIT, peer).await.unwrap().unwrap();
    assert!(trace.clean_end);
    assert!(trace.errors.is_empty(), "{:?}", trace.errors);
    assert!(trace.requests.iter().any(|(command, _)| *command == 11079));
    assert!(!trace.requests.iter().any(|(command, _)| *command == 11080));
    drop(hook);
    drop(admission);
    drop(execution);
    assert_eq!(journal.check_selected_equipment_admission(), Err(crate::economic::Error::Pending));
    let db = rusqlite::Connection::open_with_flags(
        source.join("diamond_spending.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).unwrap();
    let (raw, state): (String,String) = db.query_row(
        "SELECT quote_json,state FROM equipment_daily_selected_v1", [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    let quote: crate::equipment_daily_selected::StoredQuote = serde_json::from_str(&raw).unwrap();
    quote.validate(&Codec::bundled().unwrap()).unwrap();
    assert_eq!(quote.role_frame.command, 10301);
    assert_eq!(quote.role.rid, 7);
    assert_eq!(quote.role.server_id, "ns_300");
    assert_eq!(state, if reserved { "reserved" } else { "attempted" });
    let entries: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",
        [], |row| row.get(0),
    ).unwrap();
    if entries {
        assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |row|row.get(0)).unwrap(), 0);
    }
    identity
}
