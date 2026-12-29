//! No account, socket or cloud fixtures: deterministic pending-open lifecycle contracts.
use super::*;

#[tokio::test]
async fn controller_pending_open_is_invalidated_by_owner_close() {
    let controller = Controller::default();
    let pending = controller.reserve_open("main").await.unwrap();
    assert!(controller.reservation_current(&pending));
    controller.close_owner("main").await;
    assert!(!controller.reservation_current(&pending));
    let next = controller.reserve_open("main").await.unwrap();
    assert!(controller.reservation_current(&next));
    assert!(!controller.reservation_current(&pending));
}

#[tokio::test]
async fn controller_older_open_cannot_replace_newer_owner_reservation() {
    let controller = Controller::default();
    let first = controller.reserve_open("main").await.unwrap();
    let independent = controller.reserve_open("second-webview").await.unwrap();
    let second = controller.reserve_open("main").await.unwrap();
    assert!(!controller.reservation_current(&first));
    assert!(controller.reservation_current(&second));
    assert!(controller.reservation_current(&independent));
    controller.close_owner("main").await;
    assert!(!controller.reservation_current(&second));
    assert!(controller.reservation_current(&independent));
}

#[tokio::test]
async fn controller_shutdown_revokes_pending_opens_and_refuses_new_handles() {
    let controller = Controller::default();
    let pending = controller.reserve_open("main").await.unwrap();
    controller.begin_shutdown();
    assert!(!controller.reservation_current(&pending));
    assert!(controller.reserve_open("main").await.is_err());
    controller.shutdown().await;
    assert!(controller.reserve_open("second-webview").await.is_err());
    assert!(controller
        .entry("main", &uuid::Uuid::new_v4().to_string())
        .await
        .is_err());
}
