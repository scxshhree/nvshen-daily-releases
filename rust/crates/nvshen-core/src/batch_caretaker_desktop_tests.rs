//! UNCOMPILED/UNRUN definitions using real protected Stores and original journal.
use super::*;
use crate::accounts::{Binding, NewAccount};
use fs2::FileExt;
use serde_json::json;

struct Fixture {
    _legacy: tempfile::TempDir,
    data: tempfile::TempDir,
    stores: Stores,
}
impl Fixture {
    fn new() -> Self {
        let legacy = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let mut care = crate::care::defaults();
        for section in ["daily", "gem", "goldtouch", "exploration"] { care[section]["enabled"] = json!(false); }
        care["dispatch"]["enabled"] = json!(false);
        care["dispatch"]["idle_enabled"] = json!(false);
        std::fs::write(legacy.path().join("task_params.json"), b"{}").unwrap();
        std::fs::write(legacy.path().join("unattended_settings.json"), serde_json::to_vec(&care).unwrap()).unwrap();
        let settings = crate::settings::Store::new(data.path().join("settings.protected"));
        settings.import_folder(None, legacy.path()).unwrap();
        let accounts = crate::accounts::Store::new(data.path().join("accounts.json"));
        let mut account = NewAccount::temporary("desktop-care".into(), "care-desktop-private-password".into(), crate::login::Channel::Gjx);
        account.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Desktop".into() });
        accounts.add(None, account).unwrap();
        let stores = Stores::new(accounts, settings, data.path().to_owned()).unwrap();
        Self { _legacy: legacy, data, stores }
    }
    fn expected(&self, controller: &Controller) -> StartRequest {
        let view = controller.care_view(&self.stores).unwrap();
        StartRequest { account_revision: view.account_revision, settings_revision: view.settings_revision, runtime_revision: view.runtime_revision }
    }
    fn profile(&self, edit: impl FnOnce(&mut Value)) {
        let saved = self.stores.request.settings.snapshot().unwrap();
        let mut care = saved.care;
        edit(&mut care);
        self.stores.request.settings.save_care(saved.revision.as_deref(), None, care).unwrap();
    }
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        ["accounts.json", "settings.protected"].into_iter().map(|leaf| {
            let path = self.data.path().join(leaf); let bytes = std::fs::read(&path).unwrap(); (path, bytes)
        }).collect()
    }
}
fn controller() -> Controller {
    Controller::with_factory(Arc::new(|| Err("The sleeping desktop lifecycle must never open a driver".into())))
}
async fn stopped(controller: &Controller, stores: &Stores, id: String) {
    tokio::time::timeout(Duration::from_secs(15), controller.stop_care(stores, StopRequest::Owner { id }))
        .await.unwrap().unwrap();
}

#[tokio::test]
async fn desktop_care_snapshot_is_read_only_and_does_not_restore_saved_enabled_intent() {
    let fixture = Fixture::new(); let controller = controller(); let files = fixture.files();
    let first = controller.care_view(&fixture.stores).unwrap();
    let second = controller.care_view(&fixture.stores).unwrap();
    assert!(second.observation > first.observation);
    assert!(second.runtime_enabled == Some(false) && second.owner.is_none());
    assert!(controller.resume_saved_care(&fixture.stores).unwrap().is_none());
    assert!(!fixture.data.path().join("caretaker-events.sqlite3").exists());
    fixture.stores.request.runtime.set_enabled(None, true).unwrap();
    let before = fixture.stores.request.runtime.snapshot().unwrap().revision;
    let reopened = Stores::new(fixture.stores.request.accounts.clone(), fixture.stores.request.settings.clone(), fixture.data.path().to_owned()).unwrap();
    let snapshot = controller.care_view(&reopened).unwrap();
    assert!(snapshot.runtime_enabled == Some(true) && snapshot.owner.is_none());
    assert_eq!(snapshot.runtime_revision, before);
    assert!(snapshot.daily_finalization_available);assert_eq!(snapshot.daily_native_keys.len(),27);assert_eq!(snapshot.daily_deferred_keys,vec!["goldtouch".to_owned()]);
    assert!(snapshot.daily_native_keys.contains(&"arena".into()));
    assert!(snapshot.daily_native_keys.contains(&"guildboss".into()));
    assert_eq!(snapshot.daily_native_keys.len() + snapshot.daily_deferred_keys.len(), 28);
    assert!(!fixture.data.path().join("free-rewards-v1.sqlite3").exists());
    for (path, before) in files { assert_eq!(std::fs::read(path).unwrap(), before); }
}

