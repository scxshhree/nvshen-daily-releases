use super::*;
use crate::accounts::{Binding, NewAccount};
use fs2::FileExt;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::{sync::Semaphore, time::timeout};

const NOW: i64 = 1_793_621_877;
const PASSWORD: &str = "care32-test-original-private-password";

struct Fixture {
    _source: tempfile::TempDir,
    destination: tempfile::TempDir,
    request: CaretakerRequest,
    account_id: String,
}
impl Fixture {
    fn new(maintenance: bool) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut care = crate::care::defaults();
        for kind in ["daily", "gem", "goldtouch", "exploration"] {
            care[kind]["enabled"] = json!(false);
        }
        care["dispatch"]["enabled"] = json!(maintenance);
        care["dispatch"]["idle_enabled"] = json!(false);
        care["dispatch"]["diamond_refresh"] = json!(false);
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"dispatch":{"max_orders":1,"claim_first":false}})).unwrap(),
        )
        .unwrap();
        std::fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
        let settings = crate::settings::Store::new(destination.path().join("settings.protected"));
        settings.import_folder(None, source.path()).unwrap();
        let accounts = crate::accounts::Store::new(destination.path().join("accounts.protected"));
        let mut account = NewAccount::temporary(
            "care32-account".into(),
            PASSWORD.into(),
            crate::login::Channel::Gjx,
        );
        account.binding = Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Timer".into(),
        });
        let saved = accounts.add(None, account).unwrap();
        let runtime =
            runtime_store::Store::new(destination.path().join("caretaker.protected")).unwrap();
        runtime.set_enabled(None, true).unwrap();
        Self {
            _source: source,
            request: CaretakerRequest {
                accounts,
                settings,
                runtime,
                reward_journal: destination.path().join("free-rewards-v1.sqlite3"),
            },
            destination,
            account_id: saved.accounts[0].id.clone(),
        }
    }
    fn selection(&self) -> BatchSelection {
        let saved = self.request.accounts.snapshot().unwrap();
        self.request
            .accounts
            .select_batch(
                saved.revision.as_deref(),
                std::slice::from_ref(&self.account_id),
            )
            .unwrap()
    }
    fn manual(&self) -> Request {
        let saved = self.request.settings.snapshot().unwrap();
        Request {
            accounts: self.selection(),
            mode: Mode::LoginOnly,
            concurrency: 1,
            keys: vec![],
            admission: ExecutionAdmission::load(
                &self.request.settings,
                saved.revision.as_deref(),
                &self.request.reward_journal,
            )
            .unwrap(),
        }
    }
    fn enabled(&self, enabled: bool) {
        let current = self.request.runtime.snapshot().unwrap();
        self.request
            .runtime
            .set_enabled(current.revision.as_deref(), enabled)
            .unwrap();
    }
}

