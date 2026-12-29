use super::*;
use crate::care::{planner::Plan, runtime_store::Store};
use serde_json::{json, Value};

struct Fixture {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    request: Request,
    store: Store,
}
impl Fixture {
    fn new(count: usize) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut request = request(destination.path(), count, Mode::LoginOnly);
        let mut care = crate::care::defaults();
        for section in ["daily", "gem", "goldtouch", "exploration"] {
            care[section]["enabled"] = json!(false);
        }
        care["dispatch"]["enabled"] = json!(true);
        care["dispatch"]["idle_enabled"] = json!(false);
        care["dispatch"]["diamond_refresh"] = json!(false);
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"dispatch":{"max_orders":2,"claim_first":false}})).unwrap(),
        )
        .unwrap();
        std::fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
        let settings = crate::settings::Store::new(destination.path().join("settings.protected"));
        let saved = settings.import_folder(None, source.path()).unwrap();
        request.admission = ExecutionAdmission::load(
            &settings,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let store = Store::new(destination.path().join("caretaker.protected")).unwrap();
        store.set_enabled(None, true).unwrap();
        Self {
            source,
            destination,
            request,
            store,
        }
    }
    fn plan(&self) -> Plan {
        let care: Value = serde_json::from_slice(
            &std::fs::read(self.source.path().join("unattended_settings.json")).unwrap(),
        )
        .unwrap();
        self.store
            .snapshot()
            .unwrap()
            .plan(
                &self
                    .request
                    .accounts
                    .iter()
                    .map(|(summary, _)| summary.clone())
                    .collect::<Vec<_>>(),
                &care,
                crate::dispatch_execute::tests::NOW,
            )
            .unwrap()
            .unwrap()
    }
    fn identity(&self, index: usize) -> String {
        let account = &self.request.accounts[index].0;
        let role = account.primary_role.as_ref().unwrap();
        crate::spending::identity(
            &account.account,
            account.channel.id(),
            role.rid,
            &role.server_id,
        )
        .unwrap()
    }
}
async fn done(controller: &Controller) -> Snapshot {
    timeout(Duration::from_secs(60), async {
        loop {
            let snapshot = controller.snapshot().await;
            if !snapshot.active {
                return snapshot;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}
fn rows(store: &Store) -> Value {
    store.snapshot().unwrap().ledger.value()["roles"].clone()
}

#[tokio::test]
async fn batch27_twelve_original_roles_finish_not_started_and_release_every_connection() {
    let mut fixture = Fixture::new(12);
    let plan = fixture.plan();
    let (controller, counts) = setup(None, None);
    let accounts = std::mem::take(&mut fixture.request.accounts);
    let request = Request {
        accounts,
        ..fixture.request
    };
    controller
        .start_maintenance(request, fixture.store.clone(), &plan)
        .unwrap();
    let state = done(&controller).await;
    assert_eq!(state.mode, Some(Mode::Maintenance));
    assert!(state.caretaker_settled);
    assert!(
        state.caretaker_error.is_none(),
        "{:?}",
        state.caretaker_error
    );
    assert!(state
        .rows
        .iter()
        .all(|row| row.status == Status::Failed && row.history_id.is_some()));
    assert_eq!(counts.calls.load(Ordering::SeqCst), 12);
    assert_eq!(counts.peak.load(Ordering::SeqCst), 12);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert!(!state.holds_sessions);
    let state = fixture.store.snapshot().unwrap();
    assert!(state.pending_id.is_none());
    assert!(state.ledger.value()["roles"]
        .as_object()
        .unwrap()
        .values()
        .all(|row| row["maintenance_state"] == "done" && row["maintenance_success_at"].is_null()));
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
    let reopened = Store::new(fixture.destination.path().join("caretaker.protected")).unwrap();
    assert_eq!(
        reopened.snapshot().unwrap().ledger.value(),
        state.ledger.value()
    );
}

#[tokio::test]
async fn batch27_bad_login_wrong_role_and_panic_before_business_are_original_not_started() {
    let mut fixture = Fixture::new(3);
    for (index, name) in ["bad", "wrong", "panic"].iter().enumerate() {
        fixture.request.accounts[index].0.account = (*name).into();
        fixture.request.accounts[index].1.account = zeroize::Zeroizing::new((*name).into());
    }
    let plan = fixture.plan();
    let (controller, counts) = setup(None, None);
    controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .unwrap();
    let state = done(&controller).await;
    assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
    assert!(state.rows.iter().all(|row| row.status == Status::Failed));
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
    assert!(rows(&fixture.store)
        .as_object()
        .unwrap()
        .values()
        .all(|row| row["maintenance_reason"] == "未开始业务任务"));
}

#[tokio::test]
async fn batch27_last_roles_old_block_rejects_all_before_factory_or_reservation() {
    let fixture = Fixture::new(12);
    let plan = fixture.plan();
    let last = fixture.identity(11);
    std::fs::write(
        fixture.source.path().join("unattended.json"),
        serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
            (last):{"maintenance_state":"blocked"}
        }}))
        .unwrap(),
    )
    .unwrap();
    let created = Arc::new(AtomicUsize::new(0));
    let copy = created.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        copy.fetch_add(1, Ordering::SeqCst);
        panic!("must refuse before creating a driver");
    }));
    let before = fixture.store.snapshot().unwrap().revision;
    assert!(controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .is_err());
    assert_eq!(created.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
    assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn batch27_exact_plan_role_set_and_summary_cannot_be_replaced_before_factory() {
    for fault in 0..4 {
        let mut fixture = Fixture::new(2);
        let plan = fixture.plan();
        match fault {
            0 => {
                fixture.request.accounts = BatchSelection::fixture(
                    std::mem::take(&mut fixture.request.accounts)
                        .into_iter().take(1)
                        .map(|(summary, login)| (summary, login.into_parts().0))
                        .collect()
                );
            }
            1 => {
                fixture.request.accounts[1].0.id.push_str("-foreign");
            }
            2 => {
                fixture.request.accounts[1].0.note.push_str("-changed");
            }
            _ => {
                fixture.request.accounts[1]
                    .0
                    .primary_role
                    .as_mut()
                    .unwrap()
                    .name
                    .push('x');
                fixture.request.accounts[1]
                    .1
                    .binding
                    .as_mut()
                    .unwrap()
                    .name
                    .push('x');
            }
        }
        let (controller, counts) = setup(None, None);
        let before = fixture.store.snapshot().unwrap().revision;
        assert!(controller
            .start_maintenance(fixture.request, fixture.store.clone(), &plan)
            .is_err());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.store.snapshot().unwrap().revision, before);
    }
}

