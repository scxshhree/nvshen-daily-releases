use super::*;
use crate::{accounts::{Binding, NewAccount}, login::Channel};
const NOW: i64 = 1_794_196_800;
struct Fixture {
    _folder: tempfile::TempDir, settings: crate::settings::Store, accounts: crate::accounts::Store,
    selection: crate::accounts::BatchSelection, execution: ExecutionAdmission, store: Store,
    plan: Plan, reservation: Reservation, bound: ExplorationExecution, role: Role,
}
impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap(); let source = folder.path().join("legacy"); fs::create_dir(&source).unwrap();
        let mut care = crate::care::defaults();
        for kind in ["daily", "gem", "goldtouch"] { care[kind]["enabled"] = json!(false); }
        care["dispatch"]["enabled"] = json!(false); care["dispatch"]["idle_enabled"] = json!(false);
        care["exploration"]["enabled"] = json!(true); care["exploration"]["time"] = json!("01:00");
        fs::write(source.join("unattended_settings.json"), serde_json::to_vec(&care).unwrap()).unwrap();
        fs::write(source.join("task_params.json"), serde_json::to_vec(&json!({"interstellar":{"floors":0,"do_fight":false,"dry_run":true,"future":null},
            "labyrinth":{"advance":false,"max_rooms":1,"dry_run":true},"future":{"zero":0,"false":false}})).unwrap()).unwrap();
        let settings = crate::settings::Store::new(folder.path().join("settings.protected")); settings.import_folder(None, &source).unwrap();
        let accounts = crate::accounts::Store::new(folder.path().join("accounts.protected"));
        let mut row = NewAccount::temporary("exploration-care".into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        let saved = accounts.add(None, row).unwrap(); let id = saved.accounts[0].id.clone();
        let selection = accounts.select_batch(saved.revision.as_deref(), &[id]).unwrap();
        let current = settings.snapshot().unwrap();
        let execution = ExecutionAdmission::load(&settings, current.revision.as_deref(), &folder.path().join("free-rewards-v1.sqlite3")).unwrap();
        let store = Store::new(folder.path().join("caretaker.protected")).unwrap(); store.set_enabled(None, true).unwrap();
        let current_runtime = store.snapshot().unwrap();
        let plan = current_runtime.plan_native315(&saved.accounts, &current.care, NOW).unwrap().unwrap();
        let reservation = store.reserve_selected(current_runtime.revision.as_deref(), &plan, &selection).unwrap();
        let clock = SchedulerTime::for_test(NOW, tokio::time::Instant::now());
        let bound = store.bind_exploration(&reservation, &plan, &execution, &selection, &clock).unwrap();
        Self { _folder: folder, settings, accounts, selection, execution, store, plan, reservation, bound,
            role: Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 0 } }
    }
    fn guard(&self) -> AccountGuard { let id = &self.selection.iter().next().unwrap().0.id; self.selection.guard_for(id).unwrap().unwrap() }
    fn owner(&self) -> Arc<ExplorationRole> { self.bound.select(self.guard(), "exploration-care", "gjx", &self.role).unwrap() }
}

#[test]
fn exploration_runtime_saved_overrides_are_memory_only_and_unstarted_reopen_keeps_retry() {
    let fixture = Fixture::new(); let settings_before = fixture.settings.snapshot().unwrap(); let accounts_before = fixture.accounts.snapshot().unwrap().revision;
    let owner = fixture.owner(); let selected = fixture.execution.with_exploration(owner.clone()).unwrap();
    let options = selected.interstellar_options().unwrap(); assert!(options.writes()); assert_eq!(options.floors, 3); assert_eq!(options.rounds, 240);
    assert_eq!(fixture.settings.snapshot().unwrap().params, settings_before.params); assert_eq!(fixture.settings.snapshot().unwrap().revision, settings_before.revision);
    assert_eq!(fixture.accounts.snapshot().unwrap().revision, accounts_before);
    assert!(selected.caretaker_exploration("labyrinth").is_err());
    owner.finish_before_actor(false).unwrap(); fixture.bound.settle(&fixture.reservation).unwrap();
    let reopened = Store::new(fixture.store.path.clone()).unwrap(); let snapshot = reopened.snapshot().unwrap();
    assert!(!snapshot.has_pending()); let row = &snapshot.ledger.value()["roles"][&owner.identity];
    assert_eq!(row["interstellar_state"], "done"); assert!(row.get("interstellar_day").is_none());
    assert!(row["interstellar_next_at"].as_f64().unwrap() >= (NOW + 3600) as f64);
}