#[derive(Default)]
struct Counts {
    factories: AtomicUsize,
    connects: AtomicUsize,
    clocks: AtomicUsize,
    closes: AtomicUsize,
    close_failure: AtomicBool,
    connect_panic: AtomicBool,
    clock_panic: AtomicBool,
    factory_panic: AtomicBool,
    factory_panic_at: AtomicUsize,
}
struct Fake {
    counts: Arc<Counts>,
    connect_gate: Option<Arc<Semaphore>>,
    clock_gate: Option<Arc<Semaphore>>,
}
impl Driver for Fake {
    fn connect(
        self: Arc<Self>,
        account: LoginAccount,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            self.counts.connects.fetch_add(1, Ordering::SeqCst);
            assert!(
                !self.counts.connect_panic.load(Ordering::SeqCst),
                "synthetic connect panic"
            );
            if let Some(gate) = &self.connect_gate {
                tokio::select! {
                    permit = gate.acquire() => { permit.unwrap().forget(); },
                    _ = cancel.cancelled() => return Err("cancelled connect".into()),
                }
            }
            let binding = account.binding.unwrap();
            Ok(LoginSnapshot {
                generation: 7,
                connected: true,
                phase: "idle".into(),
                selected: Some(Role {
                    rid: binding.rid,
                    server_id: binding.server_id,
                    name: binding.name,
                    level: 1,
                }),
                ..LoginSnapshot::default()
            })
        })
    }
    fn run(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _keys: Vec<String>,
        _admission: ExecutionAdmission,
        _cancel: CancellationToken,
    ) -> Operation<Batch> {
        Box::pin(async { Err("This lifecycle fixture has no native business result".into()) })
    }
    fn scheduler_time(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Operation<SchedulerTime> {
        Box::pin(async move {
            self.counts.clocks.fetch_add(1, Ordering::SeqCst);
            assert!(
                !self.counts.clock_panic.load(Ordering::SeqCst),
                "synthetic clock panic"
            );
            if let Some(gate) = &self.clock_gate {
                tokio::select! {
                    permit = gate.acquire() => { permit.unwrap().forget(); },
                    _ = cancel.cancelled() => return Err("cancelled clock".into()),
                }
            }
            prepared.check_new_work()?;
            Ok(SchedulerTime::for_test(NOW, tokio::time::Instant::now()))
        })
    }
    fn disconnect(self: Arc<Self>) -> Operation<()> {
        Box::pin(async move {
            self.counts.closes.fetch_add(1, Ordering::SeqCst);
            if self.counts.close_failure.load(Ordering::SeqCst) {
                return Err(PASSWORD.into());
            }
            Ok(())
        })
    }
    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        Box::pin(async { Ok(LoginSnapshot::default()) })
    }
    fn cancel(&self) {}
}
fn setup(
    connect_gate: Option<Arc<Semaphore>>,
    clock_gate: Option<Arc<Semaphore>>,
) -> (Controller, Arc<Counts>) {
    let counts = Arc::new(Counts::default());
    let copy = counts.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        let call = copy.factories.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(
            !copy.factory_panic.load(Ordering::SeqCst),
            "synthetic factory panic"
        );
        assert_ne!(
            copy.factory_panic_at.load(Ordering::SeqCst),
            call,
            "synthetic later factory panic"
        );
        Ok(Arc::new(Fake {
            counts: copy.clone(),
            connect_gate: connect_gate.clone(),
            clock_gate: clock_gate.clone(),
        }))
    }));
    (controller, counts)
}
async fn until(mut predicate: impl FnMut() -> bool) {
    timeout(Duration::from_secs(15), async {
        while !predicate() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("The original caretaker stage did not complete");
}
async fn stop(controller: &Controller, id: &str) {
    timeout(Duration::from_secs(15), controller.stop_caretaker(id))
        .await
        .unwrap()
        .unwrap();
    assert!(controller.caretaker_snapshot().is_none());
}

#[tokio::test]
async fn care32_disabled_refuses_and_each_native_selected_profile_stops_before_factory() {
    let fixture = Fixture::new(true);
    let (controller, counts) = setup(None, None);
    fixture.enabled(false);
    let before = fixture.request.runtime.snapshot().unwrap().revision;
    assert!(controller.start_caretaker(fixture.request.clone()).is_err());
    assert_eq!(fixture.request.runtime.snapshot().unwrap().revision, before);
    fixture.enabled(true);
    for kind in ["daily", "gem", "goldtouch", "exploration"] {
        let current = fixture.request.settings.snapshot().unwrap();
        let mut care = current.care;
        care[kind]["enabled"] = json!(true);
        fixture
            .request
            .settings
            .save_care(current.revision.as_deref(), None, care)
            .unwrap();
        if ["daily","gem","goldtouch","exploration"].contains(&kind) {
            // Public native producers now admit DAILY and exploration. Stop before the first
            // coordinator poll; the other unsupported modules still refuse below.
            let id = controller.start_caretaker(fixture.request.clone()).unwrap();
            assert_eq!(controller.caretaker_snapshot().unwrap().id, id);
            assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
            assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
            stop(&controller, &id).await;
            assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
            assert!(!fixture.request.reward_journal.exists());
            assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
            fixture.enabled(true);
        } else {
            assert!(
                controller.start_caretaker(fixture.request.clone()).is_err(),
                "{kind}"
            );
        }
        let current = fixture.request.settings.snapshot().unwrap();
        let mut care = current.care;
        care[kind]["enabled"] = json!(false);
        fixture
            .request
            .settings
            .save_care(current.revision.as_deref(), None, care)
            .unwrap();
    }
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
    assert!(controller.caretaker_snapshot().is_none());
}

#[tokio::test]
async fn care32_sleeping_stop_disables_once_and_requires_explicit_reenable_on_restart() {
    let fixture = Fixture::new(false);
    let (controller, counts) = setup(None, None);
    let account_before = fixture.request.accounts.snapshot().unwrap().revision;
    let settings_before = fixture.request.settings.snapshot().unwrap().revision;
    let first = controller.start_caretaker(fixture.request.clone()).unwrap();
    tokio::task::yield_now().await;
    stop(&controller, &first).await;
    assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
    assert!(controller.start_caretaker(fixture.request.clone()).is_err());
    fixture.enabled(true);
    let second = controller.start_caretaker(fixture.request.clone()).unwrap();
    assert_ne!(first, second);
    stop(&controller, &second).await;
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
    assert_eq!(
        fixture.request.accounts.snapshot().unwrap().revision,
        account_before
    );
    assert_eq!(
        fixture.request.settings.snapshot().unwrap().revision,
        settings_before
    );
    assert!(!fixture.request.reward_journal.exists());
}

#[tokio::test]
async fn care32_retained_manual_login_is_neither_borrowed_nor_closed_by_timer_stop() {
    let fixture = Fixture::new(true);
    let (controller, counts) = setup(None, None);
    let manual = controller.start(fixture.manual()).unwrap();
    until(|| !controller.state.lock().unwrap().snapshot.active).await;
    assert_eq!(counts.connects.load(Ordering::SeqCst), 1);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| controller.caretaker_snapshot().unwrap().phase == "waitingForOwner").await;
    assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
    stop(&controller, &id).await;
    assert_eq!(counts.closes.load(Ordering::SeqCst), 0);
    assert_eq!(controller.state.lock().unwrap().drivers.len(), 1);
    controller.disconnect_all(&manual).await.unwrap();
    assert_eq!(counts.closes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn care32_probe_turn_excludes_duplicate_timer_manual_start_and_foreign_disconnect() {
    let fixture = Fixture::new(true);
    let clock = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(None, Some(clock));
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| counts.clocks.load(Ordering::SeqCst) == 1).await;
    assert!(controller.start_caretaker(fixture.request.clone()).is_err());
    assert!(controller.start(fixture.manual()).is_err());
    assert!(controller.disconnect_all("foreign-run").await.is_err());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
    stop(&controller, &id).await;
    assert_eq!(counts.closes.load(Ordering::SeqCst), 1);
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
}

#[tokio::test]
async fn care32_source_edit_during_probe_connect_closes_before_clock_or_reservation() {
    let fixture = Fixture::new(true);
    let connect = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(connect.clone()), None);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| counts.connects.load(Ordering::SeqCst) == 1).await;
    let saved = fixture.request.settings.snapshot().unwrap();
    let mut care = saved.care;
    care["dispatch"]["max_orders"] = json!(2);
    fixture
        .request
        .settings
        .save_care(saved.revision.as_deref(), None, care)
        .unwrap();
    connect.add_permits(1);
    until(|| counts.closes.load(Ordering::SeqCst) == 1).await;
    assert_eq!(counts.clocks.load(Ordering::SeqCst), 0);
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
    stop(&controller, &id).await;
    assert!(!fixture.request.reward_journal.exists());
}

