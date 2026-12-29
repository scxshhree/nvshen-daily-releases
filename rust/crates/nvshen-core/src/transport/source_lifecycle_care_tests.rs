//! UNCOMPILED/UNRUN additions to original real caretaker TCP fixture.
use super::*;
struct StageReset;
impl Drop for StageReset {fn drop(&mut self){crate::settings::stonedun::source_initialization_stage(None);}}

#[tokio::test]
async fn source_lifecycle_real_caretaker_tick_initializes_only_source_leaf_and_stops_original_owner() {
    let sources=Sources::new();assert!(!sources.source.join("unattended.lock").exists());let settings=sources.settings.snapshot().unwrap();
    let(metadata,pending)=crate::settings::stonedun::source_initialization_paths(&sources.settings,settings.revision.as_deref()).unwrap();
    let server=Server::new(false).await;let(services,http)=server.services(&sources,2,0).await;
    let controller=Controller::caretaker32_connected_fixture(services);let id=controller.start_caretaker(sources.request()).unwrap();
    wait_rounds(&controller,1).await;assert!(metadata.is_file()&&!pending.exists());assert!(sources.source.join("unattended.lock").exists());
    assert_eq!(server.world.writes().iter().map(|row|row.1).collect::<Vec<_>>(),vec![23802]);assert_eq!(sources.row()["maintenance_state"],"done");
    tokio::time::timeout(WAIT,controller.stop_caretaker(&id)).await.unwrap().unwrap();assert!(controller.caretaker_snapshot().is_none());assert!(!sources.runtime.snapshot().unwrap().is_enabled());
    server.wait_closed(2).await;let batch=controller.snapshot().await;assert!(!batch.active&&!batch.holds_sessions);assert!(batch.cleanup_error.is_none()&&batch.caretaker_error.is_none());
    assert!(http.iter().all(|transport|transport.completed().0==0));sources.preserved();drop(controller);server.finish().await;
}

#[tokio::test]
async fn source_lifecycle_caretaker_initialization_failure_retains_marker_without_connect_or_reservation() {
    let _reset=StageReset;
    let sources=Sources::new();let settings=sources.settings.snapshot().unwrap();let(metadata,pending)=crate::settings::stonedun::source_initialization_paths(&sources.settings,settings.revision.as_deref()).unwrap();
    let server=Server::new(false).await;let(services,http)=server.services(&sources,1,0).await;let controller=Controller::caretaker32_connected_fixture(services);
    crate::settings::stonedun::source_initialization_stage(Some(Box::new(|stage|if stage=="after-create"{Err("injected local return failure after real source create".into())}else{Ok(())})));
    let id=controller.start_caretaker(sources.request()).unwrap();
    tokio::time::timeout(WAIT,async {loop{if controller.caretaker_snapshot().unwrap().error.is_some(){break;}tokio::time::sleep(Duration::from_millis(5)).await;}}).await.unwrap();
    crate::settings::stonedun::source_initialization_stage(None);
    assert!(pending.is_file()&&!metadata.exists());assert!(!sources.runtime.snapshot().unwrap().has_pending());assert!(server.world.writes().is_empty());assert!(server.world.logs().iter().all(|row|row.commands.is_empty()));
    tokio::time::timeout(WAIT,controller.stop_caretaker(&id)).await.unwrap().unwrap();assert!(controller.caretaker_snapshot().is_none());assert!(pending.exists());assert!(!sources.runtime.snapshot().unwrap().is_enabled());
    eprintln!("[source-care-diagnostic] HTTP={:?}",http.iter().map(|t|t.completed()).collect::<Vec<_>>());
    assert!(http.iter().all(|transport|transport.completed().0==2&&transport.completed().1.is_empty()));sources.preserved();drop(controller);server.finish().await;
}
