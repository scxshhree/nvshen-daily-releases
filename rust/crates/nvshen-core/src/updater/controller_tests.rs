use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

fn update(sequence: u64) -> VerifiedUpdate {
    update_with_minimum(sequence, 1)
}
fn update_with_minimum(sequence: u64, minimum: u64) -> VerifiedUpdate {
    let key = SigningKey::from_bytes(&[27; 32]);
    fn sign(value: &mut Value, key: &SigningKey) {
        value["signature"] = json!(STANDARD.encode(
            key.sign(&crate::policy::version::canonical(value).unwrap())
                .to_bytes()
        ));
    }
    let mut release = json!({"schema":1,"product":"nvshen-daily","version":"0.3.0","build":"controller-fixture","sequence":sequence,"size":100,
        "sha256":"a".repeat(64),"url":"https://github.com/scxshhree/nvshen-daily-releases/releases/download/fixture/app.exe","notes":"","published_at":1,"signature":""});
    sign(&mut release, &key);
    let mut policy = json!({"schema":1,"product":"nvshen-daily","revision":10,"minimum_sequence":minimum,"allow_rollback":false,"release":release,"signature":""});
    sign(&mut policy, &key);
    let mut artifact = json!({"schema":1,"product":"nvshen-daily","runtime":"tauri-2","platform":"windows","architecture":"x86_64","sequence":sequence,"release_sha256":"a".repeat(64),"signature":""});
    sign(&mut artifact, &key);
    VerifiedUpdate::fixture_parse(
        &serde_json::to_vec(&policy).unwrap(),
        &serde_json::to_vec(&artifact).unwrap(),
        1,
        Architecture::X86_64,
        &key.verifying_key(),
    )
    .unwrap()
}
struct Fake {
    checks: Arc<AtomicUsize>,
    stages: Arc<AtomicUsize>,
    launches: AtomicUsize,
    fail_launch:AtomicUsize,
    check_gate: Arc<tokio::sync::Semaphore>,
    stage_gate: Arc<tokio::sync::Semaphore>,
    sequence: AtomicUsize,
    minimum: AtomicUsize,
    fail_check: AtomicUsize,
    progress: Arc<Mutex<Option<Progress>>>,
}
impl Fake {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            checks: Arc::new(AtomicUsize::new(0)),
            stages: Arc::new(AtomicUsize::new(0)),
            launches: AtomicUsize::new(0),
            fail_launch:AtomicUsize::new(0),
            check_gate: Arc::new(tokio::sync::Semaphore::new(100)),
            stage_gate: Arc::new(tokio::sync::Semaphore::new(100)),
            sequence: AtomicUsize::new(2),
            minimum: AtomicUsize::new(1),
            fail_check: AtomicUsize::new(0),
            progress: Arc::new(Mutex::new(None)),
        })
    }
}
impl Driver for Fake {
    fn check(&self, cancel: CancellationToken) -> UpdateFuture<Option<VerifiedUpdate>> {
        let checks = self.checks.clone();
        let gate = self.check_gate.clone();
        let sequence = self.sequence.load(Ordering::SeqCst) as u64;
        let minimum = self.minimum.load(Ordering::SeqCst) as u64;
        let fail = self.fail_check.load(Ordering::SeqCst) > 0;
        Box::pin(async move {
            checks.fetch_add(1, Ordering::SeqCst);
            tokio::select! {_=cancel.cancelled()=>Err("cancelled".into()),permit=gate.acquire()=>{permit.map_err(|e|e.to_string())?.forget();if fail{Err("tauri-artifact.json not published".into())}else{Ok(if sequence==1{None}else{Some(update_with_minimum(sequence, minimum))})}}}
        })
    }
    fn stage(
        &self,
        update: VerifiedUpdate,
        cancel: CancellationToken,
        progress: Progress,
    ) -> UpdateFuture<StagedUpdate> {
        let stages = self.stages.clone();
        let gate = self.stage_gate.clone();
        let callback = self.progress.clone();
        Box::pin(async move {
            stages.fetch_add(1, Ordering::SeqCst);
            *callback.lock().unwrap() = Some(progress.clone());
            progress(25, 100);
            tokio::select! {_=cancel.cancelled()=>Err("cancelled".into()),permit=gate.acquire()=>{permit.map_err(|e|e.to_string())?.forget();progress(100,100);Ok(StagedUpdate{request:PathBuf::from("fixture/request.json"),sequence:update.manifest().sequence,sha256:update.manifest().sha256.clone()})}}
        })
    }
    fn launch(&self, _staged: &StagedUpdate, _restart: bool) -> Result<PathBuf> {
        self.launches.fetch_add(1, Ordering::SeqCst);
        if self.fail_launch.load(Ordering::SeqCst)>0{return Err("fixture helper failed before ready".into());}
        Ok(PathBuf::from("fixture/ready.json"))
    }
}
async fn started(count: &AtomicUsize) {
    for _ in 0..1000 {
        if count.load(Ordering::SeqCst) > 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("fake did not start");
}
async fn staged(controller: &Controller) -> Snapshot {
    let snapshot = controller.check_now().await.unwrap();
    controller
        .download(snapshot.generation, 2, &"a".repeat(64))
        .await
        .unwrap()
}

#[tokio::test]
async fn updater_controller_background_download_uses_verified_requirement_or_saved_opt_in() {
    for (minimum, enabled, expected) in [(1, false, 0), (1, true, 1), (2, false, 1)] {
        let fake = Fake::new();
        fake.minimum.store(minimum, Ordering::SeqCst);
        let controller = Controller::with_driver(fake.clone(), 1).unwrap();
        let checked = controller.check_now().await.unwrap();
        assert_eq!(checked.release.as_ref().unwrap().required, minimum == 2);
        controller.stage_periodic_release(checked, enabled).await.unwrap();
        assert_eq!(fake.stages.load(Ordering::SeqCst), expected);
        let current = controller.check_now().await.unwrap();
        controller.stage_periodic_release(current, enabled).await.unwrap();
        assert_eq!(fake.stages.load(Ordering::SeqCst), expected);
        assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn updater_controller_background_download_cannot_reuse_stale_check() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let stale = controller.check_now().await.unwrap();
    fake.sequence.store(3, Ordering::SeqCst);
    controller.check_now().await.unwrap();
    assert!(controller.stage_periodic_release(stale, true).await.is_err());
    assert_eq!(controller.snapshot().unwrap().release.unwrap().sequence, 3);
    assert_eq!(fake.stages.load(Ordering::SeqCst), 0);
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn updater_controller_missing_extra_document_is_local_error_and_has_no_game_or_download_effect(
) {
    let fake = Fake::new();
    fake.fail_check.store(1, Ordering::SeqCst);
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let snapshot = controller.check_now().await.unwrap();
    assert_eq!(snapshot.phase, Phase::Error);
    assert_eq!(
        snapshot.error.as_deref(),
        Some("tauri-artifact.json not published")
    );
    assert_eq!(fake.stages.load(Ordering::SeqCst), 0);
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn updater_controller_verified_current_release_is_not_a_download_or_error() {
    let fake = Fake::new();
    fake.sequence.store(1, Ordering::SeqCst);
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let snapshot = controller.check_now().await.unwrap();
    assert_eq!(snapshot.phase, Phase::Current);
    assert!(snapshot.error.is_none());
    assert!(controller
        .download(snapshot.generation, 1, &"a".repeat(64))
        .await
        .is_err());
    assert_eq!(fake.stages.load(Ordering::SeqCst), 0);
}
#[test]
fn updater_controller_signed_equal_release_is_current_only_after_all_signatures_and_architecture() {
    let update = update(2);
    let key = SigningKey::from_bytes(&[27; 32]);
    let policy = serde_json::to_vec(&update.policy).unwrap();
    let artifact = serde_json::to_vec(&update.artifact).unwrap();
    assert!(VerifiedUpdate::fixture_for_check(
        &policy,
        &artifact,
        2,
        Architecture::X86_64,
        &key.verifying_key()
    )
    .unwrap()
    .is_none());
    assert!(VerifiedUpdate::fixture_parse(
        &policy,
        &artifact,
        2,
        Architecture::X86_64,
        &key.verifying_key()
    )
    .is_err());
    let mut tampered: Value = serde_json::from_slice(&artifact).unwrap();
    tampered["runtime"] = json!("python");
    assert!(VerifiedUpdate::fixture_for_check(
        &policy,
        &serde_json::to_vec(&tampered).unwrap(),
        2,
        Architecture::X86_64,
        &key.verifying_key()
    )
    .is_err());
    assert!(VerifiedUpdate::fixture_for_check(
        &policy,
        &artifact,
        2,
        Architecture::Aarch64,
        &key.verifying_key()
    )
    .is_err());
}
#[tokio::test]
async fn updater_controller_single_check_owner_and_cancel_wait_for_original_operation() {
    // A separately held gate keeps the original operation alive until cancel.
    let fake = Fake::new();
    let held = fake
        .check_gate
        .clone()
        .acquire_many_owned(100)
        .await
        .unwrap();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let first = controller.clone();
    let running = tokio::spawn(async move { first.check_now().await });
    started(&fake.checks).await;
    assert!(controller.check_now().await.is_err());
    assert!(controller.snapshot().unwrap().busy);
    controller.cancel().unwrap();
    assert_eq!(running.await.unwrap().unwrap().phase, Phase::Cancelled);
    drop(held);
    assert!(!controller.snapshot().unwrap().busy);
    assert_eq!(
        controller.check_now().await.unwrap().phase,
        Phase::Available
    );
}
#[tokio::test]
async fn updater_controller_download_has_real_progress_and_rejects_stale_frontend_selection() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let available = controller.check_now().await.unwrap();
    assert!(controller
        .download(available.generation + 1, 2, &"a".repeat(64))
        .await
        .is_err());
    assert_eq!(fake.stages.load(Ordering::SeqCst), 0);
    let held = fake
        .stage_gate
        .clone()
        .acquire_many_owned(100)
        .await
        .unwrap();
    let child = controller.clone();
    let running = tokio::spawn(async move {
        child
            .download(available.generation, 2, &"a".repeat(64))
            .await
    });
    started(&fake.stages).await;
    let progress = controller.snapshot().unwrap();
    assert_eq!((progress.downloaded, progress.total), (25, 100));
    assert_eq!(progress.phase, Phase::Downloading);
    assert!(controller.check_now().await.is_err());
    drop(held);
    assert_eq!(running.await.unwrap().unwrap().phase, Phase::Staged);
}
#[tokio::test]
async fn updater_controller_cancelled_download_and_late_callback_cannot_replace_new_state() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let available = controller.check_now().await.unwrap();
    let held = fake
        .stage_gate
        .clone()
        .acquire_many_owned(100)
        .await
        .unwrap();
    let child = controller.clone();
    let running = tokio::spawn(async move {
        child
            .download(available.generation, 2, &"a".repeat(64))
            .await
    });
    started(&fake.stages).await;
    let callback = fake.progress.lock().unwrap().clone().unwrap();
    controller.cancel().unwrap();
    assert_eq!(running.await.unwrap().unwrap().phase, Phase::Cancelled);
    drop(held);
    controller.check_now().await.unwrap();
    let before = controller.snapshot().unwrap();
    callback(99, 100);
    let after = controller.snapshot().unwrap();
    assert_eq!(before.generation, after.generation);
    assert_eq!(before.downloaded, after.downloaded);
}
#[tokio::test]
async fn updater_controller_dropped_future_releases_owner_and_durable_shutdown_wait() {
    let fake = Fake::new();
    let held = fake
        .check_gate
        .clone()
        .acquire_many_owned(100)
        .await
        .unwrap();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let child = controller.clone();
    let running = tokio::spawn(async move { child.check_now().await });
    started(&fake.checks).await;
    running.abort();
    let _ = running.await;
    assert!(!controller.snapshot().unwrap().busy);
    drop(held);
    controller.shutdown().await.unwrap();
    assert!(controller.check_now().await.is_err());
}
#[tokio::test]
async fn updater_controller_shutdown_cancels_real_operation_and_never_launches() {
    let fake = Fake::new();
    let held = fake
        .check_gate
        .clone()
        .acquire_many_owned(100)
        .await
        .unwrap();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let child = controller.clone();
    let running = tokio::spawn(async move { child.check_now().await });
    started(&fake.checks).await;
    controller.shutdown().await.unwrap();
    running.await.unwrap().unwrap();
    drop(held);
    assert_eq!(controller.snapshot().unwrap().phase, Phase::ShuttingDown);
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn updater_controller_install_rechecks_exact_release_and_requires_completed_shutdown() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let snapshot = staged(&controller).await;
    let ticket = controller
        .prepare_install(snapshot.generation, 2, &"a".repeat(64), true)
        .await
        .unwrap();
    assert_eq!(fake.checks.load(Ordering::SeqCst), 2);
    assert!(controller.launch_install(ticket).is_err());
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
    let still_staged = controller.snapshot().unwrap();
    assert_eq!(still_staged.phase, Phase::Staged);
    assert_eq!(still_staged.downloaded, still_staged.total);
    let retried = controller
        .prepare_install(still_staged.generation, 2, &"a".repeat(64), false)
        .await
        .unwrap();
    drop(retried);
    assert_eq!(controller.snapshot().unwrap().phase, Phase::Staged);
    assert_eq!(fake.stages.load(Ordering::SeqCst), 1);
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn updater_install_ticket_cannot_be_used_by_a_different_controller() {
    let fake = Fake::new();
    let original = Controller::with_driver(fake.clone(), 1).unwrap();
    let other = Controller::with_driver(fake.clone(), 1).unwrap();
    let first = staged(&original).await;
    let second = staged(&other).await;
    let ticket = original.prepare_install(first.generation, 2, &"a".repeat(64), false).await.unwrap();
    let other_ticket = other.prepare_install(second.generation, 2, &"a".repeat(64), false).await.unwrap();
    assert_eq!(ticket.generation, other_ticket.generation);
    other.shutdown().await.unwrap();
    assert!(other.launch_install(ticket).is_err());
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
    assert_eq!(original.snapshot().unwrap().phase, Phase::Staged);
    assert_eq!(other.snapshot().unwrap().phase, Phase::ShuttingDown);
    other.launch_install(other_ticket).unwrap();
    assert_eq!(fake.launches.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn updater_controller_successful_install_uses_original_staged_and_waits_for_shutdown() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let snapshot = staged(&controller).await;
    let ticket = controller
        .prepare_install(snapshot.generation, 2, &"a".repeat(64), false)
        .await
        .unwrap();
    controller.shutdown().await.unwrap();
    controller.launch_install(ticket).unwrap();
    assert_eq!(fake.launches.load(Ordering::SeqCst), 1);
    assert_eq!(controller.snapshot().unwrap().phase, Phase::AwaitingExit);
}
#[tokio::test]
async fn updater_controller_policy_change_before_install_preserves_application_and_refuses_stale_stage(
) {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let snapshot = staged(&controller).await;
    fake.sequence.store(3, Ordering::SeqCst);
    assert!(controller
        .prepare_install(snapshot.generation, 2, &"a".repeat(64), false)
        .await
        .is_err());
    assert_eq!(fake.launches.load(Ordering::SeqCst), 0);
    assert_eq!(controller.snapshot().unwrap().phase, Phase::Error);
    assert!(controller.check_now().await.is_ok());
}
#[tokio::test(start_paused = true)]
async fn updater_controller_checks_startup_then_thirty_minutes_and_stops_on_shutdown() {
    let fake = Fake::new();
    let controller = Controller::with_driver(fake.clone(), 1).unwrap();
    let child = controller.clone();
    let periodic = tokio::spawn(async move {
        child.run_periodic(|| async { let _ = child.check_now().await; }).await
    });
    started(&fake.checks).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(fake.checks.load(Ordering::SeqCst), 1);
    tokio::time::advance(Duration::from_secs(1799)).await;
    tokio::task::yield_now().await;
    assert_eq!(fake.checks.load(Ordering::SeqCst), 1);
    tokio::time::advance(Duration::from_secs(1)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(fake.checks.load(Ordering::SeqCst), 2);
    controller.shutdown().await.unwrap();
    periodic.await.unwrap();
    tokio::time::advance(Duration::from_secs(3600)).await;
    assert_eq!(fake.checks.load(Ordering::SeqCst), 2);
}

#[path="controller_retention_tests.rs"]
mod retention_cases;
#[path = "controller_public_view_tests.rs"]
mod public_view_tests;

#[tokio::test]
async fn mobile_host_update_controller_needs_no_exe_and_cannot_prepare_any_install(){
    let controller=Controller::mobile_unavailable().unwrap();let initial=controller.snapshot().unwrap();
    assert_eq!(initial.phase,Phase::Idle);assert!(!initial.busy);assert!(initial.release.is_none());
    let observed=controller.check_now().await.unwrap();assert_eq!(observed.phase,Phase::Error);
    assert_eq!(observed.error.as_deref(),Some("移动版安装更新尚未接入，未查询或下载桌面EXE"));
    assert!(observed.release.is_none());assert_eq!((observed.downloaded,observed.total),(0,0));
    let sha="0".repeat(64);assert!(controller.download(observed.generation,1,&sha).await.is_err());
    assert!(controller.prepare_install(observed.generation,1,&sha,false).await.is_err());
    assert!(!controller.snapshot().unwrap().busy);controller.begin_shutdown().unwrap();controller.shutdown().await.unwrap();
}
