//! Test-only setup of a real durable reservation and saved selection; no result fabrication.
use crate::{accounts::{SelectedLogin, Store as AccountStore}, care::runtime_store::{Store, Reservation,
    exploration::{ExplorationExecution, ExplorationRole}}, economic_callers::ExecutionAdmission,
    login::{gateway::Role, service::SchedulerTime}};
use std::{path::Path, sync::Arc};

pub(super) struct Bound {
    pub(super) store: Store,
    reservation: Reservation,
    execution: ExplorationExecution,
    owner: Arc<ExplorationRole>,
    pub(super) selected: Option<SelectedLogin>,
    pub(super) admission: Option<ExecutionAdmission>,
}
impl Bound {
    pub(super) fn new(root: &Path, account_path: &Path, settings: &crate::settings::Store,
        execution: ExecutionAdmission, kind: &str, now: i64) -> Self {
        let accounts = AccountStore::new(account_path.to_path_buf());
        let saved = accounts.snapshot().unwrap();
        let id = saved.accounts[0].id.clone();
        let selection = accounts.select_batch(saved.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selection.guard_for(&id).unwrap().unwrap();
        let summary = &saved.accounts[0]; let binding = summary.primary_role.as_ref().unwrap();
        let role = Role { rid: binding.rid, server_id: binding.server_id.clone(), name: binding.name.clone(), level: 0 };
        let settings = settings.snapshot().unwrap();
        let store = Store::new(root.join("caretaker.protected")).unwrap(); store.set_enabled(None, true).unwrap();
        let runtime = store.snapshot().unwrap();
        let plan = runtime.plan_native315(&saved.accounts, &settings.care, now).unwrap().unwrap(); assert_eq!(plan.kind(), kind);
        let reservation = store.reserve_selected(runtime.revision.as_deref(), &plan, &selection).unwrap();
        let clock = SchedulerTime::for_test(now, tokio::time::Instant::now());
        let bound = store.bind_exploration(&reservation, &plan, &execution, &selection, &clock).unwrap();
        let owner = bound.select(guard, &summary.account, summary.channel.id(), &role).unwrap();
        let admission = execution.with_exploration(owner.clone()).unwrap();
        let (_, selected) = selection.into_iter().next().unwrap();
        Self { store, reservation, execution: bound, owner, selected: Some(selected), admission: Some(admission) }
    }
    pub(super) fn finish(&self) -> crate::care::runtime_store::Snapshot {
        self.owner.finish_before_actor(false).unwrap(); self.execution.settle(&self.reservation).unwrap()
    }
}

pub(super) fn care(kind: &str, rooms: u32) -> serde_json::Value {
    let mut care = crate::care::defaults();
    for kind in ["daily", "gem", "goldtouch"] { care[kind]["enabled"] = serde_json::json!(false); }
    care["dispatch"]["enabled"] = serde_json::json!(false); care["dispatch"]["idle_enabled"] = serde_json::json!(false);
    care["exploration"]["enabled"] = serde_json::json!(true); care["exploration"]["time"] = serde_json::json!("00:00");
    care["exploration"]["interstellar"] = serde_json::json!(kind == "interstellar");
    care["exploration"]["labyrinth"] = serde_json::json!(kind == "labyrinth"); care["exploration"]["max_rooms"] = serde_json::json!(rooms);
    care
}
