//! UNCOMPILED/UNRUN: same real Codec/TCP/Stores/native Actors as parent fixtures.
use super::*;
use crate::batch::caretaking::{StartRequest, StopRequest, Stores};

fn native_stores(sources: &Sources) -> Stores {
    Stores::new(sources.accounts.clone(), sources.settings.clone(), sources.destination.clone()).unwrap()
}
fn expected(controller: &Controller, stores: &Stores) -> StartRequest {
    let view = controller.care_view(stores).unwrap();
    StartRequest { account_revision: view.account_revision, settings_revision: view.settings_revision, runtime_revision: view.runtime_revision }
}

#[tokio::test]
async fn desktop_care_native_explicit_start_one_write_real_receipt_and_original_stop() {
    let sources = Sources::new();
    let before = sources.runtime.snapshot().unwrap();
    sources.runtime.set_enabled(before.revision.as_deref(), false).unwrap();
    let stores = native_stores(&sources); let server = Server::new(false).await;
    let (services, http) = server.services(&sources, 2, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    assert!(controller.care_view(&stores).unwrap().owner.is_none());
    assert!(server.world.writes().is_empty());
    let id = controller.start_care(&stores, expected(&controller, &stores)).unwrap();
    assert!(controller.start_care(&stores, expected(&controller, &stores)).is_err());
    wait_rounds(&controller, 1).await;
    let view = controller.care_view(&stores).unwrap();
    assert_eq!(view.owner.as_ref().unwrap().id, id);
    assert_eq!(view.owner.as_ref().unwrap().completed_rounds, 1);
    assert_eq!(view.roles[0].runtime["maintenance_state"], "done");
    assert_eq!(view.roles[0].runtime["maintenance_evidence"]["assignmentsConfirmed"], 1);
    assert_eq!(server.world.writes().iter().map(|row| row.1).collect::<Vec<_>>(), vec![23802]);
    let receipts = sources.receipts(); assert_eq!(receipts.len(), 1); assert_eq!(receipts[0].0, "confirmed"); assert!(receipts[0].2.is_some());
    tokio::time::timeout(WAIT, controller.stop_care(&stores, StopRequest::Owner { id })).await.unwrap().unwrap();
    let stopped = controller.care_view(&stores).unwrap(); assert!(stopped.owner.is_none()); assert_eq!(stopped.runtime_enabled, Some(false));
    server.wait_closed(2).await;
    let batch = controller.snapshot().await; assert!(!batch.active && !batch.holds_sessions);
    assert!(batch.cleanup_error.is_none() && batch.caretaker_error.is_none());
    assert!(http.iter().all(|transport| transport.completed().0 == 0)); sources.preserved(); drop(controller); server.finish().await;
}

#[tokio::test]
async fn desktop_care_native_unknown_result_is_visible_and_reopen_cannot_replay_it() {
    let sources = Sources::new(); let stores = native_stores(&sources); let server = Server::new(true).await;
    let (services, http) = server.services(&sources, 2, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_care(&stores, expected(&controller, &stores)).unwrap();
    wait_rounds(&controller, 1).await;
    let blocked = controller.care_view(&stores).unwrap(); assert_eq!(blocked.roles[0].runtime["maintenance_state"], "blocked");
    let row = sources.row(); let receipts = sources.receipts(); assert_eq!(receipts.len(), 1); assert_eq!(receipts[0].0, "attempted");
    controller.stop_care(&stores, StopRequest::Owner { id }).await.unwrap(); server.wait_closed(2).await;
    assert!(http.iter().all(|transport| transport.completed().0 == 0)); drop(controller);
    let reopened = native_stores(&sources);
    let (services, restart_http) = server.services(&sources, 1, 2).await;
    let restarted = Controller::caretaker32_connected_fixture(services);
    let read = restarted.care_view(&reopened).unwrap(); assert!(read.owner.is_none()); assert_eq!(read.runtime_enabled, Some(false));
    let next = restarted.start_care(&reopened, expected(&restarted, &reopened)).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let read = restarted.care_view(&reopened).unwrap(); assert_eq!(read.owner.unwrap().completed_rounds, 0);
    assert_eq!(sources.row(), row); assert_eq!(sources.receipts(), receipts); assert_eq!(server.world.writes().len(), 1);
    assert_eq!(restart_http[0].completed().1.len(), 0); assert!(server.world.logs()[2].commands.is_empty());
    restarted.stop_care(&reopened, StopRequest::Owner { id: next }).await.unwrap();
    sources.preserved(); drop(restarted); server.wait_closed(3).await; server.finish().await;
}

#[tokio::test]
async fn desktop_care_native_stop_clock_read_keeps_original_close_without_reservation() {
    let sources = Sources::new(); let stores = native_stores(&sources); let pause = ClockPause::new();
    let server = Server::with_pause(false, Some(pause.clone())).await;
    let (services, http) = server.services(&sources, 1, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_care(&stores, expected(&controller, &stores)).unwrap(); pause.wait().await;
    tokio::time::timeout(WAIT, controller.stop_care(&stores, StopRequest::Owner { id })).await.unwrap().unwrap();
    let view = controller.care_view(&stores).unwrap(); assert!(view.owner.is_none()); assert_eq!(view.runtime_enabled, Some(false)); assert!(view.pending_id.is_none());
    pause.release(); server.wait_closed(1).await;
    assert!(server.world.writes().is_empty());
    assert_eq!(server.world.logs()[0].commands.iter().map(|row| row.0).collect::<Vec<_>>(), vec![1197, 1199]);
    assert!(changes(&sources.events(), "reserve").is_empty()); assert!(!sources.destination.join("free-rewards-v1.sqlite3").exists());
    assert!(http.iter().all(|transport| transport.completed().0 == 0)); sources.preserved(); drop(controller); server.finish().await;
}

#[tokio::test]
async fn desktop_care_native_source_edit_while_clock_waits_refuses_before_business_write() {
    let sources = Sources::new(); let stores = native_stores(&sources); let pause = ClockPause::new();
    let server = Server::with_pause(false, Some(pause.clone())).await;
    let (services, http) = server.services(&sources, 1, 0).await;
    let controller = Controller::caretaker32_connected_fixture(services);
    let id = controller.start_care(&stores, expected(&controller, &stores)).unwrap(); pause.wait().await;
    let edited = b"{\"dispatch\":{\"max_orders\":2}}";
    std::fs::write(sources.source.join("task_params.json"), edited).unwrap(); pause.release();
    tokio::time::timeout(WAIT, async {
        loop { if controller.care_view(&stores).unwrap().owner.unwrap().error.is_some() { break; } tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await.unwrap();
    controller.stop_care(&stores, StopRequest::Owner { id }).await.unwrap(); server.wait_closed(1).await;
    assert!(server.world.writes().is_empty()); assert!(changes(&sources.events(), "reserve").is_empty());
    assert_eq!(std::fs::read(sources.source.join("task_params.json")).unwrap(), edited);
    assert_eq!(std::fs::read(sources.destination.join("accounts.json")).unwrap(), sources.accounts_before);
    assert_eq!(std::fs::read(sources.destination.join("settings.protected")).unwrap(), sources.settings_before);
    assert!(http.iter().all(|transport| transport.completed().0 == 0)); drop(controller); server.finish().await;
}
