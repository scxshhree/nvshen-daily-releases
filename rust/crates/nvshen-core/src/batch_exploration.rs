//! Exploration shares the existing bounded controller, role leases and stop/cleanup lifecycle.
use super::*;
use crate::care::{planner::Plan, runtime_store::{Store, Reservation, exploration::{ExplorationExecution, ExplorationRole}}};

pub(super) struct Exploration {
    store: Store, reservation: Reservation, execution: ExplorationExecution,
    roles: Vec<Arc<ExplorationRole>>, kind: String, commit: Mutex<()>,
}
impl Exploration {
    pub(super) fn stop(&self) -> Result<(), String> {
        let _commit = self.commit.lock().map_err(|_| "探索收尾状态不可用")?;
        let state = self.store.snapshot()?;
        if state.is_enabled() { self.store.set_enabled(state.revision.as_deref(), false)?; }
        Ok(())
    }
    pub(super) fn finish(&self) -> Result<(), String> {
        let _commit = self.commit.lock().map_err(|_| "探索收尾状态不可用")?;
        for owner in &self.roles { owner.finish_before_actor(false)?; }
        self.execution.settle(&self.reservation).map(|_| ())
    }
}
impl Controller {
    pub(super) fn start_exploration_owned(&self, mut request: Request, store: Store, plan: &Plan,
        owner: &str, clock: &crate::login::service::SchedulerTime) -> Result<String, String> {
        if request.mode != Mode::LoginOnly || !request.keys.is_empty() { return Err("探索托管不能夹带手动任务".into()); }
        request.validate()?;
        let scheduler_kind=plan.exploration_kind()?.to_owned();let kind=if scheduler_kind=="gem"{"gemrealm".to_owned()}else{scheduler_kind};
        let catalogue = crate::plan(std::slice::from_ref(&kind))?;
        if !catalogue.runnable { return Err(catalogue.reason.into()); }
        plan.exploration_accounts(&request.accounts.iter().map(|(summary, _)| summary.clone()).collect::<Vec<_>>())?;
        let mut selected = Vec::with_capacity(request.accounts.len());
        for (summary, account) in request.accounts.iter() {
            let binding = account.binding.as_ref().ok_or("探索所选角色缺失")?;
            let role = crate::login::gateway::Role { rid: binding.rid, server_id: binding.server_id.clone(), name: binding.name.clone(), level: 0 };
            let guard = request.accounts.guard_for(&summary.id).map_err(|error| error.to_string())?.ok_or("探索原账号拥有者缺失")?;
            request.admission.exploration_preflight(plan, &guard, &account.account, account.channel.id(), &role)?;
            selected.push((guard, account.account.to_string(), account.channel.id().to_owned(), role));
        }
        let mut state = self.state.lock().map_err(|_| "探索批次状态不可用")?;
        if self.power_is_paused() || state.closing || state.snapshot.active || !state.drivers.is_empty() || state.care_work.is_some()
            || state.caretaker_turn.as_ref().is_none_or(|turn| turn.owner != owner || turn.probe.is_some() || turn.run_id.is_some())
            || state.caretaker.as_ref().is_none_or(|work| work.id() != owner || work.is_cancelled()) {
            return Err("原托管连接或批次尚未收尾".into());
        }
        request.accounts.recheck().map_err(|error| error.to_string())?;
        let mut drivers = Vec::with_capacity(request.accounts.len());
        for _ in request.accounts.iter() {
            let driver = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.factory)()))
                .map_err(|_| "探索执行器创建异常")??;
            state.caretaker_turn.as_mut().expect("checked original caretaker turn").unpublished.push(driver.clone());
            drivers.push(driver);
        }
        let check = || {
            clock.fresh_seconds()?;
            for (guard, account, channel, role) in &selected {
                request.admission.exploration_preflight(plan, guard, account, channel, role)?;
            }
            Ok(())
        };
        let snapshot = store.snapshot()?;
        let reservation = store.reserve_selected_guarded(snapshot.revision.as_deref(), plan, &request.accounts, &check)?;
        let execution = store.bind_exploration(&reservation, plan, &request.admission, &request.accounts, clock)?;
        let roles = selected.into_iter().map(|(guard, account, channel, role)| execution.select(guard, &account, &channel, &role)).collect::<Result<Vec<_>, _>>()?;
        let work = Arc::new(Exploration { store, reservation, execution, roles, kind: kind.clone(), commit: Mutex::new(()) });
        let id = uuid::Uuid::new_v4().to_string();
        state.snapshot = Snapshot { run_id: Some(id.clone()), mode: Some(Mode::Tasks), active: true, holds_sessions: true,
            concurrency: request.concurrency, keys: vec![kind.clone()], rows: request.accounts.iter().map(|(summary, account)| Row {
                id: summary.id.clone(), account: summary.account.clone(), channel: summary.channel, role: account.binding.clone().unwrap(),
                status: Status::Queued, phase: "idle".into(), connected: false, detail: "等待原生探索".into(),
                results: vec![], steps: vec![], remaining: vec![kind.clone()], history_id: None, history_error: None, resources_queried: 0,
            }).collect(), ..Snapshot::default() };
        state.cancel = CancellationToken::new();state.preserve_care_intent=false; state.completion = Some((id.clone(), tokio::sync::watch::channel(false).0));
        state.drivers = drivers.clone(); state.care_work = Some(CareWork::Exploration(work.clone()));
        let turn = state.caretaker_turn.as_mut().expect("checked original caretaker turn");
        turn.run_id = Some(id.clone()); turn.unpublished.clear();
        request.mode = Mode::Tasks; request.keys = vec![kind];
        let cancel = state.cancel.clone(); let this = self.clone(); let run_id = id.clone();
        tokio::spawn(async move { this.dispatch(run_id, request, drivers, cancel, Some(CareWork::Exploration(work))).await; });
        Ok(id)
    }
    pub(super) async fn execute_exploration_one(&self, run_id: &str, index: usize, driver: Arc<dyn Driver>,
        account: SelectedLogin, admission: ExecutionAdmission, cancel: CancellationToken, work: Arc<Exploration>) -> Result<(), String> {
        let owner = work.roles.get(index).ok_or("原探索角色拥有者缺失")?.clone();
        let admission = admission.with_exploration(owner.clone())?;
        self.execute_one(run_id, index, driver, account, Mode::Tasks, vec![work.kind.clone()], admission, cancel).await?;
        // A driver/mock returning display rows never produces a native completion.
        owner.finish_before_actor(false)
    }
}