#[tokio::test]
async fn care32_probe_connect_and_clock_panics_keep_original_close_ownership() {
    for clock in [false, true] {
        let fixture = Fixture::new(true);
        let (controller, counts) = setup(None, None);
        if clock {
            counts.clock_panic.store(true, Ordering::SeqCst);
        } else {
            counts.connect_panic.store(true, Ordering::SeqCst);
        }
        let id = controller.start_caretaker(fixture.request.clone()).unwrap();
        until(|| counts.closes.load(Ordering::SeqCst) == 1).await;
        stop(&controller, &id).await;
        assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
        assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
    }
}

#[tokio::test]
async fn care32_factory_panic_does_not_poison_shared_state_or_create_a_reservation() {
    let fixture = Fixture::new(true);
    let (controller, counts) = setup(None, None);
    counts.factory_panic.store(true, Ordering::SeqCst);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| controller.caretaker_snapshot().unwrap().error.is_some()).await;
    stop(&controller, &id).await;
    assert!(controller.state.lock().is_ok());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
}

#[tokio::test]
async fn care32_business_factory_panic_after_closed_probe_preserves_original_turn_and_bounded_stop()
{
    let fixture = Fixture::new(true);
    let (controller, counts) = setup(None, None);
    counts.factory_panic_at.store(2, Ordering::SeqCst);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| controller.caretaker_snapshot().unwrap().error.is_some()).await;
    stop(&controller, &id).await;
    assert!(controller.state.lock().is_ok());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 2);
    assert_eq!(counts.closes.load(Ordering::SeqCst), 1);
    assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
}