#[tokio::test]
async fn desktop_care_explicit_start_stops_same_owner_and_duplicate_or_foreign_ids_refuse() {
    let fixture = Fixture::new(); let controller = controller();
    let expected = fixture.expected(&controller);
    let id = controller.start_care(&fixture.stores, expected.clone()).unwrap();
    assert!(fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    assert!(controller.start_care(&fixture.stores, expected).is_err());
    assert!(controller.stop_care(&fixture.stores, StopRequest::Owner { id: "foreign".into() }).await.is_err());
    assert_eq!(controller.care_view(&fixture.stores).unwrap().owner.unwrap().id, id);
    stopped(&controller, &fixture.stores, id).await;
    assert!(controller.care_view(&fixture.stores).unwrap().owner.is_none());
    assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
}

#[tokio::test]
async fn desktop_care_stale_each_store_revision_refuses_without_enable_or_owner() {
    let fixture = Fixture::new(); let controller = controller();
    for field in 0..3 {
        let mut expected = fixture.expected(&controller);
        match field { 0 => expected.account_revision = Some("stale".into()), 1 => expected.settings_revision = Some("stale".into()), _ => expected.runtime_revision = Some("stale".into()) }
        assert!(controller.start_care(&fixture.stores, expected).is_err());
        assert!(controller.care_view(&fixture.stores).unwrap().owner.is_none());
        assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    }
}

#[tokio::test]
async fn desktop_care_default_native_profiles_remain_saved_and_require_explicit_enable() {
    let fixture = Fixture::new(); let controller = controller();
    fixture.profile(|care| *care = crate::care::defaults());
    let before = fixture.files();
    let view = controller.care_view(&fixture.stores).unwrap();
    assert!(view.blockers.is_empty(),"{:?}",view.blockers);
    assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    assert!(controller.care_view(&fixture.stores).unwrap().owner.is_none());
    let id=controller.start_care(&fixture.stores,fixture.expected(&controller)).unwrap();
    stopped(&controller,&fixture.stores,id).await;
    assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    for (path, bytes) in before { assert_eq!(std::fs::read(path).unwrap(), bytes); }
}

#[tokio::test]
async fn desktop_care_role_override_is_complete_and_preserves_false_zero_and_empty_lists() {
    let fixture = Fixture::new(); let controller = controller();
    let initial = controller.care_view(&fixture.stores).unwrap();
    let key = initial.roles[0].profile_key.clone().unwrap();
    let mut role = initial.roles[0].effective_profile.clone().unwrap();
    role["concurrency"] = json!(1); role["dispatch"]["cycle_gold"] = json!(0);
    role["dispatch"]["unlimited"] = json!(false); role["gem"]["white_names"] = json!([]);
    let settings = fixture.stores.request.settings.snapshot().unwrap();
    fixture.stores.request.settings.save_care(settings.revision.as_deref(), Some(&key), role.clone()).unwrap();
    fixture.profile(|care| care["concurrency"] = json!(12));
    let view = controller.care_view(&fixture.stores).unwrap();
    assert_eq!(view.global_profile["concurrency"], 12);
    assert_eq!(view.roles[0].profile_scope, "role");
    assert_eq!(view.roles[0].effective_profile.as_ref().unwrap(), &role);
    assert_eq!(view.roles[0].runtime, Value::Null);
}

#[tokio::test]
async fn desktop_care_enable_lock_failure_retains_stoppable_original_owner() {
    let fixture = Fixture::new(); let controller = controller();
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(fixture.data.path().join("caretaker.lock")).unwrap();
    lock.try_lock_exclusive().unwrap();
    assert!(controller.start_care(&fixture.stores, fixture.expected(&controller)).is_err());
    let view = controller.care_view(&fixture.stores).unwrap();
    let owner = view.owner.unwrap(); assert_eq!(owner.phase, "stopRequired"); assert!(owner.stopping);
    assert_eq!(view.runtime_enabled, Some(false));
    drop(lock);
    stopped(&controller, &fixture.stores, owner.id).await;
    assert!(controller.care_view(&fixture.stores).unwrap().owner.is_none());
}

#[tokio::test]
async fn desktop_care_after_actual_enable_commit_failure_keeps_owner_and_never_restores_before() {
    let fixture = Fixture::new(); let controller = controller();
    AFTER_ENABLED_COMMIT.with(|slot| *slot.borrow_mut() = Some(Box::new(|| Err("injected return failure after original COMMIT".into()))));
    assert!(controller.start_care(&fixture.stores, fixture.expected(&controller)).is_err());
    let view = controller.care_view(&fixture.stores).unwrap();
    assert_eq!(view.runtime_enabled, Some(true));
    let owner = view.owner.unwrap(); assert_eq!(owner.phase, "stopRequired");
    assert!(controller.start_care(&fixture.stores, fixture.expected(&controller)).is_err());
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(fixture.data.path().join("caretaker.lock")).unwrap();
    lock.try_lock_exclusive().unwrap();
    assert!(controller.stop_care(&fixture.stores, StopRequest::Owner { id: owner.id.clone() }).await.is_err());
    assert_eq!(controller.care_view(&fixture.stores).unwrap().owner.unwrap().id, owner.id);
    drop(lock);
    stopped(&controller, &fixture.stores, owner.id).await;
    assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
}

#[tokio::test]
async fn desktop_care_actual_commit_then_accounts_read_failure_keeps_owner_visible_and_stop_retryable() {
    let fixture = Fixture::new(); let controller = controller();
    let account_path = fixture.data.path().join("accounts.json"); let failed_path = account_path.clone();
    AFTER_ENABLED_COMMIT.with(|slot| *slot.borrow_mut() = Some(Box::new(move || {
        std::fs::write(failed_path, b"unreadable-account-document").unwrap();
        Err("return failure after actual COMMIT and account read failure".into())
    })));
    assert!(controller.start_care(&fixture.stores, fixture.expected(&controller)).is_err());
    let view = controller.care_view(&fixture.stores).unwrap();
    assert!(!view.store_readable); assert!(view.read_error.is_some()); assert_eq!(view.runtime_enabled, None);
    assert_eq!(view.global_profile, Value::Null); assert_eq!(view.runtime, Value::Null); assert!(view.roles.is_empty());
    let owner = view.owner.unwrap(); assert_eq!(owner.phase, "stopRequired");
    assert!(fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    let partial = controller.care_unavailable_view("fixed app-data Stores temporarily cannot open".into()).unwrap();
    assert_eq!(partial.owner.unwrap().id, owner.id);
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(fixture.data.path().join("caretaker.lock")).unwrap();
    lock.try_lock_exclusive().unwrap();
    assert!(controller.stop_care_owner(&owner.id).await.is_err());
    assert_eq!(controller.care_view(&fixture.stores).unwrap().owner.unwrap().id, owner.id);
    drop(lock);
    tokio::time::timeout(Duration::from_secs(15), controller.stop_care_owner(&owner.id)).await.unwrap().unwrap();
    assert!(controller.care_view(&fixture.stores).unwrap().owner.is_none());
    assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    assert_eq!(std::fs::read(account_path).unwrap(), b"unreadable-account-document");
}

#[tokio::test]
async fn desktop_care_stop_saved_intent_preserves_real_pending_across_reopen_and_never_claims_success() {
    let fixture = Fixture::new(); let controller = controller();
    fixture.profile(|care| { care["daily"]["enabled"] = json!(true); care["daily"]["time"] = json!("00:00"); care["daily"]["catch_up"] = json!(true); });
    let request = &fixture.stores.request;
    request.runtime.set_enabled(None, true).unwrap();
    let runtime = request.runtime.snapshot().unwrap();
    let accounts = request.accounts.snapshot().unwrap(); let settings = request.settings.snapshot().unwrap();
    let plan = runtime.plan_native315(&accounts.accounts, &settings.care, 1_793_621_877).unwrap().unwrap();
    request.runtime.reserve(runtime.revision.as_deref(), &plan).unwrap();
    assert!(request.runtime.snapshot().unwrap().plan_native315(&accounts.accounts, &settings.care, 1_793_621_877 + 86400).unwrap().is_none());
    let before = controller.care_view(&fixture.stores).unwrap();
    assert!(before.pending_id.is_some());
    assert!(controller.start_care(&fixture.stores, fixture.expected(&controller)).is_err());
    assert!(controller.resume_saved_care(&fixture.stores).unwrap().is_none());
    assert_eq!(request.runtime.snapshot().unwrap().revision, before.runtime_revision);
    let pending = before.pending_id.clone(); let rows = before.runtime["roles"].clone();
    controller.stop_care(&fixture.stores, StopRequest::StoredIntent { runtime_revision: before.runtime_revision }).await.unwrap();
    let reopened = Stores::new(request.accounts.clone(), request.settings.clone(), fixture.data.path().to_owned()).unwrap();
    let after = controller.care_view(&reopened).unwrap();
    assert!(after.runtime_enabled == Some(false) && after.owner.is_none());
    assert_eq!(after.pending_id, pending); assert_eq!(after.runtime["roles"], rows);
}

#[tokio::test]
async fn desktop_care_shutdown_reopens_saved_intent_once_and_explicit_stop_disables() {
    let fixture = Fixture::new();
    let original = controller();
    let files = fixture.files();
    let id = original.start_care(&fixture.stores, fixture.expected(&original)).unwrap();
    let before = fixture.stores.request.runtime.snapshot().unwrap().revision;
    assert_eq!(original.care_view(&fixture.stores).unwrap().owner.unwrap().id, id);

    let competing = controller();
    let reopened = Stores::new(
        crate::accounts::Store::new(fixture.data.path().join("accounts.json")),
        crate::settings::Store::new(fixture.data.path().join("settings.protected")),
        fixture.data.path().to_owned(),
    ).unwrap();
    assert!(competing.resume_saved_care(&reopened).is_err());
    assert!(competing.start_care(&reopened, fixture.expected(&competing)).is_err());
    assert!(competing.stop_care(&reopened, StopRequest::StoredIntent {
        runtime_revision: before.clone(),
    }).await.is_err());
    assert!(competing.care_view(&reopened).unwrap().owner.is_none());
    assert_eq!(reopened.request.runtime.snapshot().unwrap().revision, before);

    tokio::time::timeout(Duration::from_secs(15), original.shutdown()).await.unwrap().unwrap();
    let view = original.care_view(&fixture.stores).unwrap();
    assert!(view.owner.is_none());
    assert_eq!(view.runtime_enabled, Some(true));
    assert_eq!(view.runtime_revision, before);
    assert!(original.resume_saved_care(&fixture.stores).is_err());
    let batch = original.snapshot().await;
    assert!(!batch.active && !batch.holds_sessions);

    let next = competing;
    let resumed = next.resume_saved_care(&reopened).unwrap().unwrap();
    assert_ne!(resumed, id);
    assert_eq!(next.care_view(&reopened).unwrap().owner.unwrap().id, resumed);
    assert!(next.resume_saved_care(&reopened).unwrap().is_none());
    assert_eq!(reopened.request.runtime.snapshot().unwrap().revision, before);
    stopped(&next, &reopened, resumed).await;
    assert!(controller().resume_saved_care(&reopened).unwrap().is_none());
    for (path, bytes) in files {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

#[tokio::test]
async fn desktop_care_explicit_stop_wins_when_exit_is_already_requested() {
    let fixture = Fixture::new();
    let original = controller();
    let id = original.start_care(&fixture.stores, fixture.expected(&original)).unwrap();
    original.begin_shutdown();
    stopped(&original, &fixture.stores, id).await;
    tokio::time::timeout(Duration::from_secs(15), original.shutdown()).await.unwrap().unwrap();
    assert!(!fixture.stores.request.runtime.snapshot().unwrap().is_enabled());
    assert!(controller().resume_saved_care(&fixture.stores).unwrap().is_none());
}

#[test]
fn desktop_care_ipc_inputs_reject_plan_path_result_and_generic_enabled_authority() {
    for key in ["plan", "path", "password", "completion", "enabled"] {
        let mut input = json!({"accountRevision":null,"settingsRevision":null,"runtimeRevision":null});
        input[key] = json!(true);
        assert!(serde_json::from_value::<StartRequest>(input).is_err(), "{key}");
    }
    assert!(serde_json::from_value::<StopRequest>(json!({"target":"owner","id":"x","runtimeRevision":"other"})).is_err());
    assert!(serde_json::from_value::<StopRequest>(json!({"target":"storedIntent","runtimeRevision":null,"enabled":true})).is_err());
}

#[tokio::test]
async fn desktop_care_start_stop_preserves_unrelated_role_history_and_unknown_fields() {
    let fixture = Fixture::new(); let controller = controller(); let identity = "f".repeat(64);
    let row = json!({"maintenance_state":"blocked","daily_day":"2026-11-12","old_transaction_note":{"state":"unresolved","zero":0,"enabled":false}});
    let mut roles = serde_json::Map::new(); roles.insert(identity.clone(), row.clone());
    let document = json!({"schema":1,"state":{"schema":1,"enabled":false,"roles":roles},"pending":null});
    let encoded = crate::credentials::protect(&serde_json::to_vec(&document).unwrap()).unwrap();
    std::fs::write(fixture.data.path().join("caretaker.protected"), &encoded).unwrap();
    let view = controller.care_view(&fixture.stores).unwrap(); assert_eq!(view.runtime["roles"][&identity], row);
    let id = controller.start_care(&fixture.stores, fixture.expected(&controller)).unwrap();
    stopped(&controller, &fixture.stores, id).await;
    assert_eq!(controller.care_view(&fixture.stores).unwrap().runtime["roles"][&identity], row);
    assert_eq!(std::fs::read(fixture.data.path().join("caretaker.protected")).unwrap(), encoded.as_bytes());
    let serialized = serde_json::to_string(&controller.care_view(&fixture.stores).unwrap()).unwrap();
    assert!(!serialized.contains("care-desktop-private-password")); assert!(!serialized.contains("dpapi-user-v1"));
}

#[tokio::test]
async fn desktop_care_manual_session_waits_on_original_controller_and_timer_stop_cannot_close_it() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Manual(Arc<AtomicUsize>);
    impl Driver for Manual {
        fn connect(self: Arc<Self>, account: LoginAccount, _cancel: CancellationToken) -> Operation<LoginSnapshot> {
            Box::pin(async move {
                let binding = account.binding.unwrap();
                Ok(LoginSnapshot { connected:true, phase:"idle".into(), generation:7,
                    selected:Some(Role {rid:binding.rid,server_id:binding.server_id,name:binding.name,level:1}), ..LoginSnapshot::default() })
            })
        }
        fn run(self: Arc<Self>, _state: LoginSnapshot, _keys: Vec<String>, _admission: ExecutionAdmission, _cancel: CancellationToken) -> Operation<Batch> {
            Box::pin(async { Err("No task runs in this retained manual-session definition".into()) })
        }
        fn disconnect(self: Arc<Self>) -> Operation<()> { Box::pin(async move { self.0.fetch_add(1,Ordering::SeqCst); Ok(()) }) }
        fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> { Box::pin(async { Ok(LoginSnapshot::default()) }) }
        fn cancel(&self) {}
    }
    let fixture = Fixture::new(); let closes = Arc::new(AtomicUsize::new(0)); let count = closes.clone();
    let controller = Controller::with_factory(Arc::new(move || Ok(Arc::new(Manual(count.clone())))));
    let source = &fixture.stores.request;
    let saved = source.accounts.snapshot().unwrap(); let settings = source.settings.snapshot().unwrap();
    let manual = controller.start(Request {
        accounts:source.accounts.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap(),
        mode:Mode::LoginOnly, concurrency:1, keys:vec![],
        admission:ExecutionAdmission::load(&source.settings,settings.revision.as_deref(),&source.reward_journal).unwrap(),
    }).unwrap();
    tokio::time::timeout(Duration::from_secs(15),async { while controller.snapshot().await.active { tokio::time::sleep(Duration::from_millis(5)).await; } }).await.unwrap();
    let id = controller.start_care(&fixture.stores,fixture.expected(&controller)).unwrap();
    tokio::time::timeout(Duration::from_secs(15),async { while controller.care_view(&fixture.stores).unwrap().owner.unwrap().phase!="waitingForOwner" { tokio::time::sleep(Duration::from_millis(5)).await; } }).await.unwrap();
    stopped(&controller,&fixture.stores,id).await; assert_eq!(closes.load(Ordering::SeqCst),0);
    assert_eq!(controller.state.lock().unwrap().drivers.len(),1); controller.disconnect_all(&manual).await.unwrap(); assert_eq!(closes.load(Ordering::SeqCst),1);
}
