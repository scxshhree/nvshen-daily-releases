//! Internal native DAILY/maintenance timer. Each turn closes its own probe and batch.
use super::*;
use crate::{
    care::{planner::validate_daily_maintenance190, runtime_store},
    economic_callers::dispatch_plan::read_admission::AllRolesReadPreflight,
    login::{gateway::Role, service::SchedulerTime},
};
use std::{
    fs::File,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::sync::watch;

const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub(crate) struct CaretakerRequest {
    pub(crate) accounts: crate::accounts::Store,
    pub(crate) settings: crate::settings::Store,
    pub(crate) runtime: runtime_store::Store,
    pub(crate) reward_journal: PathBuf,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaretakerSnapshot {
    pub(crate) id: String,
    pub(crate) phase: String,
    pub(crate) stopping: bool,
    pub(crate) completed_rounds: u64,
    pub(crate) last_run_id: Option<String>,
    pub(crate) next_at: Option<i64>,
    pub(crate) error: Option<String>,
}

pub(super) struct Coordinator {
    id: String,
    request: CaretakerRequest,
    owner_lock: Mutex<Option<Arc<File>>>,
    cancel: CancellationToken,
    keep_enabled_on_exit: AtomicBool,
    turn_cancel: Mutex<CancellationToken>,
    returned: watch::Sender<bool>,
    stop_commit: tokio::sync::Mutex<()>,
    snapshot: Mutex<CaretakerSnapshot>,
}
impl Coordinator {
    pub(super) fn retain_read_owner(&self, journal: &std::path::Path) -> Result<Arc<File>, String> {
        if self.request.reward_journal != journal || self.is_cancelled() {
            return Err("托管资料或运行拥有者已变化，未开始核查".into());
        }
        self.owner_lock.lock().map_err(|_| "周期托管所有权不可用")?
            .clone().ok_or_else(|| "托管所有权已释放，未开始核查".into())
    }
    pub(super) fn id(&self) -> &str {
        &self.id
    }
    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
    fn cancel_turn(&self){if let Ok(token)=self.turn_cancel.lock(){token.cancel();}}
    fn work_cancel(&self)->Result<CancellationToken,String>{self.turn_cancel.lock().map(|token|token.clone()).map_err(|_|"托管电源取消令牌不可用".into())}
    fn cancel(&self) {
        self.cancel.cancel();
        self.cancel_turn();
        self.update(|snapshot| snapshot.stopping = true);
    }
    pub(super) fn request_stop(&self) {
        self.keep_enabled_on_exit.store(false, Ordering::SeqCst);
        self.cancel();
    }
    pub(super) fn begin_exit(&self) {
        if !self.is_cancelled() {
            self.keep_enabled_on_exit.store(true, Ordering::SeqCst);
        }
        self.cancel();
    }
    pub(super) fn keeps_enabled_on_exit(&self) -> bool {
        self.keep_enabled_on_exit.load(Ordering::SeqCst)
    }
    fn update(&self, apply: impl FnOnce(&mut CaretakerSnapshot)) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            apply(&mut snapshot);
        }
    }
    fn phase(&self, phase: &str, error: Option<&str>) {
        self.update(|snapshot| {
            snapshot.phase = phase.into();
            snapshot.error = error.map(str::to_owned);
        });
    }
}

pub(super) struct Turn {
    pub(super) owner: String,
    pub(super) probe: Option<Arc<dyn Driver>>,
    pub(super) run_id: Option<String>,
    pub(super) unpublished: Vec<Arc<dyn Driver>>,
}