#[tokio::test]
async fn care32_partial_business_factory_results_remain_owned_until_original_close() {
    let fixture = Fixture::new(true);
    let saved = fixture.request.accounts.snapshot().unwrap();
    let mut second = NewAccount::temporary(
        "care32-second".into(),
        PASSWORD.into(),
        crate::login::Channel::Gjx,
    );
    second.binding = Some(Binding {
        rid: 8,
        server_id: "ns_300".into(),
        name: "Second".into(),
    });
    fixture
        .request
        .accounts
        .add(saved.revision.as_deref(), second)
        .unwrap();
    let (controller, counts) = setup(None, None);
    counts.factory_panic_at.store(3, Ordering::SeqCst);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| controller.caretaker_snapshot().unwrap().error.is_some()).await;
    {
        let held = controller.state.lock().unwrap();
        let turn = held.caretaker_turn.as_ref().unwrap();
        assert_eq!(turn.unpublished.len(), 1);
        assert!(turn.probe.is_none() && turn.run_id.is_none());
        assert!(held.drivers.is_empty());
    }
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
    stop(&controller, &id).await;
    assert!(controller.state.lock().is_ok());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 3);
    assert_eq!(counts.closes.load(Ordering::SeqCst), 2);
    assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
}

#[tokio::test]
async fn care32_delayed_original_stop_never_disables_a_new_explicit_owner() {
    let fixture = Fixture::new(false);
    let (controller, counts) = setup(None, None);
    let first = controller.start_caretaker(fixture.request.clone()).unwrap();
    let original = controller.state.lock().unwrap().caretaker.clone().unwrap();
    stop(&controller, &first).await;
    fixture.enabled(true);
    let second = controller.start_caretaker(fixture.request.clone()).unwrap();
    assert!(controller.finish_caretaker_stop(&original).await.is_err());
    assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
    assert_eq!(controller.caretaker_snapshot().unwrap().id, second);
    stop(&controller, &second).await;
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn care32_failed_probe_close_retains_original_driver_until_explicit_stop_retry() {
    let fixture = Fixture::new(true);
    let clock = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(None, Some(clock));
    counts.close_failure.store(true, Ordering::SeqCst);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| counts.clocks.load(Ordering::SeqCst) == 1).await;
    assert!(
        timeout(Duration::from_secs(15), controller.stop_caretaker(&id))
            .await
            .unwrap()
            .is_err()
    );
    assert!(controller.caretaker_snapshot().unwrap().stopping);
    assert!(controller.start(fixture.manual()).is_err());
    assert!(controller.start_caretaker(fixture.request.clone()).is_err());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
    assert!(controller
        .state
        .lock()
        .unwrap()
        .caretaker_turn
        .as_ref()
        .unwrap()
        .probe
        .is_some());
    let shown = serde_json::to_string(&controller.caretaker_snapshot()).unwrap();
    assert!(!shown.contains(PASSWORD));
    counts.close_failure.store(false, Ordering::SeqCst);
    stop(&controller, &id).await;
    assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn care32_disabled_commit_failure_retains_stop_owner_without_new_work() {
    let fixture = Fixture::new(false);
    let (controller, counts) = setup(None, None);
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| controller.state.lock().unwrap().caretaker_turn.is_none()).await;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(fixture.destination.path().join("caretaker.lock"))
        .unwrap();
    lock.try_lock_exclusive().unwrap();
    assert!(
        timeout(Duration::from_secs(15), controller.stop_caretaker(&id))
            .await
            .unwrap()
            .is_err()
    );
    assert!(controller.caretaker_snapshot().unwrap().stopping);
    assert!(controller.start(fixture.manual()).is_err());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
    FileExt::unlock(&lock).unwrap();
    stop(&controller, &id).await;
    assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
}