#[tokio::test]
async fn batch27_changed_saved_profile_cannot_reserve_an_old_care_plan() {
    let mut fixture = Fixture::new(2);
    let plan = fixture.plan();
    let settings =
        crate::settings::Store::new(fixture.destination.path().join("settings.protected"));
    let original = settings.snapshot().unwrap();
    let mut care = original.care;
    care["dispatch"]["max_orders"] = json!(1);
    let saved = settings
        .save_care(original.revision.as_deref(), None, care)
        .unwrap();
    fixture.request.admission = ExecutionAdmission::load(
        &settings,
        saved.revision.as_deref(),
        &fixture.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let (controller, counts) = setup(None, None);
    let before = fixture.store.snapshot().unwrap().revision;
    assert!(controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
}

#[tokio::test]
async fn batch27_stop_saves_disabled_and_settles_queued_roles_without_starting_more_logins() {
    let mut fixture = Fixture::new(12);
    fixture.request.concurrency = 1;
    let plan = fixture.plan();
    let gate = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(gate), None);
    let id = controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .unwrap();
    timeout(Duration::from_secs(10), async {
        while counts.calls.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    controller.stop(&id).unwrap();
    assert_eq!(
        fixture.store.snapshot().unwrap().ledger.value()["enabled"],
        false
    );
    let state = done(&controller).await;
    assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert!(!state.holds_sessions);
    let persisted = fixture.store.snapshot().unwrap();
    assert!(persisted.pending_id.is_none());
    assert_eq!(persisted.ledger.value()["enabled"], false);
    assert_eq!(
        persisted.ledger.value()["roles"].as_object().unwrap().len(),
        12
    );
}

struct StartedPanic(Arc<Fake>);
impl Driver for StartedPanic {
    fn connect(
        self: Arc<Self>,
        account: LoginAccount,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        self.0.clone().connect(account, cancel)
    }
    fn run(
        self: Arc<Self>,
        state: LoginSnapshot,
        keys: Vec<String>,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
    ) -> Operation<Batch> {
        self.0.clone().run(state, keys, admission, cancel)
    }
    fn run_maintenance(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        _cancel: CancellationToken,
    ) -> Operation<crate::login::service::DispatchRun> {
        Box::pin(async move {
            prepared.start_caretaker().unwrap();
            panic!("synthetic loss after the original started boundary");
        })
    }
    fn disconnect(self: Arc<Self>) -> Operation<()> {
        self.0.clone().disconnect()
    }
    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        self.0.clone().snapshot()
    }
    fn cancel(&self) {
        self.0.cancel();
    }
}
#[tokio::test]
async fn batch27_started_worker_loss_keeps_original_pending_after_connection_cleanup() {
    let fixture = Fixture::new(1);
    let plan = fixture.plan();
    let counts = Arc::new(Counts::default());
    let copy = counts.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        Ok(Arc::new(StartedPanic(Arc::new(Fake {
            counts: copy.clone(),
            state: Mutex::new(LoginSnapshot::default()),
            connect_gate: None,
            close_gate: None,
        }))))
    }));
    controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .unwrap();
    let state = done(&controller).await;
    assert!(!state.caretaker_settled);
    assert!(state.caretaker_error.is_some());
    assert!(!state.holds_sessions);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert!(fixture.store.snapshot().unwrap().pending_id.is_some());
    assert_eq!(
        rows(&fixture.store)
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()["maintenance_state"],
        "reserved"
    );
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn batch27_retained_login_connections_and_manual_mode_cannot_bypass_reservation_entry() {
    let fixture = Fixture::new(1);
    let plan = fixture.plan();
    let (controller, counts) = setup(None, None);
    let other = tempfile::tempdir().unwrap();
    let id = controller
        .start(request(other.path(), 1, Mode::LoginOnly))
        .unwrap();
    let state = done(&controller).await;
    assert!(state.holds_sessions);
    assert!(controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .is_err());
    assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    controller.disconnect_all(&id).await.unwrap();
    let mut forged = request(other.path(), 1, Mode::Maintenance);
    forged.keys = vec!["dispatch".into()];
    assert!(controller.start(forged).is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn batch27_close_drain_keeps_controller_busy_and_pending_until_native_disconnect_finishes() {
    let fixture = Fixture::new(1);
    let plan = fixture.plan();
    let close = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(None, Some(close.clone()));
    controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .unwrap();
    timeout(Duration::from_secs(15), async {
        while counts.connected.load(Ordering::SeqCst) == 0
            || controller.snapshot().await.rows[0].history_id.is_none()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(controller.snapshot().await.active);
    assert!(fixture.store.snapshot().unwrap().pending_id.is_some());
    let other = tempfile::tempdir().unwrap();
    assert!(controller
        .start(request(other.path(), 1, Mode::LoginOnly))
        .is_err());
    close.add_permits(1);
    let state = done(&controller).await;
    assert!(state.caretaker_settled);
    assert!(!state.holds_sessions);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
}

#[tokio::test]
async fn batch27_shutdown_cancels_login_disables_schedule_and_awaits_original_cleanup() {
    let mut fixture = Fixture::new(12);
    fixture.request.concurrency = 1;
    let plan = fixture.plan();
    let (controller, counts) = setup(Some(Arc::new(Semaphore::new(0))), None);
    controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .unwrap();
    timeout(Duration::from_secs(10), async {
        while counts.calls.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    timeout(Duration::from_secs(20), controller.shutdown())
        .await
        .unwrap()
        .unwrap();
    let state = controller.snapshot().await;
    assert!(!state.active && !state.holds_sessions);
    assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    let persisted = fixture.store.snapshot().unwrap();
    assert_eq!(persisted.ledger.value()["enabled"], false);
    assert!(persisted.pending_id.is_none());
    let other = tempfile::tempdir().unwrap();
    assert!(controller
        .start(request(other.path(), 1, Mode::LoginOnly))
        .is_err());
}

#[tokio::test]
async fn desktop_power_pause_of_reserved_maintenance_keeps_enabled_but_explicit_stop_disables(){
 for explicit_stop in [false,true]{
  let fixture=Fixture::new(1);let plan=fixture.plan();
  let(controller,counts)=setup(Some(Arc::new(Semaphore::new(0))),None);
  let id=controller.start_maintenance(fixture.request,fixture.store.clone(),&plan).unwrap();
  assert!(fixture.store.snapshot().unwrap().pending_id.is_some());
  controller.begin_power_pause();
  assert!(fixture.store.snapshot().unwrap().is_enabled(),"power barrier must not call user stop or disable");
  if explicit_stop{controller.stop(&id).unwrap();assert!(!fixture.store.snapshot().unwrap().is_enabled());}
  timeout(Duration::from_secs(20),controller.drain_power_pause()).await.unwrap().unwrap();
  let current=fixture.store.snapshot().unwrap();
  assert_eq!(current.is_enabled(),!explicit_stop,"final cleanup must retain the original cancellation cause");
  assert!(current.pending_id.is_none());
  assert_eq!(counts.runs.load(Ordering::SeqCst),0);
  assert_eq!(counts.connected.load(Ordering::SeqCst),0);
  assert!(!controller.snapshot().await.holds_sessions);
  controller.resume_after_power().unwrap();
  assert_eq!(fixture.store.snapshot().unwrap().is_enabled(),!explicit_stop);
 }
}
