use super::*;

#[tokio::test]
async fn updater_retention_failed_helper_requires_restart_and_fresh_controller_can_recover() {
    let fake = Fake::new();
    let old = Controller::with_driver(fake.clone(), 1).unwrap();
    let stage = staged(&old).await;
    let ticket = old
        .prepare_install(stage.generation, 2, &"a".repeat(64), false)
        .await
        .unwrap();
    old.shutdown().await.unwrap();
    fake.fail_launch.store(1, Ordering::SeqCst);
    assert!(old.launch_install(ticket).is_err());
    let stopped = old.snapshot().unwrap();
    assert_eq!(stopped.phase, Phase::RestartRequired);
    assert!(old.0.state.lock().unwrap().closed);
    assert!(old.check_now().await.is_err());
    assert!(old
        .download(stopped.generation, 2, &"a".repeat(64))
        .await
        .is_err());
    // New-process construction is explicit; the irreversibly closed instance
    // stays closed. Disk ownership rebinding is independently covered by the
    // exited-owner/fresh-process retention test, never by a UI request path.
    fake.fail_launch.store(0, Ordering::SeqCst);
    let fresh = Controller::with_driver(fake.clone(), 1).unwrap();
    let stage = staged(&fresh).await;
    let ticket = fresh
        .prepare_install(stage.generation, 2, &"a".repeat(64), false)
        .await
        .unwrap();
    fresh.shutdown().await.unwrap();
    fresh.launch_install(ticket).unwrap();
    assert_eq!(fresh.snapshot().unwrap().phase, Phase::AwaitingExit);
    assert!(old.check_now().await.is_err());
}
#[tokio::test]
async fn updater_retention_failed_cleanup_reports_restart_without_clearing_closing_or_replaying() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    controller.begin_shutdown().unwrap();
    controller
        .install_failed("foreground/batch cleanup could not finish".into())
        .unwrap();
    assert_eq!(controller.snapshot().unwrap().phase, Phase::RestartRequired);
    assert!(controller.0.state.lock().unwrap().closed);
    assert!(controller.check_now().await.is_err());
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
    assert_eq!(fake.stages.load(Ordering::SeqCst), 0);
}