#[tokio::test]
async fn care32_pending_original_reservation_is_not_recovered_or_replayed_on_start() {
    let fixture = Fixture::new(true);
    let accounts = fixture.request.accounts.snapshot().unwrap();
    let settings = fixture.request.settings.snapshot().unwrap();
    let runtime = fixture.request.runtime.snapshot().unwrap();
    let plan = runtime
        .plan(&accounts.accounts, &settings.care, NOW)
        .unwrap()
        .unwrap();
    fixture
        .request
        .runtime
        .reserve_selected(runtime.revision.as_deref(), &plan, &fixture.selection())
        .unwrap();
    let before = fixture.request.runtime.snapshot().unwrap();
    let (controller, counts) = setup(None, None);
    assert!(controller.start_caretaker(fixture.request.clone()).is_err());
    let after = fixture.request.runtime.snapshot().unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.pending_id, before.pending_id);
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn care32_shutdown_joins_sleeping_timer_and_preserves_enabled_before_return() {
    let fixture = Fixture::new(false);
    let (controller, counts) = setup(None, None);
    controller.start_caretaker(fixture.request.clone()).unwrap();
    timeout(Duration::from_secs(15), controller.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert!(controller.caretaker_snapshot().is_none());
    assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
    assert!(controller.start_caretaker(fixture.request.clone()).is_err());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn care32_shutdown_captured_owner_can_finish_before_the_join_without_a_false_error() {
    let fixture = Fixture::new(false);
    let (controller, counts) = setup(None, None);
    controller.start_caretaker(fixture.request.clone()).unwrap();
    let original = controller.state.lock().unwrap().caretaker.clone().unwrap();
    controller.begin_shutdown();
    until(|| *original.returned.borrow()).await;
    assert!(controller.caretaker_snapshot().is_none());
    assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
    timeout(
        Duration::from_secs(15),
        controller.join_caretaker_stop(original),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(15), controller.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
}

// Current runtime state is the encrypted append journal and its protected
// anchor. No immutable legacy caretaker.protected needs to exist on first use.
fn power_runtime_bytes(fixture:&Fixture)->std::collections::BTreeMap<&'static str,Option<Vec<u8>>>{
 let mut bytes=std::collections::BTreeMap::new();
 for name in ["caretaker.protected","caretaker-events.sqlite3","caretaker-journal.protected",
  "caretaker-events.sqlite3-journal","caretaker-events.sqlite3-wal","caretaker-events.sqlite3-shm"]{
  let value=match std::fs::read(fixture.destination.path().join(name)){
   Ok(value)=>Some(value),Err(error)if error.kind()==std::io::ErrorKind::NotFound=>None,Err(error)=>panic!("original runtime file {name} unreadable: {error}"),
  };bytes.insert(name,value);
 }
 assert!(bytes["caretaker-events.sqlite3"].is_some());
 assert!(bytes["caretaker-journal.protected"].is_some());
 bytes
}

#[tokio::test]
async fn desktop_power_pause_preserves_enabled_intent_and_same_coordinator_owner(){
 let fixture=Fixture::new(false);let(controller,counts)=setup(None,None);
 let id=controller.start_caretaker(fixture.request.clone()).unwrap();
 let before=power_runtime_bytes(&fixture);
 controller.begin_power_pause();
 timeout(Duration::from_secs(15),controller.drain_power_pause()).await.unwrap().unwrap();
 assert!(controller.power_is_paused());assert!(controller.power_care_owned());
 assert!(controller.start(fixture.manual()).is_err());
 assert!(controller.start_caretaker(fixture.request.clone()).is_err());
 assert_eq!(controller.caretaker_snapshot().unwrap().id,id);
 assert_eq!(power_runtime_bytes(&fixture),before);
 assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
 controller.resume_after_power().unwrap();tokio::task::yield_now().await;
 assert_eq!(controller.caretaker_snapshot().unwrap().id,id);
 assert_eq!(counts.factories.load(Ordering::SeqCst),0);
 stop(&controller,&id).await;assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
}
#[tokio::test]
async fn desktop_power_pause_cancels_original_probe_without_disabling_or_replacing_owner(){
 let fixture=Fixture::new(true);let gate=Arc::new(Semaphore::new(0));let(controller,counts)=setup(Some(gate),None);
 let id=controller.start_caretaker(fixture.request.clone()).unwrap();
 until(||counts.connects.load(Ordering::SeqCst)==1).await;
 let before=power_runtime_bytes(&fixture);
 controller.begin_power_pause();
 timeout(Duration::from_secs(15),controller.drain_power_pause()).await.unwrap().unwrap();
 assert_eq!(controller.caretaker_snapshot().unwrap().id,id);
 assert_eq!(counts.factories.load(Ordering::SeqCst),1);
 assert!(controller.state.lock().unwrap().caretaker_turn.is_none());
 assert_eq!(power_runtime_bytes(&fixture),before);
 assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
 assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
 stop(&controller,&id).await;assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
}
#[tokio::test]
async fn desktop_power_pause_never_clears_or_replays_an_original_unknown_reservation(){
 let fixture=Fixture::new(true);let accounts=fixture.request.accounts.snapshot().unwrap();let settings=fixture.request.settings.snapshot().unwrap();let runtime=fixture.request.runtime.snapshot().unwrap();
 let plan=runtime.plan(&accounts.accounts,&settings.care,NOW).unwrap().unwrap();
 fixture.request.runtime.reserve_selected(runtime.revision.as_deref(),&plan,&fixture.selection()).unwrap();
 let before=power_runtime_bytes(&fixture);
 let(controller,counts)=setup(None,None);controller.begin_power_pause();
 timeout(Duration::from_secs(15),controller.drain_power_pause()).await.unwrap().unwrap();
 controller.resume_after_power().unwrap();
 assert!(controller.start_caretaker(fixture.request.clone()).is_err());
 assert_eq!(counts.factories.load(Ordering::SeqCst),0);
 assert_eq!(power_runtime_bytes(&fixture),before);
 assert!(fixture.request.runtime.snapshot().unwrap().has_pending());
 assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
}


#[tokio::test]
async fn mobile_foreground_reuses_care_owner_but_requires_a_fresh_native_clock_probe() {
    let fixture = Fixture::new(true);
    let (controller, counts) = setup(None, Some(Arc::new(Semaphore::new(0))));
    let id = controller.start_caretaker(fixture.request.clone()).unwrap();
    until(|| counts.clocks.load(Ordering::SeqCst) == 1).await;
    let before = power_runtime_bytes(&fixture);
    controller.begin_power_pause();
    timeout(Duration::from_secs(15), controller.drain_power_pause()).await.unwrap().unwrap();
    assert_eq!(controller.caretaker_snapshot().unwrap().id, id);
    assert_eq!(counts.closes.load(Ordering::SeqCst), 1);
    assert_eq!(counts.factories.load(Ordering::SeqCst), 1);
    assert!(fixture.request.runtime.snapshot().unwrap().is_enabled());
    assert_eq!(power_runtime_bytes(&fixture), before);
    assert!(controller.start(fixture.manual()).is_err());
    controller.resume_after_power().unwrap();
    until(|| counts.clocks.load(Ordering::SeqCst) == 2).await;
    assert_eq!(controller.caretaker_snapshot().unwrap().id, id);
    assert_eq!(counts.factories.load(Ordering::SeqCst), 2);
    assert_eq!(counts.connects.load(Ordering::SeqCst), 2);
    assert_eq!(power_runtime_bytes(&fixture), before);
    assert!(!fixture.request.runtime.snapshot().unwrap().has_pending());
    stop(&controller, &id).await;
    assert_eq!(counts.closes.load(Ordering::SeqCst), 2);
    assert!(!fixture.request.runtime.snapshot().unwrap().is_enabled());
}

#[tokio::test]
async fn mobile_process_relaunch_keeps_original_pending_sql_journal_across_next_day() {
    let fixture = Fixture::new(true);
    let accounts = fixture.request.accounts.snapshot().unwrap();
    let settings = fixture.request.settings.snapshot().unwrap();
    let runtime = fixture.request.runtime.snapshot().unwrap();
    let plan = runtime.plan(&accounts.accounts, &settings.care, NOW).unwrap().unwrap();
    fixture.request.runtime.reserve_selected(runtime.revision.as_deref(), &plan, &fixture.selection()).unwrap();
    let original_pending = fixture.request.runtime.snapshot().unwrap().pending_id;
    let before = power_runtime_bytes(&fixture);
    // Reconstruct every store and controller, as after Android process reclamation.
    let reopened = CaretakerRequest {
        accounts: crate::accounts::Store::new(fixture.destination.path().join("accounts.protected")),
        settings: crate::settings::Store::new(fixture.destination.path().join("settings.protected")),
        runtime: runtime_store::Store::new(fixture.destination.path().join("caretaker.protected")).unwrap(),
        reward_journal: fixture.request.reward_journal.clone(),
    };
    let saved = reopened.runtime.snapshot().unwrap();
    assert_eq!(saved.pending_id, original_pending);
    assert!(saved.is_enabled());
    let accounts = reopened.accounts.snapshot().unwrap();
    let settings = reopened.settings.snapshot().unwrap();
    assert!(saved.plan(&accounts.accounts, &settings.care, NOW + 86_400).unwrap().is_none());
    let (relaunched, counts) = setup(None, None);
    assert!(relaunched.start_caretaker(reopened).is_err());
    assert_eq!(counts.factories.load(Ordering::SeqCst), 0);
    assert_eq!(power_runtime_bytes(&fixture), before);
    assert_eq!(fixture.request.runtime.snapshot().unwrap().pending_id, original_pending);
    assert!(!fixture.request.reward_journal.exists());
}