struct Sources {
    accounts: crate::accounts::Snapshot,
    settings_revision: Option<String>,
    care: serde_json::Value,
    admission: ExecutionAdmission,
}
impl CaretakerRequest {
    fn sources(&self) -> Result<Sources, String> {
        let accounts = self
            .accounts
            .snapshot()
            .map_err(|_| "周期托管账号库不可用")?;
        let settings = self.settings.snapshot().map_err(|_| "周期托管设置不可用")?;
        validate_daily_maintenance190(&accounts.accounts, &settings.care)?;
        if accounts
            .accounts
            .iter()
            .any(|account| account.enabled && !account.has_password)
        {
            return Err("周期托管所选账号缺少已保存登录资料".into());
        }
        let admission = ExecutionAdmission::load(
            &self.settings,
            settings.revision.as_deref(),
            &self.reward_journal,
        )
        .map_err(|_| "周期托管原设置或记录核验未通过")?;
        Ok(Sources {
            accounts,
            settings_revision: settings.revision,
            care: settings.care,
            admission,
        })
    }
}
impl Sources {
    fn recheck(&self, request: &CaretakerRequest) -> Result<(), String> {
        if request
            .accounts
            .snapshot()
            .map_err(|_| "周期托管账号库不可用")?
            .revision
            != self.accounts.revision
            || request
                .settings
                .snapshot()
                .map_err(|_| "周期托管设置不可用")?
                .revision
                != self.settings_revision
        {
            return Err("周期托管原账号或设置已变化，等待下一轮重新读取".into());
        }
        Ok(())
    }
    fn preflight(&self) -> Result<AllRolesReadPreflight, String> {
        let roles = self
            .accounts
            .accounts
            .iter()
            .filter(|row| row.enabled)
            .map(|row| {
                let binding = row.primary_role.as_ref().ok_or("周期托管角色未绑定")?;
                Ok((
                    row.account.clone(),
                    row.channel.id().to_owned(),
                    Role {
                        rid: binding.rid,
                        server_id: binding.server_id.clone(),
                        name: binding.name.clone(),
                        level: 0,
                    },
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.admission
            .preflight_all_dispatch_reads(&roles, crate::dispatch_plan::Entry::Maintenance)
    }
}

impl Controller {
    #[cfg(all(test, windows))]
    pub(crate) fn caretaker32_connected_fixture(services: Vec<LoginService>) -> Self {
        struct Connected(Arc<NativeDriver>);
        impl Driver for Connected {
            fn connect(
                self: Arc<Self>,
                _account: LoginAccount,
                _cancel: CancellationToken,
            ) -> Operation<LoginSnapshot> {
                Box::pin(async { Err("Native caretaker fixture requires selected account".into()) })
            }
            fn connect_selected(
                self: Arc<Self>,
                selected: SelectedLogin,
                cancel: CancellationToken,
            ) -> Operation<LoginSnapshot> {
                Box::pin(async move {
                    if cancel.is_cancelled() {
                        return Err("Native caretaker fixture is stopped".into());
                    }
                    self.0 .0.caretaker32_connect_fixture(selected).await
                })
            }
            fn run(self:Arc<Self>,state:LoginSnapshot,keys:Vec<String>,admission:ExecutionAdmission,cancel:CancellationToken)->Operation<Batch>{self.0.clone().run(state,keys,admission,cancel)}
            fn scheduler_time(
                self: Arc<Self>,
                state: LoginSnapshot,
                admission: ExecutionAdmission,
                prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
                cancel: CancellationToken,
            ) -> Operation<SchedulerTime> {
                self.0
                    .clone()
                    .scheduler_time(state, admission, prepared, cancel)
            }
            fn run_daily_complete_v8(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,key:String,cancel:CancellationToken)->Operation<crate::login::service::CompleteDailyStepRun>{self.0.clone().run_daily_complete_v8(state,admission,owner,key,cancel)}
            fn run_maintenance(
                self: Arc<Self>,
                state: LoginSnapshot,
                admission: ExecutionAdmission,
                prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
                cancel: CancellationToken,
            ) -> Operation<crate::login::service::DispatchRun> {
                self.0
                    .clone()
                    .run_maintenance(state, admission, prepared, cancel)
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
        let pool = Mutex::new(
            services
                .into_iter()
                .map(|service| {
                    Arc::new(Connected(Arc::new(NativeDriver(service)))) as Arc<dyn Driver>
                })
                .collect::<VecDeque<_>>(),
        );
        Self::with_factory(Arc::new(move || {
            pool.lock()
                .map_err(|_| "Native caretaker fixture pool unavailable")?
                .pop_front()
                .ok_or_else(|| "Native caretaker fixture pool exhausted".into())
        }))
    }

    pub(crate) fn caretaker_snapshot(&self) -> Option<CaretakerSnapshot> {
        let coordinator = self.state.lock().ok()?.caretaker.clone()?;
        let snapshot = coordinator.snapshot.lock().ok()?.clone();
        Some(snapshot)
    }

    fn acquire_caretaker_turn(&self, coordinator: &Coordinator) -> Result<bool, String> {
        let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
        if state.closing
            || coordinator.is_cancelled()
            || state
                .caretaker
                .as_ref()
                .is_none_or(|owner| owner.id != coordinator.id)
        {
            return Err("周期托管已停止".into());
        }
        if self.power_is_paused(){return Ok(false);}
        if state.snapshot.active
            || !state.drivers.is_empty()
            || state.care_work.is_some()
            || state.caretaker_turn.is_some()
            || state.snapshot.cleanup_error.is_some()
            || state.snapshot.caretaker_error.is_some()
        {
            return Ok(false);
        }
        *coordinator.turn_cancel.lock().map_err(|_|"托管电源取消令牌不可用")?=CancellationToken::new();
        state.caretaker_turn = Some(Turn {
            owner: coordinator.id.clone(),
            probe: None,
            run_id: None,
            unpublished: vec![],
        });
        Ok(true)
    }

    fn release_empty_caretaker_turn(&self, id: &str) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
        match &state.caretaker_turn {
            Some(turn)
                if turn.owner == id
                    && turn.probe.is_none()
                    && turn.run_id.is_none()
                    && turn.unpublished.is_empty() =>
            {
                state.caretaker_turn = None;
                Ok(())
            }
            None => Ok(()),
            _ => Err("周期托管原连接或批次尚未收尾".into()),
        }
    }

    async fn close_caretaker_probe(&self, id: &str) -> Result<(), String> {
        loop {
            let driver = {
                let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
                match &state.caretaker_turn {
                    Some(turn) if turn.owner == id => turn.unpublished.first().cloned(),
                    None => None,
                    _ => return Err("周期托管原执行器所有权已变化".into()),
                }
            };
            let Some(driver) = driver else {
                break;
            };
            guarded_disconnect(driver.clone())
                .await
                .map_err(|_| "周期托管原未发布执行器断开未完成")?;
            let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            let turn = state
                .caretaker_turn
                .as_mut()
                .ok_or("周期托管原执行器所有权缺失")?;
            if turn.owner != id
                || turn
                    .unpublished
                    .first()
                    .is_none_or(|held| !Arc::ptr_eq(held, &driver))
            {
                return Err("周期托管原执行器所有权已变化".into());
            }
            turn.unpublished.remove(0);
        }
        let probe = {
            let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            match &state.caretaker_turn {
                Some(turn) if turn.owner == id => turn.probe.clone(),
                None => return Ok(()),
                _ => return Err("周期托管连接所有权已变化".into()),
            }
        };
        if let Some(probe) = probe {
            guarded_disconnect(probe.clone())
                .await
                .map_err(|_| "周期托管原校时连接断开未完成")?;
            let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            let turn = state
                .caretaker_turn
                .as_mut()
                .ok_or("周期托管原连接所有权缺失")?;
            if turn.owner != id
                || turn
                    .probe
                    .as_ref()
                    .is_none_or(|held| !Arc::ptr_eq(held, &probe))
            {
                return Err("周期托管连接所有权已变化".into());
            }
            turn.probe = None;
        }
        Ok(())
    }

    async fn wait_caretaker_batch(
        &self,
        coordinator: &Coordinator,
        run_id: &str,
    ) -> Result<(), String> {
        let mut returned = {
            let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            let (id, returned) = state.completion.as_ref().ok_or("周期托管原批次通知缺失")?;
            if id != run_id {
                return Err("周期托管原批次通知已变化".into());
            }
            returned.subscribe()
        };
        let mut stopping = false;
        while !*returned.borrow_and_update() {
            tokio::select! {
                changed = returned.changed() => {
                    changed.map_err(|_| "周期托管原批次通知中断")?;
                }
                _ = coordinator.cancel.cancelled(), if !stopping => {
                    stopping = true;
                    // Normal exit already cancelled the batch without disabling the plan.
                    if !coordinator.keeps_enabled_on_exit() {
                        let _ = self.stop(run_id);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) async fn cleanup_caretaker_turn(&self, coordinator: &Coordinator) -> Result<(), String> {
        self.close_caretaker_probe(&coordinator.id).await?;
        let run_id = {
            let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            match &state.caretaker_turn {
                Some(turn) if turn.owner == coordinator.id => turn.run_id.clone(),
                None => return Ok(()),
                _ => return Err("周期托管原批次所有权已变化".into()),
            }
        };
        if let Some(run_id) = run_id {
            self.wait_caretaker_batch(coordinator, &run_id).await?;
            let retry = {
                let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
                if state.snapshot.run_id.as_deref() != Some(&run_id) || state.snapshot.active {
                    return Err("周期托管原批次尚未返回".into());
                }
                !state.drivers.is_empty()
                    || state.care_work.is_some()
                    || state.snapshot.cleanup_error.is_some()
                    || state.snapshot.caretaker_error.is_some()
            };
            if retry {
                self.disconnect_all(&run_id)
                    .await
                    .map_err(|_| "周期托管原批次断开或结算未完成")?;
            }
            let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            if state.snapshot.run_id.as_deref() != Some(&run_id)
                || state.snapshot.active
                || !state.drivers.is_empty()
                || state.care_work.is_some()
                || state.snapshot.cleanup_error.is_some()
                || state.snapshot.caretaker_error.is_some()
            {
                return Err("周期托管原批次收尾未确认".into());
            }
            let turn = state
                .caretaker_turn
                .as_mut()
                .ok_or("周期托管原批次所有权缺失")?;
            if turn.owner != coordinator.id || turn.run_id.as_deref() != Some(&run_id) {
                return Err("周期托管原批次所有权已变化".into());
            }
            turn.run_id = None;
            coordinator.update(|snapshot| {
                snapshot.completed_rounds = snapshot.completed_rounds.saturating_add(1);
            });
        }
        self.release_empty_caretaker_turn(&coordinator.id)
    }

    async fn caretaker_tick(
        &self,
        coordinator: &Coordinator,
        anchor: &mut Option<SchedulerTime>,
    ) -> Result<Duration, String> {
        let runtime = coordinator
            .request
            .runtime
            .snapshot()
            .map_err(|_| "周期托管运行记录不可用")?;
        if !runtime.is_enabled() || runtime.has_pending() {
            return Ok(RETRY);
        }
        let mut sources = coordinator.request.sources()?;
        let next_at = runtime.scheduler_wake190(&sources.accounts.accounts, &sources.care)?;
        coordinator.update(|snapshot| snapshot.next_at = next_at);
        let Some(next_at) = next_at else {
            return Ok(RETRY);
        };
        if let Some(clock) = anchor {
            if let Ok(now) = clock.estimated_seconds() {
                if next_at > now {
                    return Ok(Duration::from_secs((next_at - now).clamp(1, 60) as u64));
                }
            }
        }
        let all = sources
            .preflight()
            .map_err(|_| "周期托管完整角色预检未通过")?;
        sources.recheck(&coordinator.request)?;
        all.public_preflight().map_err(|_| "周期托管原记录已变化")?;
        if coordinator.is_cancelled() || self.power_is_paused() {
            return Err("周期托管已停止".into());
        }
        let ids=sources.accounts.accounts.iter().filter(|row|row.enabled).map(|row|row.id.clone()).collect::<Vec<_>>();
        let selected=coordinator.request.accounts.select_batch(sources.accounts.revision.as_deref(),&ids).map_err(|e|e.to_string())?;
        sources.admission=sources.admission.prepare_caretaker_probe_source(&selected,&sources.care,coordinator.work_cancel()?)?;
        sources.recheck(&coordinator.request)?;all.public_preflight().map_err(|_|"周期托管原记录已变化")?;
        let probe_id = sources
            .accounts
            .accounts
            .iter()
            .find(|account| account.enabled)
            .ok_or("周期托管没有已启用账号")?
            .id
            .clone();
        let selection = coordinator
            .request
            .accounts
            .select_batch(
                sources.accounts.revision.as_deref(),
                std::slice::from_ref(&probe_id),
            )
            .map_err(|_| "周期托管原账号选择已变化")?;
        let (summary, account) = selection.into_iter().next().ok_or("周期托管校时账号缺失")?;
        let binding = summary
            .primary_role
            .as_ref()
            .ok_or("周期托管校时角色未绑定")?;
        let role = Role {
            rid: binding.rid,
            server_id: binding.server_id.clone(),
            name: binding.name.clone(),
            level: 0,
        };
        let prepared = all
            .selected(
                &sources.admission,
                &summary.account,
                summary.channel.id(),
                &role,
            )
            .and_then(|prepared| prepared.bind_account_guard(account.guard().cloned()))
            .map_err(|_| "周期托管原角色选择未通过")?;
        let probe = {
            let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            let turn = state
                .caretaker_turn
                .as_mut()
                .filter(|turn| {
                    turn.owner == coordinator.id && turn.probe.is_none() && turn.run_id.is_none()
                })
                .ok_or("周期托管原校时所有权缺失")?;
            if coordinator.is_cancelled() || self.power_is_paused() {
                return Err("周期托管已停止".into());
            }
            let probe = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.factory)()))
                .map_err(|_| "周期托管校时执行器创建异常")?
                .map_err(|_| "周期托管校时执行器未创建")?;
            turn.probe = Some(probe.clone());
            sources.recheck(&coordinator.request)?;
            prepared
                .check_new_work()
                .map_err(|_| "周期托管原记录已变化")?;
            probe
        };
        coordinator.phase("observingTime", None);
        let observed = async {
            prepared
                .check_new_work()
                .map_err(|_| "周期托管原记录已变化")?;
            let driver = probe.clone();
            let original = sources.admission.clone();
            let selected = prepared.clone();
            let cancel = coordinator.work_cancel()?;
            let state = tokio::spawn(async move {
                driver
                    .connect_caretaker(account, original, selected, cancel)
                    .await
            })
            .await
            .map_err(|_| "周期托管校时登录异常")?
            .map_err(|_| "周期托管校时登录未完成")?;
            sources.recheck(&coordinator.request)?;
            prepared
                .check_new_work()
                .map_err(|_| "周期托管原记录已变化")?;
            if (coordinator.is_cancelled() || self.power_is_paused())
                || !state.connected
                || state.selected.as_ref().is_none_or(|selected| {
                    selected.rid != role.rid
                        || selected.server_id != role.server_id
                        || selected.name != role.name
                })
            {
                return Err("周期托管校时角色未确认或已停止".into());
            }
            let driver = probe.clone();
            let original = sources.admission.clone();
            let cancel = coordinator.work_cancel()?;
            tokio::spawn(async move {
                driver
                    .scheduler_time(state, original, prepared, cancel)
                    .await
            })
            .await
            .map_err(|_| "周期托管原生时间查询异常")?
            .map_err(|_| "周期托管原生时间未确认".to_owned())
        }
        .await;
        self.close_caretaker_probe(&coordinator.id).await?;
        let clock = observed?;
        sources.recheck(&coordinator.request)?;
        all.public_preflight().map_err(|_| "周期托管原记录已变化")?;
        if coordinator.is_cancelled() || self.power_is_paused() {
            return Err("周期托管已停止".into());
        }
        let now = clock.fresh_seconds()?;
        *anchor = Some(clock.clone());
        let runtime = coordinator
            .request
            .runtime
            .snapshot()
            .map_err(|_| "周期托管运行记录不可用")?;
        let plan = runtime.plan_native_complete_v8(&sources.accounts.accounts,&sources.care,now,&sources.admission.daily_complete_original()?)?;
        let Some(plan) = plan else {
            return Ok(RETRY);
        };
        if !["maintenance","daily","interstellar","labyrinth","gem","goldtouch"].contains(&plan.kind()) {
            return Err("当前内部周期未接入所选托管模块".into());
        }
        let selection = coordinator
            .request
            .accounts
            .select_batch(sources.accounts.revision.as_deref(), &plan.account_ids())
            .map_err(|_| "周期托管原账号选择已变化")?;
        sources.recheck(&coordinator.request)?;
        all.public_preflight().map_err(|_| "周期托管原记录已变化")?;
        clock.fresh_seconds()?;
        sources.admission=sources.admission.prepare_caretaker_source(&selection,&sources.care,coordinator.work_cancel()?)?;
        sources.recheck(&coordinator.request)?;all.public_preflight().map_err(|_|"周期托管原记录已变化")?;
        let request = Request {
            accounts: selection,
            mode: Mode::LoginOnly,
            concurrency: plan.concurrency()?,
            keys: vec![],
            admission: sources.admission,
        };
        let id=if ["interstellar","labyrinth","gem","goldtouch"].contains(&plan.kind()) {
            self.start_exploration_owned(request,coordinator.request.runtime.clone(),&plan,&coordinator.id,&clock)
        } else if plan.kind()=="daily" {
            self.start_daily_owned190(request,coordinator.request.runtime.clone(),&plan,Some((&coordinator.id,&clock)))
        } else {
            self.start_maintenance_owned(request,coordinator.request.runtime.clone(),&plan,Some((&coordinator.id,&clock)))
        }.map_err(|_|"周期托管原预约或批次交接未完成")?;
        coordinator.update(|snapshot| {
            snapshot.phase = "running".into();
            snapshot.last_run_id = Some(id.clone());
        });
        self.wait_caretaker_batch(coordinator, &id).await?;
        self.cleanup_caretaker_turn(coordinator).await?;
        Ok(Duration::from_secs(1))
    }

    async fn caretaker_loop(&self, coordinator: Arc<Coordinator>) {
        let mut anchor = None;
        while !coordinator.is_cancelled() {
            if self.power_is_paused(){
                anchor=None;
                if self.cleanup_caretaker_turn(&coordinator).await.is_err(){coordinator.phase("cleanupRequired",Some("电源暂停原连接或结算尚未完成"));}
                else{coordinator.phase("suspended",None);}
                tokio::select!{_=coordinator.cancel.cancelled()=>{},_=tokio::time::sleep(Duration::from_millis(250))=>{}}
                continue;
            }
            let owned = self.state.lock().ok().is_some_and(|state| {
                state
                    .caretaker_turn
                    .as_ref()
                    .is_some_and(|turn| turn.owner == coordinator.id)
            });
            let delay = if owned {
                match self.cleanup_caretaker_turn(&coordinator).await {
                    Ok(()) => Duration::from_secs(1),
                    Err(_) => {
                        coordinator.phase("cleanupRequired", Some("周期托管原连接或结算尚未完成"));
                        RETRY
                    }
                }
            } else {
                match self.acquire_caretaker_turn(&coordinator) {
                    Ok(true) => {
                        let result = self.caretaker_tick(&coordinator, &mut anchor).await;
                        let released = self.release_empty_caretaker_turn(&coordinator.id);
                        match (result, released) {
                            (Ok(delay), Ok(())) => {
                                coordinator.phase("waiting", None);
                                delay
                            }
                            (Err(error), _) => {
                                coordinator.phase("waiting", Some(&error));
                                RETRY
                            }
                            (_, Err(_)) => {
                                coordinator
                                    .phase("cleanupRequired", Some("周期托管原连接或结算尚未完成"));
                                RETRY
                            }
                        }
                    }
                    Ok(false) => {
                        coordinator.phase("waitingForOwner", None);
                        RETRY
                    }
                    Err(_) => break,
                }
            };
            tokio::select! {
                _ = coordinator.cancel.cancelled() => {},
                _ = self.power_changed.notified() => {},
                _ = tokio::time::sleep_until(tokio::time::Instant::now() + delay) => {},
            }
        }
        if self.finish_caretaker_stop(&coordinator).await.is_err() {
            coordinator.phase(
                "stopRequired",
                Some("周期托管停止保存或原连接收尾未完成，请重试停止"),
            );
        }
        coordinator.returned.send_replace(true);
    }

    async fn finish_caretaker_stop(&self, coordinator: &Coordinator) -> Result<(), String> {
        let _commit = coordinator.stop_commit.lock().await;
        let read_recovery = {
            let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            match &state.caretaker {
                Some(owner) if owner.id == coordinator.id => {}
                None => return Ok(()),
                _ => return Err("周期托管停止所有权已变化".into()),
            }
            if state.snapshot.active && state.snapshot.stopping && state.snapshot.mode == Some(Mode::ReadRecovery) {
                Some(state.completion.as_ref().ok_or("末态核查原批次通知缺失")?.1.subscribe())
            } else {
                None
            }
        };
        if let Some(mut returned) = read_recovery {
            while !*returned.borrow_and_update() {
                returned.changed().await.map_err(|_| "末态核查停止通知中断")?;
            }
        }
        self.cleanup_caretaker_turn(coordinator).await?;
        let mut state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
        if state.caretaker_turn.is_some() {
            return Err("周期托管原连接所有权尚未释放".into());
        }
        if !coordinator.keeps_enabled_on_exit() {
            let runtime = coordinator.request.runtime.snapshot()?;
            if runtime.is_enabled() {
                coordinator
                    .request
                    .runtime
                    .set_enabled(runtime.revision.as_deref(), false)?;
            }
            if coordinator.request.runtime.snapshot()?.is_enabled() {
                return Err("周期托管停止状态未保存".into());
            }
        }
        drop(coordinator.owner_lock.lock().map_err(|_| "周期托管所有权不可用")?.take());
        state.caretaker = None;
        Ok(())
    }

    pub(crate) async fn stop_caretaker(&self, id: &str) -> Result<(), String> {
        let coordinator = {
            let state = self.state.lock().map_err(|_| "周期托管状态不可用")?;
            let coordinator = state
                .caretaker
                .as_ref()
                .filter(|coordinator| coordinator.id == id)
                .ok_or("周期托管已变化，请刷新后重试")?
                .clone();
            coordinator.request_stop();
            if let Some(probe) = state
                .caretaker_turn
                .as_ref()
                .filter(|turn| turn.owner == id)
                .and_then(|turn| turn.probe.as_ref())
            {
                let _ = guarded_cancel(probe);
            }
            coordinator
        };
        self.join_caretaker_stop(coordinator).await
    }

    pub(super) async fn join_caretaker_stop(
        &self,
        coordinator: Arc<Coordinator>,
    ) -> Result<(), String> {
        let mut returned = coordinator.returned.subscribe();
        while !*returned.borrow_and_update() {
            returned
                .changed()
                .await
                .map_err(|_| "周期托管停止通知中断")?;
        }
        // A failed disabled commit retains this same owner for an explicit retry.
        self.finish_caretaker_stop(&coordinator).await
    }
}

#[path = "batch_caretaker_desktop.rs"]
pub mod desktop;

#[cfg(all(test, windows))]
#[path = "batch_caretaker_tests.rs"]
mod tests;

#[path="batch_power_lifecycle.rs"]
mod power_lifecycle;