#[test]
fn exploration_runtime_rejects_rebind_reselection_foreign_guard_and_nonce_without_success() {
    let fixture = Fixture::new(); let owner = fixture.owner();
    assert!(fixture.bound.select(fixture.guard(), "exploration-care", "gjx", &fixture.role).is_err());
    let clock = SchedulerTime::for_test(NOW, tokio::time::Instant::now());
    assert!(fixture.store.bind_exploration(&fixture.reservation, &fixture.plan, &fixture.execution, &fixture.selection, &clock).is_err());
    let second = Fixture::new(); assert!(owner.start_actor(&fixture.execution, &second.guard(), "exploration-care", "gjx", &fixture.role, SessionNonce::generate(), NOW).is_err());
    let nonce = SessionNonce::generate(); owner.start_actor(&fixture.execution, &fixture.guard(), "exploration-care", "gjx", &fixture.role, nonce, NOW).unwrap();
    assert!(owner.read_current(SessionNonce::generate()).is_err()); assert!(owner.report_actor_failure(SessionNonce::generate()).is_err());
    assert!(fixture.bound.settle(&fixture.reservation).is_err());
    owner.report_actor_failure(nonce).unwrap(); fixture.bound.settle(&fixture.reservation).unwrap();
    let current = fixture.store.snapshot().unwrap(); let row = &current.ledger.value()["roles"][&owner.identity];
    assert_eq!(row["interstellar_state"], "blocked"); assert!(row.get("interstellar_day").is_none());
}

#[test]
fn exploration_runtime_stop_preserves_started_pending_and_unknown_can_settle_after_stop() {
    let fixture = Fixture::new(); let owner = fixture.owner(); let nonce = SessionNonce::generate();
    owner.start_actor(&fixture.execution, &fixture.guard(), "exploration-care", "gjx", &fixture.role, nonce, NOW).unwrap();
    let current = fixture.store.snapshot().unwrap(); fixture.store.set_enabled(current.revision.as_deref(), false).unwrap();
    assert!(owner.read_current(nonce).is_err()); owner.read_original(nonce).unwrap();
    owner.finish_before_actor(false).unwrap(); assert!(fixture.bound.settle(&fixture.reservation).is_err());
    let reopened = Store::new(fixture.store.path.clone()).unwrap(); let pending = reopened.snapshot().unwrap();
    assert!(!pending.is_enabled()); assert!(pending.has_pending());
    owner.report_actor_failure(nonce).unwrap(); fixture.bound.settle(&fixture.reservation).unwrap();
    let snapshot = reopened.snapshot().unwrap(); assert!(!snapshot.is_enabled()); assert!(!snapshot.has_pending());
    let row = &snapshot.ledger.value()["roles"][&owner.identity]; assert_eq!(row["interstellar_state"], "blocked");
    let snapshot = reopened.set_enabled(snapshot.revision.as_deref(), true).unwrap();
    let accounts = fixture.accounts.snapshot().unwrap(); let settings = fixture.settings.snapshot().unwrap();
    assert_eq!(snapshot.plan_native315(&accounts.accounts, &settings.care, NOW + 86400).unwrap().unwrap().kind(), "labyrinth");
}

#[test]
fn exploration_runtime_explicit_unsent_service_return_retries_but_pending_preflight_blocks() {
    for pending in [false, true] {
        let fixture = Fixture::new(); let owner = fixture.owner(); let nonce = SessionNonce::generate();
        owner.start_actor(&fixture.execution, &fixture.guard(), "exploration-care", "gjx", &fixture.role, nonce, NOW).unwrap();
        owner.finish_service_failure(nonce, pending).unwrap(); fixture.bound.settle(&fixture.reservation).unwrap();
        let state = fixture.store.snapshot().unwrap(); let row = &state.ledger.value()["roles"][&owner.identity];
        assert_eq!(row["interstellar_state"], if pending { "blocked" } else { "done" }); assert!(row.get("interstellar_day").is_none());
    }
    let fixture = Fixture::new(); let owner = fixture.owner(); owner.finish_before_actor(true).unwrap();
    fixture.bound.settle(&fixture.reservation).unwrap();
    assert_eq!(fixture.store.snapshot().unwrap().ledger.value()["roles"][&owner.identity]["interstellar_state"], "blocked");
}
