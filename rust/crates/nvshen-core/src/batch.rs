//! Bounded account concurrency; each role owns its own serialized LoginService.
use crate::{
    accounts::{BatchSelection, Binding, LoginAccount, SelectedLogin},
    free_rewards::{Kind, ObservationState},
    history::{ManualDailyHistoryStep, Outcome, Record},
    login::service::{LoginService, Snapshot as LoginSnapshot},
    tasks::{Batch, ExecutionAdmission},
};
use serde::{Deserialize, Serialize};
#[cfg(all(test,windows))]
#[path="batch_recruit180_fixture.rs"]
mod recruit180_fixture;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
#[cfg(test)]
use crate::accounts::Summary;
#[cfg(all(test, windows))]
#[path = "batch_stonedun_public42_tests.rs"]
mod stonedun_invocation13;

#[cfg(all(test, windows))]
thread_local! {
    static FINAL_STATE_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
fn before_final_state() {
    #[cfg(all(test, windows))]
    if let Some(callback) = FINAL_STATE_HOOK.with(|slot| slot.borrow_mut().take()) {
        callback();
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    LoginOnly,
    Tasks,
    Maintenance,
    ReadRecovery,
    ManualDaily,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Queued,
    Connecting,
    Running,
    Connected,
    Completed,
    Incomplete,
    Pending,
    Failed,
    Cancelled,
    Disconnected,
}

fn task_batch_status(mode: Mode, results:&[crate::free_rewards::ResultSummary], remaining:bool, stopped:bool, cancelled:bool)->Status {
    // Some original producers expose unknown delivery on the receipt even when
    // their overall task failed. Unclaimed rewards and preview rows are not receipts.
    if results.iter().any(|row| row.kind==Kind::Pending || crate::history::Verification::from_summary(row).is_some()) {
        return Status::Pending;
    }
    if cancelled {return Status::Cancelled;}
    if (stopped && mode != Mode::ManualDaily) || results.iter().any(|row|row.kind==Kind::Failed || row.observations.iter().any(|v|v.state==ObservationState::Failed)){
        return Status::Failed;
    }
    // Manual daily keeps every unverified skip in `remaining`, including
    // exclusions. A verified no-op has no outstanding work.
    if remaining || results.iter().any(|row|row.kind == Kind::Deferred
        || (row.kind == Kind::Skipped && mode != Mode::ManualDaily)
        || row.remaining_rewards>0 || row.observations.iter().any(|v|v.state!=ObservationState::Info)){
        return Status::Incomplete;
    }
    Status::Completed
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub account: String,
    pub channel: crate::login::Channel,
    pub role: Binding,
    pub status: Status,
    pub phase: String,
    pub connected: bool,
    pub detail: String,
    pub results: Vec<Outcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ManualDailyHistoryStep>,
    pub remaining: Vec<String>,
    pub history_id: Option<String>,
    pub history_error: Option<String>,
    pub resources_queried: usize,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub run_id: Option<String>,
    pub mode: Option<Mode>,
    pub active: bool,
    pub stopping: bool,
    pub holds_sessions: bool,
    pub concurrency: usize,
    pub keys: Vec<String>,
    pub rows: Vec<Row>,
    pub caretaker_settled: bool,
    pub caretaker_recovered: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caretaker_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleanup_error: Option<String>,
}

type Operation<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send>>;
trait Driver: Send + Sync + 'static {
    fn run_manual_daily(self:Arc<Self>,_state:LoginSnapshot,_admission:ExecutionAdmission,
        _refresh:bool,_cancel:CancellationToken)->Operation<Batch>{
        Box::pin(async{Err("此批次执行器没有手动日常入口".into())})
    }
    fn run_daily_complete_v8(self:Arc<Self>,_state:LoginSnapshot,_admission:ExecutionAdmission,
        _owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,_key:String,_cancel:CancellationToken)
        ->Operation<crate::login::service::CompleteDailyStepRun>{
        Box::pin(async{Err("This driver has no original complete DAILY producer".into())})
    }

    fn run_daily_guildboss(self:Arc<Self>,_state:LoginSnapshot,_admission:ExecutionAdmission,
        _owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,_cancel:CancellationToken)
        ->Operation<crate::login::service::GuildbossNativeFacts> {
        Box::pin(async {Err("This driver has no original native DAILY guildboss producer".into())})
    }
    fn run_daily_arena315(self:Arc<Self>,_state:LoginSnapshot,_admission:ExecutionAdmission,
        _owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,_cancel:CancellationToken)
        ->Operation<crate::login::service::ArenaNativeFacts315> {
        Box::pin(async {Err("This driver has no original native DAILY arena producer".into())})
    }
    fn run_daily190(self:Arc<Self>,_state:LoginSnapshot,_admission:ExecutionAdmission,
        _owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,_cancel:CancellationToken)
        ->Operation<crate::login::service::RecruitNativeFacts180> {
        Box::pin(async {Err("This driver has no original native DAILY producer".into())})
    }
    fn connect(
        self: Arc<Self>,
        account: LoginAccount,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot>;
    fn connect_selected(
        self: Arc<Self>,
        selected: SelectedLogin,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            selected.recheck().map_err(|error| error.to_string())?;
            self.connect(selected.into_parts().0, cancel).await
        })
    }
    fn run(
        self: Arc<Self>,
        state: LoginSnapshot,
        keys: Vec<String>,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
    ) -> Operation<Batch>;
    fn run_maintenance(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _admission: ExecutionAdmission,
        _prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        _cancel: CancellationToken,
    ) -> Operation<crate::login::service::DispatchRun> {
        Box::pin(async { Err("该执行器未接入原生维护流程".into()) })
    }
    fn recover_maintenance(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _admission: ExecutionAdmission,
        _prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        _cancel: CancellationToken,
    ) -> Operation<crate::care::runtime_store::recovery::ReadResult> {
        Box::pin(async { Err("该执行器未接入末态只读核查".into()) })
    }
    fn investigate_legacy_care(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _kind: crate::login::service::LegacyCareKind,
        _row: serde_json::Value,
        _source: std::path::PathBuf,
        _cancel: CancellationToken,
    ) -> Operation<crate::login::service::LegacyCareRead> {
        Box::pin(async { Err("该执行器未接入旧版只读核查".into()) })
    }
    fn inspect_current_care(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _kind: crate::login::service::LegacyCareKind,
        _cancel: CancellationToken,
    ) -> Operation<String> {
        Box::pin(async { Err("该执行器未接入托管状态查询".into()) })
    }
    fn scheduler_time(
        self: Arc<Self>,
        _state: LoginSnapshot,
        _admission: ExecutionAdmission,
        _prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        _cancel: CancellationToken,
    ) -> Operation<crate::login::service::SchedulerTime> {
        Box::pin(async { Err("该执行器未接入托管服务时间".into()) })
    }
    fn connect_caretaker(
        self: Arc<Self>,
        selected: SelectedLogin,
        _admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            prepared.check_new_work()?;
            self.connect_selected(selected, cancel).await
        })
    }
    fn disconnect(self: Arc<Self>) -> Operation<()>;
    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot>;
    fn cancel(&self);
}
fn guarded_cancel(driver: &Arc<dyn Driver>) -> Result<(), String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| driver.cancel()))
        .map_err(|_| "连接执行器停止异常，仍在等待原连接收尾".to_owned())
}
async fn guarded_disconnect(driver: Arc<dyn Driver>) -> Result<(), String> {
    tokio::spawn(async move {
        driver.cancel();
        driver.disconnect().await
    })
    .await
    .map_err(|_| "连接执行器断开异常，连接仍保留，未重放任务".to_owned())?
}
struct NativeDriver(LoginService);

struct SchedulerForegroundDriver {
    foreground: Arc<LoginService>,
    account_id: String,
    generation: u64,
    revision: u64,
}

impl Driver for SchedulerForegroundDriver {
    fn connect(self: Arc<Self>, _: LoginAccount, _: CancellationToken) -> Operation<LoginSnapshot> {
        Box::pin(async { Err("定时任务不替前台登录账号".into()) })
    }

    fn connect_selected(self: Arc<Self>, selected: SelectedLogin, cancel: CancellationToken) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("定时任务已停止，未借用前台连接".into());
            }
            selected.recheck().map_err(|error| error.to_string())?;
            let guard = selected.guard().ok_or("定时前台账号未从保存记录选取")?;
            if guard.saved_id().map_err(|error| error.to_string())? != self.account_id {
                return Err("定时前台账号已经变化".into());
            }
            let binding = selected.binding().ok_or("定时前台账号缺少主角色绑定")?;
            let (account, channel) = selected.identity();
            let (state, revision) = self.foreground.inspect_saved_foreground(guard, account, channel, binding)?
                .ok_or("定时计划需要已连接的前台角色，本次未登录")?;
            if state.generation != self.generation || revision != self.revision {
                return Err("定时前台连接或操作已经变化，未执行任务".into());
            }
            Ok(state)
        })
    }

    fn run(self: Arc<Self>, state: LoginSnapshot, keys: Vec<String>, admission: ExecutionAdmission, cancel: CancellationToken) -> Operation<Batch> {
        Box::pin(async move {
            let role = state.selected.ok_or("定时前台角色缺失")?;
            self.foreground.run_scheduler_foreground(keys, self.generation, self.revision, role,
                admission, &self.account_id, cancel).await
        })
    }

    fn disconnect(self: Arc<Self>) -> Operation<()> {
        // The window owns this connection. Batch cleanup only drains its child operation.
        Box::pin(async { Ok(()) })
    }

    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            let snapshot = self.foreground.snapshot().await;
            Ok(if snapshot.generation == self.generation { snapshot } else { LoginSnapshot::default() })
        })
    }

    // Batch cancellation reaches only the child token inherited by this operation.
    fn cancel(&self) {}
}

struct AutoGemDriver {
    foreground: Arc<LoginService>,
    owned: Arc<dyn Driver>,
    borrowed: Mutex<Option<u64>>,
}

impl Driver for AutoGemDriver {
    fn connect(self: Arc<Self>, account: LoginAccount, cancel: CancellationToken) -> Operation<LoginSnapshot> {
        self.owned.clone().connect(account, cancel)
    }

    fn connect_selected(self: Arc<Self>, selected: SelectedLogin, cancel: CancellationToken) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            selected.recheck().map_err(|error| error.to_string())?;
            if cancel.is_cancelled() {
                return Err("批次已停止，未借用连接".into());
            }
            let (account, channel) = selected.identity();
            let binding = selected.binding().ok_or("自动上宝石没有原主角色绑定")?;
            let guard = selected.guard().ok_or("自动上宝石没有原保存账号")?;
            if let Some((state, revision)) = self.foreground.inspect_auto_gem_foreground(guard, account, channel, binding)? {
                *self.borrowed.lock().map_err(|_| "借用连接状态不可用")? = Some(revision);
                return Ok(state);
            }
            self.owned.clone().connect_selected(selected, cancel).await
        })
    }

    fn run(self: Arc<Self>, state: LoginSnapshot, keys: Vec<String>, admission: ExecutionAdmission, cancel: CancellationToken) -> Operation<Batch> {
        Box::pin(async move {
            let revision = *self.borrowed.lock().map_err(|_| "借用连接状态不可用")?;
            if let Some(revision) = revision {
                let role = state.selected.ok_or("借用连接角色缺失")?;
                self.foreground.run_auto_gem_foreground(state.generation, revision, role, admission, cancel).await
            } else {
                self.owned.clone().run(state, keys, admission, cancel).await
            }
        })
    }

    fn disconnect(self: Arc<Self>) -> Operation<()> {
        // Only the per-row owner is cleaned up; the foreground belongs to its page.
        self.owned.clone().disconnect()
    }

    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        self.owned.clone().snapshot()
    }

    fn cancel(&self) {
        self.owned.cancel();
    }
}

// Poll the operation first so cancellation cannot miss its newly-created token.
// Then await its normal cleanup instead of dropping an in-flight mutation future.
async fn cancellable<T>(
    service: &LoginService,
    future: impl Future<Output = Result<T, String>>,
    cancel: &CancellationToken,
) -> Result<T, String> {
    tokio::pin!(future);
    tokio::select! {
        biased;
        result = &mut future => result,
        _ = cancel.cancelled() => {
            service.cancel();
            future.await
        }
    }
}

impl Driver for NativeDriver {
    fn run_manual_daily(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
        refresh:bool,cancel:CancellationToken)->Operation<Batch>{
        Box::pin(async move{
            if cancel.is_cancelled(){return Err("批量日常已停止".into());}
            let role=state.selected.ok_or("批量日常未进入原角色")?;
            cancellable(&self.0,self.0.run_manual_daily(state.generation,role.rid,role.server_id,admission,refresh),&cancel).await
        })
    }
    fn run_daily_complete_v8(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
        owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,key:String,cancel:CancellationToken)
        ->Operation<crate::login::service::CompleteDailyStepRun>{
        Box::pin(async move{
            if cancel.is_cancelled(){return Err("Complete DAILY cancelled before original body".into());}
            cancellable(&self.0,self.0.run_daily_complete_step_v8(state.generation,admission,owner,key),&cancel).await
        })
    }

    fn run_daily_guildboss(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
        owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
        ->Operation<crate::login::service::GuildbossNativeFacts> {
        Box::pin(async move {
            if cancel.is_cancelled() {return Err("DAILY cancelled before original guildboss body".into());}
            cancellable(&self.0,self.0.run_daily_guildboss(state.generation,admission,owner),&cancel).await
        })
    }
    fn run_daily_arena315(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
        owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
        ->Operation<crate::login::service::ArenaNativeFacts315> {
        Box::pin(async move {
            if cancel.is_cancelled() {return Err("DAILY cancelled before original arena task body".into());}
            cancellable(&self.0,self.0.run_daily_arena315(state.generation,admission,owner),&cancel).await
        })
    }
    fn run_daily190(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
        owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
        ->Operation<crate::login::service::RecruitNativeFacts180> {
        Box::pin(async move {
            if cancel.is_cancelled() {return Err("DAILY cancelled before original task body".into());}
            cancellable(&self.0,self.0.run_daily_recruit190(state.generation,admission,owner),&cancel).await
        })
    }
    fn connect_selected(
        self: Arc<Self>,
        selected: SelectedLogin,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            selected.recheck().map_err(|error| error.to_string())?;
            if cancel.is_cancelled() {
                return Err("批次已停止，未开始登录".into());
            }
            self.0.set_auto_reconnect(false).await;
            let binding = selected.binding().cloned().ok_or("账号未绑定角色")?;
            let state = cancellable(
                &self.0,
                self.0.query_selected_roles(selected),
                &cancel,
            )
            .await?;
            if cancel.is_cancelled() {
                return Err("批次已停止，未进入角色".into());
            }
            if !state.roles.iter().any(|role| {
                role.rid == binding.rid
                    && role.server_id == binding.server_id
                    && role.name == binding.name
            }) {
                return Err("本次未返回已绑定角色，未进入其他角色".into());
            }
            cancellable(
                &self.0,
                self.0.enter(state.generation, binding.rid, binding.server_id),
                &cancel,
            )
            .await
        })
    }
    fn connect(
        self: Arc<Self>,
        account: LoginAccount,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("批次已停止，未开始登录".into());
            }
            self.0.set_auto_reconnect(false).await;
            let binding = account.binding.ok_or("账号未绑定角色，未选择其他角色")?;
            let state = cancellable(
                &self.0,
                self.0.query_roles(
                    account.account.to_string(),
                    account.password.to_string(),
                    account.channel,
                    Some(binding.server_id.clone()),
                ),
                &cancel,
            )
            .await?;
            if cancel.is_cancelled() {
                return Err("批次已停止，未进入角色".into());
            }
            if !state.roles.iter().any(|r| {
                r.rid == binding.rid && r.server_id == binding.server_id && r.name == binding.name
            }) {
                return Err("本次未返回已绑定角色，未进入其他角色".into());
            }
            cancellable(
                &self.0,
                self.0
                    .enter(state.generation, binding.rid, binding.server_id),
                &cancel,
            )
            .await
        })
    }
    fn run(
        self: Arc<Self>,
        state: LoginSnapshot,
        keys: Vec<String>,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
    ) -> Operation<Batch> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("批次已停止，未执行任务".into());
            }
            let role = state.selected.ok_or("当前角色未确认")?;
            cancellable(
                &self.0,
                self.0.run_prepared_tasks(
                    keys,
                    state.generation,
                    role.rid,
                    role.server_id,
                    admission,
                ),
                &cancel,
            )
            .await
        })
    }
    fn disconnect(self: Arc<Self>) -> Operation<()> {
        Box::pin(async move {
            self.0.disconnect().await;
            Ok(())
        })
    }
    fn run_maintenance(
        self: Arc<Self>,
        state: LoginSnapshot,
        admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Operation<crate::login::service::DispatchRun> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("批次已停止，未执行维护".into());
            }
            cancellable(
                &self.0,
                self.0
                    .run_maintenance_dispatch(state.generation, admission, prepared),
                &cancel,
            )
            .await
        })
    }
    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        Box::pin(async move { Ok(self.0.snapshot().await) })
    }
    fn cancel(&self) {
        self.0.cancel();
    }
    fn scheduler_time(
        self: Arc<Self>,
        state: LoginSnapshot,
        admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Operation<crate::login::service::SchedulerTime> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("周期托管已停止，未查询服务时间".into());
            }
            cancellable(
                &self.0,
                self.0.scheduler_time(state.generation, admission, prepared),
                &cancel,
            )
            .await
        })
    }
    fn connect_caretaker(
        self: Arc<Self>,
        selected: SelectedLogin,
        admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("周期托管已停止，未开始校时登录".into());
            }
            self.0.set_auto_reconnect(false).await;
            let probe_cancel = cancel.clone();
            cancellable(
                &self.0,
                self.0.connect_caretaker_selected(selected, admission, prepared, probe_cancel),
                &cancel,
            ).await
        })
    }
    fn recover_maintenance(
        self: Arc<Self>,
        state: LoginSnapshot,
        admission: ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Operation<crate::care::runtime_store::recovery::ReadResult> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("批次已停止，未核查维护末态".into());
            }
            cancellable(
                &self.0,
                self.0
                    .recover_maintenance_read(state.generation, admission, prepared),
                &cancel,
            )
            .await
        })
    }
    fn investigate_legacy_care(
        self: Arc<Self>,
        state: LoginSnapshot,
        kind: crate::login::service::LegacyCareKind,
        row: serde_json::Value,
        source: std::path::PathBuf,
        cancel: CancellationToken,
    ) -> Operation<crate::login::service::LegacyCareRead> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("批次已停止，未核查旧版记录".into());
            }
            cancellable(
                &self.0,
                self.0.investigate_legacy_care(state.generation, kind, row, Some(source)),
                &cancel,
            ).await
        })
    }
    fn inspect_current_care(
        self: Arc<Self>,
        state: LoginSnapshot,
        kind: crate::login::service::LegacyCareKind,
        cancel: CancellationToken,
    ) -> Operation<String> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err("已停止本次状态查询".into());
            }
            cancellable(&self.0, self.0.inspect_current_care(state.generation, kind), &cancel).await
        })
    }
}

#[derive(Clone)]
enum CareWork {
    Daily190(Arc<daily190::Daily190>),
    Exploration(Arc<exploration::Exploration>),
    Maintenance(Arc<maintenance::Maintenance>),
    ReadRecovery(Arc<read_recovery::Recovery>),
    LegacyRead(Arc<read_recovery::LegacyRecovery>),
    StatusRead(Arc<read_recovery::StatusRead>),
}
impl CareWork {
    fn stop(&self) -> Result<(), String> {
        match self {
            Self::Daily190(work)=>work.stop(),
            Self::Exploration(work)=>work.stop(),
            Self::Maintenance(work) => work.stop(),
            Self::ReadRecovery(work) => work.stop(),
            Self::LegacyRead(_) | Self::StatusRead(_) => Ok(()),
        }
    }
    fn finish(&self, stopping: bool) -> Result<(), String> {
        if stopping {
            self.stop()?;
        }
        match self {
            Self::Daily190(work)=>work.finish(),
            Self::Exploration(work)=>work.finish(),
            Self::Maintenance(work) => work.finish(),
            Self::ReadRecovery(work) => work.finish(),
            Self::LegacyRead(_) | Self::StatusRead(_) => Ok(()),
        }
    }
}
struct State {
    snapshot: Snapshot,
    cancel: CancellationToken,
    preserve_care_intent:bool,
    drivers: Vec<Arc<dyn Driver>>,
    closing: bool,
    care_work: Option<CareWork>,
    completion: Option<(String, tokio::sync::watch::Sender<bool>)>,
    caretaker: Option<Arc<caretaker::Coordinator>>,
    caretaker_turn: Option<caretaker::Turn>,
}
#[path = "batch_maintenance.rs"]
mod maintenance;
#[path="batch_exploration.rs"]
mod exploration;
#[path="batch_daily190.rs"]
mod daily190;
#[cfg(all(test,windows))]
#[path="batch_daily190_fixture.rs"]
mod daily190_fixture;
#[path = "batch_read_recovery.rs"]
mod read_recovery;
#[path = "batch_caretaker.rs"]
mod caretaker;
pub use caretaker::desktop as caretaking;
#[cfg(test)]
pub(crate) use caretaker::{CaretakerRequest, CaretakerSnapshot};

type Factory = dyn Fn() -> Result<Arc<dyn Driver>, String> + Send + Sync;
#[derive(Clone)]
pub struct Controller {
    state: Arc<Mutex<State>>,
    power_paused:Arc<std::sync::atomic::AtomicBool>,
    power_changed:Arc<tokio::sync::Notify>,
    factory: Arc<Factory>,
}

pub struct Request {
    pub accounts: BatchSelection,
    pub mode: Mode,
    pub concurrency: usize,
    pub keys: Vec<String>,
    pub admission: ExecutionAdmission,
}
impl Request {
    pub fn validate_auto_gem(&self) -> Result<(), String> {
        if self.admission.gem_auto_occupy().is_none() || self.keys != ["gemrealm"] {
            return Err("自动上宝石缺少原生批次设置".into());
        }
        self.validate()
    }

    fn selected_economic(&self) -> Result<crate::economic_callers::EconomicSelection, String> {
        select_economic_tasks(&self.admission, &self.keys)
    }

    fn validate(&self) -> Result<(), String> {
        self.accounts.recheck().map_err(|error| error.to_string())?;
        if self.admission.gem_auto_occupy().is_some()
            && (self.mode != Mode::Tasks || self.concurrency != 1 || self.keys != ["gemrealm"])
        {
            return Err("自动上宝石只允许单独串行执行".into());
        }
        if self.accounts.is_empty()
            || self.accounts.len() > 1000
            || !(1..=12).contains(&self.concurrency)
        {
            return Err("请选择账号，并将并发数设为1至12".into());
        }
        let mut ids = HashSet::new();
        let mut credentials = HashSet::new();
        let mut roles = HashSet::new();
        for (summary, account) in self.accounts.iter() {
            let binding = account
                .binding
                .as_ref()
                .ok_or("请先绑定全部所选账号的托管角色")?;
            if !binding.valid()
                || !summary.enabled
                || !summary.has_password
                || summary.primary_role.as_ref() != Some(binding)
                || summary.account != account.account.as_str()
                || summary.channel != account.channel
                || !ids.insert(&summary.id)
                || !credentials.insert((account.account.as_str(), account.channel.id()))
                || !roles.insert((binding.rid, binding.server_id.as_str()))
            {
                return Err("批次账号已变化、停用或角色重复，请刷新账号".into());
            }
            crate::login::validate_input(&account.account, &account.password)
                .map_err(|_| "账号登录资料无效")?;
        }
        if self.mode == Mode::LoginOnly {
            return if self.keys.is_empty() {
                Ok(())
            } else {
                Err("仅登录模式不能携带任务".into())
            };
        }
        let selected = self.selected_economic()?;
        if self.keys.iter().any(|key| key == "tower") {
            self.admission.tower_options()?;
        }
        if self.keys.iter().any(|key| key == "equipmake") {
            self.admission
                .server_selected_equipment_daily_options(&selected)?;
        }
        let plan = crate::plan(&self.keys)?;
        let runnable180=plan.runnable;
        #[cfg(all(test,windows))]
        let runnable180=runnable180 || crate::tasks::recruit_entry180_fixture::admitted(&self.keys);
        if !runnable180 {
            return Err(plan.reason.into());
        }
        if self.keys.iter().any(|key|key=="guildboss") {
            self.admission.guildboss_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original guildboss role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original guildboss account owner missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.guildboss_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }

        if self.keys.iter().any(|key|key=="festivalclaim") {
            self.admission.festivalclaim_options()?;
            for(summary,account)in self.accounts.iter(){
                let binding=account.binding.as_ref().ok_or("原活动总领奖角色缺失")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("原活动总领奖保存账号缺失")?;
                let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.festivalclaim_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="sweep") {
            self.admission.story_sweep_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original story role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original story account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.story_sweep_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="helper") {
            self.admission.helper_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original helper role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original helper account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.helper_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="usegift") {
            self.admission.usegift_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original usegift role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original usegift account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.usegift_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="heaven") {
            self.admission.heaven_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original heaven role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original heaven account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.heaven_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="guildsecret") {
            self.admission.guildsecret_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original guildsecret role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original guildsecret account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.guildsecret_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="bossrealm") {
            self.admission.bossrealm_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original bossrealm role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original bossrealm account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.bossrealm_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="endless2") {
            self.admission.endless2_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original endless2 role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original endless2 account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.endless2_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="interstellar") {
            self.admission.interstellar_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("星際開拓原绑定角色缺失")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("星際開拓原保存账号缺失")?;
                let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.interstellar_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        for task in ["exchange","mallbuy","mallbuy_daily"]{if self.keys.iter().any(|key|key==task){
            self.admission.shop_purchase_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original shop role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original shop account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.shop_purchase_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        for task in ["guildrace","guildwar"]{if self.keys.iter().any(|key|key==task){
            self.admission.guild_modes_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original shop role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original shop account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.guild_modes_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        for task in ["homeworld","halidom","yanfu"]{if self.keys.iter().any(|key|key==task){
            self.admission.home_progression_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original shop role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original shop account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.home_progression_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        if self.keys.iter().any(|key|key=="blackshop") {
            self.admission.blackshop_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original blackshop role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original blackshop account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.blackshop_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="crossarena") {
            self.admission.crossarena_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original crossarena role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original crossarena account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.crossarena_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        for task in["trial","training"]{if self.keys.iter().any(|key|key==task){
            self.admission.trial_training_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original trial/training role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original trial/training account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.trial_training_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        for task in["gemrealm"]{if self.keys.iter().any(|key|key==task){
            self.admission.gemrealm_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original trial/training role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original trial/training account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.gemrealm_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        for task in["practise","primus"]{if self.keys.iter().any(|key|key==task){
            self.admission.practise_primus_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original practise/primus role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original practise/primus account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.practise_primus_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        for task in["chains","valentine","totem"]{if self.keys.iter().any(|key|key==task){
            self.admission.additional_play_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original practise/primus role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original practise/primus account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.additional_play_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        for task in["arenateam","arenamany"]{if self.keys.iter().any(|key|key==task){
            self.admission.arena_team_options(task)?;
            for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("Original trial/training role missing")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("Original trial/training account missing")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.arena_team_public_preflight(&guard,&account.account,account.channel.id(),&role,task)?;}
        }}
        if self.keys.iter().any(|key|key=="crossladder") {
            self.admission.crossladder_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original crossladder role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original crossladder account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.crossladder_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="actchain"){self.admission.actchain_options()?;for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("原一条龙绑定角色缺失")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("原一条龙保存账号缺失")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.actchain_public_preflight(&guard,&account.account,account.channel.id(),&role)?;}}
        for key in self.keys.iter().filter(|key|matches!(key.as_str(),"actclaim"|"starup")){self.admission.activity_entry_binding(key)?;for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("原独立活动角色缺失")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("原独立活动账号缺失")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.activity_entry_public_preflight(&guard,&account.account,account.channel.id(),&role,key)?;}}
        for key in self.keys.iter().filter(|key|crate::cycle_groups::KEYS.contains(&key.as_str())){self.admission.cycle_groups_options(key)?;for(summary,account)in self.accounts.iter(){let binding=account.binding.as_ref().ok_or("原周期角色缺失")?;let guard=self.accounts.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("原周期账号缺失")?;let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};self.admission.cycle_groups_public_preflight(&guard,&account.account,account.channel.id(),&role,key)?;}}
        if self.keys.iter().any(|key|key=="elitematch") {
            self.admission.elitematch_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original elitematch role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original elitematch account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.elitematch_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="heavenruins") {
            self.admission.heavenruins_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original heaven role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original heaven account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.heavenruins_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="guildbox") {
            self.admission.guildbox_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original guildbox role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original guildbox account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.guildbox_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="element") {
            self.admission.element_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original element role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("Original element account missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
                self.admission.element_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key|key=="arena") {
            self.admission.arena315_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original arena role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?
                    .ok_or("Original arena account owner missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),
                    name:binding.name.clone(),level:0};
                self.admission.arena315_public_preflight(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key| key == "stonedun") {
            self.admission.stonedun_options()?;
            for (summary, account) in self.accounts.iter() {
                let binding = account.binding.as_ref().ok_or("Original daily-dungeon role missing")?;
                let guard = self.accounts.guard_for(&summary.id).map_err(|error| error.to_string())?
                    .ok_or("Original daily-dungeon account owner missing")?;
                let role = crate::login::gateway::Role {
                    rid: binding.rid,
                    server_id: binding.server_id.clone(),
                    name: binding.name.clone(),
                    level: 0,
                };
                self.admission.stonedun_public_preflight(
                    &guard, &account.account, account.channel.id(), &role,
                )?;
            }
        }
        if self.keys.iter().any(|key|key=="recruit") {
            self.admission.recruit_options()?;
            for (summary,account) in self.accounts.iter() {
                let binding=account.binding.as_ref().ok_or("Original recruit role missing")?;
                let guard=self.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?
                    .ok_or("Original recruit account owner missing")?;
                let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),
                    name:binding.name.clone(),level:0};
                self.admission.recruit_public_preflight180(&guard,&account.account,account.channel.id(),&role)?;
            }
        }
        if self.keys.iter().any(|key| key == "date") {
            self.admission.hotel_date_options()?;
            for (_, account) in self.accounts.iter() {
                let role = account
                    .binding
                    .as_ref()
                    .ok_or("Original hotel-date account has no bound role")?;
                self.admission.hotel_date_public_preflight(
                    &account.account,
                    account.channel.id(),
                    role.rid,
                    &role.server_id,
                )?;
            }
        }
        if self.keys.iter().any(|key| key == "fastcombat") {
            self.admission.quickbattle_options()?;
            for (_, account) in self.accounts.iter() {
                let role = account
                    .binding
                    .as_ref()
                    .ok_or("Original quick-battle role is missing")?;
                self.admission.quickbattle_public_preflight(
                    &account.account,
                    account.channel.id(),
                    role.rid,
                    &role.server_id,
                )?;
            }
        }
        if self.keys.iter().any(|key| key == "battlepass") {
            self.admission.battlepass_options()?;
            for (_, account) in self.accounts.iter() {
                let role = account
                    .binding
                    .as_ref()
                    .ok_or("Original battlepass role is missing")?;
                self.admission.battlepass_public_preflight(
                    &account.account,
                    account.channel.id(),
                    role.rid,
                    &role.server_id,
                )?;
            }
        }
        if self.keys.iter().any(|key| key == "dispatch") {
            let roles = self
                .accounts
                .iter()
                .map(|(_, account)| {
                    let role = account
                        .binding
                        .as_ref()
                        .ok_or("Original dispatch role is missing")?;
                    Ok((
                        account.account.to_string(),
                        account.channel.id().to_owned(),
                        crate::login::gateway::Role {
                            rid: role.rid,
                            server_id: role.server_id.clone(),
                            name: role.name.clone(),
                            level: 0,
                        },
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            self.admission
                .preflight_all_dispatch_reads(&roles, crate::dispatch_plan::Entry::Manual)?
                .public_preflight()?;
        }
        let admission = self.admission.reward_admission();
        for key in &self.keys {
            if [
                "resources",
                "gapscan",
                "donate",
                "tower",
                "equipmake",
                "date",
                "fastcombat",
                "battlepass",
                "dispatch",
                "stonedun",
                "arena",
                "usegift",
                "helper",
                "bossrealm",
                "guildsecret",
                "guildbox",
                "element",
                "heaven",
                "endless2",
                "heavenruins",
                "sweep",
                "actclaim",
                "festivalclaim",
                "recruit",
                "guildboss",
                "blackshop",
                "exchange","mallbuy","mallbuy_daily",
                "guildrace","guildwar",
                "homeworld","halidom","yanfu",
                "interstellar",
                "crossarena",
                "crossladder",
                "elitematch","starup","actchain",
                "act_weekly","act_biweekly","act_daily","act_perm","act_other","reset_daily","reset_2day","reset_3day","reset_weekly","reset_biweekly","reset_season",
                "practise","primus",
                "chains","valentine","totem",
                "trial",
                "training",
                "gemrealm",
                "arenateam","arenamany",
            ]
            .contains(&key.as_str())
            {
                continue;
            }
            let params = admission.params.get(key).ok_or("缺少已保存任务参数")?;
            if key == "bag" {
                crate::inventory::Options::from_saved(params)?;
            } else {
                let options = crate::tasks::RewardOptions::from_saved(key, params)?;
                if !options.dry && options.enabled && admission.legacy_source.is_none() {
                    return Err("请先导入旧版设置，以保留旧版任务暂停记录".into());
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn select_economic_tasks(
    admission: &ExecutionAdmission,
    keys: &[String],
) -> Result<crate::economic_callers::EconomicSelection, String> {
    admission.select(keys)
}

async fn save_failure(
    binding: &Binding,
    remaining: Vec<String>,
    detail: String,
    admission: &ExecutionAdmission,
) -> (Option<String>, Option<String>) {
    save_batch_record(Record::failed_attempt(binding, remaining, detail), admission).await
}

async fn save_batch_record(
    record: Record,
    admission: &ExecutionAdmission,
) -> (Option<String>, Option<String>) {
    let id = record.id.clone();
    let path = admission
        .reward_admission()
        .journal_path
        .with_file_name("run-history-v1.sqlite3");
    match tokio::task::spawn_blocking(move || crate::history::Store::new(&path).append(&record))
        .await
    {
        Ok(Ok(())) => (Some(id), None),
        Ok(Err(error)) => (None, Some(error)),
        Err(_) => (None, Some("批次失败历史保存未完成".into())),
    }
}

impl Controller {
    /// Use the same application-private native lease namespace as the foreground
    /// owner. Only the native host supplies this path; IPC never selects it.
    pub fn with_lease_root(root: std::path::PathBuf) -> Self {
        Self::with_factory(Arc::new(move || {
            Ok(Arc::new(NativeDriver(LoginService::with_lease_root(root.clone())?)))
        }))
    }
    pub(crate) fn with_scheduler_foreground(
        foreground: Arc<LoginService>, accounts: &BatchSelection,
    ) -> Result<Self, String> {
        let mut rows = accounts.iter();
        let (row, _) = rows.next().ok_or("定时计划需要一个已保存的前台账号")?;
        if rows.next().is_some() {
            return Err("前台定时计划只能使用当前已绑定角色，未自动切换账号".into());
        }
        let guard = accounts.guard_for(&row.id).map_err(|error| error.to_string())?
            .ok_or("定时前台账号未从保存记录选取")?;
        let binding = row.primary_role.as_ref().ok_or("定时前台账号缺少主角色绑定")?;
        let (state, revision) = foreground.inspect_saved_foreground(&guard, &row.account, row.channel, binding)?
            .ok_or("定时计划需要已连接的前台角色，本次未登录")?;
        let driver: Arc<dyn Driver> = Arc::new(SchedulerForegroundDriver {
            foreground, account_id: row.id.clone(), generation: state.generation, revision,
        });
        Ok(Self::with_factory(Arc::new(move || Ok(driver.clone()))))
    }
    #[cfg(all(test,windows))]
    pub(crate) fn scheduler_native_service_fixture(service:LoginService)->Self{
        let original=Arc::new(Mutex::new(Some(service)));
        Self::with_factory(Arc::new(move||{
            let service=original.lock().map_err(|_|"原定时TCP fixture不可用")?.take().ok_or("原定时fixture只拥有一个已选择账号")?;
            Ok(Arc::new(NativeDriver(service)))
        }))
    }
    pub fn new() -> Self {
        Self::with_factory(Arc::new(|| {
            Ok(Arc::new(NativeDriver(LoginService::new()?)))
        }))
    }
    fn with_factory(factory: Arc<Factory>) -> Self {
        Self {
            power_paused:Arc::new(std::sync::atomic::AtomicBool::new(false)),
            power_changed:Arc::new(tokio::sync::Notify::new()),
            state: Arc::new(Mutex::new(State {
                snapshot: Snapshot::default(),
                cancel: CancellationToken::new(),
                preserve_care_intent:false,
                drivers: vec![],
                closing: false,
                care_work: None,
                completion: None,
                caretaker: None,
                caretaker_turn: None,
            })),
            factory,
        }
    }
    pub fn start(&self, request: Request) -> Result<String, String> {
        self.start_original(request, None, None, |_, _, admission, _| Ok(admission))
    }
    pub fn start_confirmed_tasks(
        &self, request: Request,
        prepare: impl FnOnce(&BatchSelection, &[String], ExecutionAdmission, Option<&str>) -> Result<ExecutionAdmission, String>,
    ) -> Result<String, String> {
        if request.mode != Mode::Tasks || request.admission.gem_auto_occupy().is_some() {
            return Err("只有普通多开任务可保存勾选".into());
        }
        self.start_original(request, None, None, prepare)
    }
    pub fn start_auto_gem(&self, request: Request, foreground: Arc<LoginService>) -> Result<String, String> {
        request.validate_auto_gem()?;
        self.start_original(request, None, Some(foreground), |_, _, admission, _| Ok(admission))
    }
    pub fn start_manual_daily(&self,accounts:BatchSelection,admission:ExecutionAdmission,
        refresh:bool,concurrency:usize)->Result<String,String>{
        self.start_original(Request{accounts,mode:Mode::ManualDaily,concurrency,keys:vec![],admission},
            Some(refresh), None, |_, _, admission, _| Ok(admission))
    }
    fn start_original(&self, mut request: Request, manual_daily:Option<bool>, foreground: Option<Arc<LoginService>>,
        prepare: impl FnOnce(&BatchSelection, &[String], ExecutionAdmission, Option<&str>) -> Result<ExecutionAdmission, String>,
    ) -> Result<String, String> {
        request.keys=crate::cycle_groups::canonical_keys(request.keys);
        if matches!(request.mode, Mode::Maintenance | Mode::ReadRecovery) {
            return Err("托管必须使用原预约入口，不能从普通多开任务启动".into());
        }
        if request.mode==Mode::ManualDaily{
            let refresh=manual_daily.ok_or("请从批量日常确认入口启动")?;
            let original=request.admission.daily_complete_original()?;
            original.current()?;
            if original.source().is_none(){return Err("请先建立本机工作区，或导入旧版设置以保留原日常和交易记录".into());}
            let keys=crate::daily_complete::profile::manual_display_order(original.tasks(),refresh)?;
            request.mode=Mode::LoginOnly;
            request.validate()?;
            request.mode=Mode::ManualDaily;
            request.keys=keys;
        }else{request.validate()?;}
        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        if self.power_is_paused(){return Err("系统电源暂停，未启动新批次".into());}
        if state.closing {
            return Err("程序正在收尾退出，未启动新批次".into());
        }
        if state.snapshot.active {
            return Err("上一批仍在执行或收尾，请稍后重试".into());
        }
        // Retained login-only sessions are explicitly closed, never silently replaced.
        if !state.drivers.is_empty()
            || state.care_work.is_some()
            || state.caretaker_turn.is_some()
            || state.caretaker.as_ref().is_some_and(|owner| owner.is_cancelled())
        {
            return Err("请先断开当前多开连接并完成原托管收尾，再启动新批次".into());
        }
        request.accounts.recheck().map_err(|error| error.to_string())?;
        let cancel = CancellationToken::new();
        let drivers: Vec<_> = request
            .accounts
            .iter()
            .map(|_| {
                let owned = (self.factory)()?;
                Ok::<Arc<dyn Driver>, String>(if let Some(foreground) = &foreground {
                    Arc::new(AutoGemDriver { foreground: foreground.clone(), owned, borrowed: Mutex::new(None) })
                } else {
                    owned
                })
            })
            .collect::<Result<_, _>>()?;
        request.accounts.recheck().map_err(|error| error.to_string())?;
        if request.mode == Mode::Tasks {
            request.admission = prepare(&request.accounts, &request.keys, request.admission, state.snapshot.run_id.as_deref())?;
            // Constructors own no connections or worker tasks. Only a batch
            // whose original constructors all succeeded may create its source
            // lock; every worker then receives this one verified preparation.
            request.admission = request.admission.prepare_batch_source(
                &request.accounts, &request.keys, cancel.clone())?;
            if drivers.len() > 1 && request.concurrency > 1 {
                request.accounts.recheck().map_err(|error| error.to_string())?;
                request.admission.prepare_selected_reward_journals(&request.keys)?;
                request.accounts.recheck().map_err(|error| error.to_string())?;
            }
        } else if request.mode == Mode::ManualDaily {
            request.admission = request.admission.prepare_manual_daily_batch()?;
            request.accounts.recheck().map_err(|error| error.to_string())?;
        }
        let id = uuid::Uuid::new_v4().to_string();
        state.snapshot = Snapshot {
            run_id: Some(id.clone()),
            mode: Some(request.mode),
            active: true,
            stopping: false,
            holds_sessions: true,
            concurrency: request.concurrency,
            keys: request.keys.clone(),
            rows: request
                .accounts
                .iter()
                .map(|(summary, account)| Row {
                    id: summary.id.clone(),
                    account: summary.account.clone(),
                    channel: summary.channel,
                    role: account.binding.clone().unwrap(),
                    status: Status::Queued,
                    phase: "idle".into(),
                    connected: false,
                    detail: "等待执行".into(),
                    results: vec![],
                    steps: vec![],
                    remaining: request.keys.clone(),
                    history_id: None,
                    history_error: None,
                    resources_queried: 0,
                })
                .collect(),
            caretaker_settled: false,
            caretaker_recovered: 0,
            caretaker_error: None,
            cleanup_error: None,
        };
        state.drivers = drivers.clone();
        state.cancel = cancel;
        state.preserve_care_intent=false;
        state.completion = Some((id.clone(), tokio::sync::watch::channel(false).0));
        let cancel = state.cancel.clone();
        let this = self.clone();
        let run_id = id.clone();
        tokio::spawn(async move {
            this.dispatch_owned(run_id, request, drivers, cancel, None, manual_daily).await;
        });
        Ok(id)
    }
    fn update(&self, run_id: &str, index: usize, apply: impl FnOnce(&mut Row)) {
        if let Ok(mut state) = self.state.lock() {
            if state.snapshot.run_id.as_deref() == Some(run_id) {
                if let Some(row) = state.snapshot.rows.get_mut(index) {
                    apply(row);
                }
            }
        }
    }
    fn observe_task_row(&self, admission: ExecutionAdmission, run_id: &str, index: usize, mode: Mode) -> ExecutionAdmission {
        let owner = Arc::downgrade(&self.state);
        let run_id = run_id.to_owned();
        admission.observe_manual_daily_row(move |step| {
            let Some(owner) = owner.upgrade() else { return };
            let Ok(mut state) = owner.lock() else { return };
            let snapshot = &mut state.snapshot;
            if snapshot.run_id.as_deref() != Some(&run_id) || snapshot.mode != Some(mode) {
                return;
            }
            let Some(row) = snapshot.rows.get_mut(index) else { return };
            if row.status == Status::Running && row.role.rid == step.rid
                && row.role.server_id == step.server_id && row.role.name == step.role_name
            {
                ManualDailyHistoryStep::collect(&mut row.steps, &step.task, step.phase, &step.detail);
            }
        })
    }
    async fn dispatch(
        &self,
        run_id: String,
        request: Request,
        drivers: Vec<Arc<dyn Driver>>,
        cancel: CancellationToken,
        care_work: Option<CareWork>,
    ) {
        self.dispatch_owned(run_id,request,drivers,cancel,care_work,None).await;
    }
    async fn dispatch_owned(
        &self,run_id:String,request:Request,drivers:Vec<Arc<dyn Driver>>,cancel:CancellationToken,
        care_work:Option<CareWork>,manual_daily:Option<bool>,
    ){
        let mut queue: VecDeque<_> = request.accounts.into_iter().enumerate().collect();
        let mut running = JoinSet::new();
        let mut owners = HashMap::new();
        let mut returned = vec![false; drivers.len()];
        let mut retained = HashSet::new();
        let save_history = matches!(request.mode, Mode::Tasks | Mode::ManualDaily)
            || care_work.as_ref().is_some_and(|work| !matches!(work, CareWork::StatusRead(_)));
        loop {
            while running.len() < request.concurrency && !cancel.is_cancelled() {
                let Some((index, (_, account))) = queue.pop_front() else {
                    break;
                };
                let this = self.clone();
                let driver = drivers[index].clone();
                let mode = request.mode;
                let keys = request.keys.clone();
                let admission = request.admission.clone().for_gem_auto_row(index);
                let stop = cancel.clone();
                let id = run_id.clone();
                let care_work = care_work.clone();
                let worker = running.spawn(async move {
                    match care_work {
                        Some(CareWork::Exploration(work))=>this.execute_exploration_one(&id,index,driver,account,admission,stop,work).await,
                        Some(CareWork::Daily190(work))=>this.execute_daily_one190(
                            &id,index,driver,account,admission,stop,work).await,
                        Some(CareWork::Maintenance(maintenance)) => {
                            this.execute_maintenance_one(
                                &id,
                                index,
                                driver,
                                account,
                                admission,
                                stop,
                                maintenance,
                            )
                            .await
                        }
                        Some(CareWork::ReadRecovery(work)) => {
                            this.execute_read_recovery_one(
                                &id, index, driver, account, admission, stop, work,
                            )
                            .await
                        }
                        Some(CareWork::LegacyRead(work)) => {
                            this.execute_legacy_recovery(&id, index, driver, account, admission, stop, work).await
                        }
                        Some(CareWork::StatusRead(work)) => {
                            this.execute_care_status(&id, index, driver, account, admission, stop, work).await
                        }
                        None => {
                            this.execute_one_owned(
                                &id, index, driver, account, mode, keys, admission, stop,manual_daily,
                            )
                            .await
                        }
                    }
                });
                owners.insert(worker.id(), index);
            }
            let Some(joined) = running.join_next_with_id().await else {
                break;
            };
            let (worker, clean) = match joined {
                Ok((worker, result)) => (worker, result.is_ok()),
                Err(error) => (error.id(), false),
            };
            let index = owners.remove(&worker).expect("original worker owner");
            if clean {
                returned[index] = true;
            } else {
                // A terminal row does not prove the worker returned from disconnect.
                let closed = self
                    .drain_worker(
                        &run_id,
                        index,
                        drivers[index].clone(),
                        &request.admission,
                        save_history,
                        &cancel,
                    )
                    .await;
                returned[index] = closed;
                if !closed {
                    retained.insert(index);
                    cancel.cancel();
                    let preserve=self.state.lock().map(|state|state.preserve_care_intent).unwrap_or(false);
                    if let Some(work) = care_work.as_ref().filter(|_|!preserve) {
                        if let Err(error) = work.stop() {
                            if let Ok(mut state) = self.state.lock() {
                                state.snapshot.caretaker_error = Some(error);
                            }
                        }
                    }
                }
            }
        }
        // Drain unstarted/cancelled owners too; a failed close must retain the driver.
        for (index, driver) in drivers.iter().enumerate() {
            if !retained.contains(&index) && (!returned[index] || cancel.is_cancelled()) {
                if !self
                    .drain_worker(
                        &run_id,
                        index,
                        driver.clone(),
                        &request.admission,
                        save_history,
                        &cancel,
                    )
                    .await
                {
                    retained.insert(index);
                }
            }
        }
        before_final_state();
        // All async work is drained. Accepted stops and final persistence share this state boundary.
        if let Ok(mut state) = self.state.lock() {
            if state.snapshot.run_id.as_deref() == Some(&run_id) {
                let settlement = if retained.is_empty() {
                    care_work
                        .as_ref()
                        .map(|work| work.finish(state.cancel.is_cancelled()&&!state.preserve_care_intent))
                } else {
                    None
                };
                let finished =
                    care_work.is_none() || settlement.as_ref().is_some_and(Result::is_ok);
                if let Some(settlement) = settlement {
                    match settlement {
                        Ok(()) => {
                            state.snapshot.caretaker_error = None;
                            state.snapshot.caretaker_settled =
                                matches!(care_work, Some(CareWork::Maintenance(_)|CareWork::Daily190(_)|CareWork::Exploration(_)));
                        }
                        Err(error) => state.snapshot.caretaker_error = Some(error),
                    }
                }
                if let Some(CareWork::ReadRecovery(work)) = &care_work {
                    state.snapshot.caretaker_recovered = work.recovered();
                }
                if finished {
                    state.care_work = None;
                }
                if retained.is_empty() {
                    state.snapshot.cleanup_error = None;
                }
                state.snapshot.active = false;
                state.snapshot.stopping = false;
                if retained.is_empty()
                    && (care_work.is_some()
                        || request.mode != Mode::LoginOnly
                        || !state
                            .snapshot
                            .rows
                            .iter()
                            .any(|row| row.status == Status::Connected))
                {
                    state.drivers.clear();
                }
                if let Some((id, completion)) = &state.completion {
                    if id == &run_id {
                        completion.send_replace(true);
                    }
                }
            }
        }
    }
    async fn drain_worker(
        &self,
        run_id: &str,
        index: usize,
        driver: Arc<dyn Driver>,
        admission: &ExecutionAdmission,
        save_history: bool,
        cancel: &CancellationToken,
    ) -> bool {
        let close_error = guarded_disconnect(driver).await.err();
        let closed = close_error.is_none();
        let mut unfinished = false;
        self.update(run_id, index, |row| {
            unfinished = matches!(
                row.status,
                Status::Queued | Status::Connecting | Status::Running
            );
            if unfinished {
                row.status = if cancel.is_cancelled() {
                    Status::Cancelled
                } else {
                    Status::Failed
                };
                row.detail = if cancel.is_cancelled() {
                    "已停止，未重放任务".into()
                } else {
                    "账号执行器意外结束，未重放任务".into()
                };
            } else if cancel.is_cancelled() && row.status == Status::Connected {
                row.status = Status::Cancelled;
                row.detail = "批次已停止，未执行日常".into();
            }
            if closed {
                row.connected = false;
            } else {
                row.detail.push_str("；连接收尾未完成，请重试断开连接");
            }
        });
        if let Some(error) = close_error {
            if let Ok(mut state) = self.state.lock() {
                if state.snapshot.run_id.as_deref() == Some(run_id) {
                    state.snapshot.cleanup_error = Some(error);
                }
            }
        }
        if unfinished && save_history {
            let row = self
                .state
                .lock()
                .ok()
                .and_then(|state| state.snapshot.rows.get(index).cloned());
            if let Some(row) = row {
                let (id, error) =
                    save_failure(&row.role, row.remaining, row.detail, admission).await;
                self.update(run_id, index, |row| {
                    row.history_id = id;
                    row.history_error = error;
                });
            }
        }
        closed
    }
    #[allow(clippy::too_many_arguments)]
    async fn execute_one(
        &self,
        run_id: &str,
        index: usize,
        driver: Arc<dyn Driver>,
        account: SelectedLogin,
        mode: Mode,
        keys: Vec<String>,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
    ) -> Result<(), String> {
        self.execute_one_owned(run_id,index,driver,account,mode,keys,admission,cancel,None).await
    }
    #[allow(clippy::too_many_arguments)]
    async fn execute_one_owned(
        &self,run_id:&str,index:usize,driver:Arc<dyn Driver>,account:SelectedLogin,mode:Mode,
        keys:Vec<String>,admission:ExecutionAdmission,cancel:CancellationToken,manual_daily:Option<bool>,
    )->Result<(),String>{
        self.update(run_id, index, |row| {
            row.status = Status::Connecting;
            row.detail = "登录已绑定角色".into();
        });
        let binding = account.binding().cloned().ok_or("原批次绑定角色缺失")?;
        let account_guard = account.guard().cloned();
        let outcome = async {
            account.recheck().map_err(|error| error.to_string())?;
            let state = driver.clone().connect_selected(account, cancel.clone()).await?;
            if let Some(guard) = &account_guard {
                guard.recheck().map_err(|error| error.to_string())?;
            }
            if !state.connected
                || !state.selected.as_ref().is_some_and(|role| {
                    role.rid == binding.rid
                        && role.server_id == binding.server_id
                        && role.name == binding.name
                })
            {
                return Err("连接与已绑定角色不符，未执行任务".to_owned());
            }
            if cancel.is_cancelled() {
                return Err("批次已停止，未执行任务".into());
            }
            if mode == Mode::LoginOnly {
                self.update(run_id, index, |row| {
                    row.status = Status::Connected;
                    row.connected = true;
                    row.detail = "已连接，未执行日常".into();
                });
                return Ok(());
            }
            self.update(run_id, index, |row| {
                row.status = Status::Running;
                row.connected = true;
                row.detail = format!("执行 {} 项任务", keys.len());
            });
            let batch=if mode==Mode::ManualDaily{
                let refresh=manual_daily.ok_or("批量日常缺少本次派遣选择")?;
                let observed=self.observe_task_row(admission.clone(),run_id,index,mode);
                driver.clone().run_manual_daily(state,observed,refresh,cancel.clone()).await?
            }else{
                let admission = if mode == Mode::Tasks {
                    self.observe_task_row(admission.clone(), run_id, index, mode)
                } else {
                    admission.clone()
                };
                driver.clone().run(state,keys.clone(),admission,cancel.clone()).await?
            };
            let record = Record::from_batch(&batch);
            self.update(run_id, index, |row| {
                row.status = task_batch_status(mode, &batch.results,!batch.remaining.is_empty(),
                    batch.stop_reason.is_some(),cancel.is_cancelled());
                row.detail = batch.stop_reason.clone().unwrap_or_else(|| match row.status {
                    Status::Pending => "已有请求结果待核实".into(),
                    Status::Incomplete => "已结束，仍有待办".into(),
                    _ => "所选任务已结束".into(),
                });
                row.results = record.results;
                row.remaining = batch.remaining;
                row.history_id = batch.history_id;
                row.history_error = batch.history_error;
                row.resources_queried = record.resources_queried;
            });
            Ok::<(), String>(())
        }
        .await;
        if let Err(cause) = outcome {
            let (history_id, history_error) = if matches!(mode,Mode::Tasks|Mode::ManualDaily) {
                save_failure(&binding, keys, cause.clone(), &admission).await
            } else {
                (None, None)
            };
            self.update(run_id, index, |row| {
                row.status = if cancel.is_cancelled() {
                    Status::Cancelled
                } else {
                    Status::Failed
                };
                row.detail = cause;
                row.history_id = history_id;
                row.history_error = history_error;
            });
        }
        let retain = mode == Mode::LoginOnly
            && !cancel.is_cancelled()
            && self
                .state
                .lock()
                .ok()
                .is_some_and(|state| state.snapshot.rows[index].status == Status::Connected);
        if !retain {
            driver.disconnect().await?;
            self.update(run_id, index, |row| row.connected = false);
        }
        Ok(())
    }
    pub fn stop(&self, run_id: &str) -> Result<(), String> {
        self.stop_impl(run_id, false)
    }
    pub fn stop_if_active(&self, run_id: &str) -> Result<(), String> {
        self.stop_impl(run_id, true)
    }
    fn stop_impl(&self, run_id: &str, if_active: bool) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        if state.snapshot.run_id.as_deref() != Some(run_id) {
            if if_active { return Ok(()); }
            return Err("批次已变化，请刷新后重试".into());
        }
        if !state.snapshot.active {
            if if_active { return Ok(()); }
            return Err("批次已结束，请使用断开连接".into());
        }
        if matches!(state.care_work, Some(CareWork::ReadRecovery(_))) || state
            .caretaker_turn
            .as_ref()
            .is_some_and(|turn| turn.run_id.as_deref() == Some(run_id))
        {
            if let Some(coordinator) = &state.caretaker {
                coordinator.request_stop();
            }
        }
        state.preserve_care_intent=false;
        state.snapshot.stopping = true;
        state.cancel.cancel();
        let mut cancel_error = None;
        for driver in &state.drivers {
            if let Err(error) = guarded_cancel(driver) {
                cancel_error = Some(error);
            }
        }
        state.snapshot.cleanup_error = cancel_error.clone();
        if let Some(work) = &state.care_work {
            if let Err(error) = work.stop() {
                state.snapshot.caretaker_error = Some(error.clone());
                return Err(error);
            }
        }
        cancel_error.map_or(Ok(()), Err)
    }
    pub fn begin_shutdown(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closing = true;
            let keep_enabled = state.caretaker.as_ref().is_some_and(|coordinator| {
                coordinator.begin_exit();
                coordinator.keeps_enabled_on_exit()
                    && state.caretaker_turn.as_ref().is_some_and(|turn| {
                        turn.owner == coordinator.id()
                            && turn.run_id.as_deref() == state.snapshot.run_id.as_deref()
                    })
            });
            let preserve = keep_enabled && (!state.cancel.is_cancelled() || state.preserve_care_intent);
            state.preserve_care_intent = preserve;
            if let Some(probe) = state.caretaker_turn.as_ref().and_then(|turn| turn.probe.as_ref()) {
                let _ = guarded_cancel(probe);
            }
            state.snapshot.stopping = state.snapshot.active;
            state.cancel.cancel();
            let mut cancel_error = None;
            for driver in &state.drivers {
                if let Err(error) = guarded_cancel(driver) {
                    cancel_error = Some(error);
                }
            }
            state.snapshot.cleanup_error = cancel_error;
            if let Some(work) = state.care_work.as_ref().filter(|_| !preserve) {
                if let Err(error) = work.stop() {
                    state.snapshot.caretaker_error = Some(error);
                }
            }
        }
    }
    pub async fn shutdown(&self) -> Result<(), String> {
        self.begin_shutdown();
        let caretaker = self
            .state
            .lock()
            .map_err(|_| "周期托管状态不可用")?
            .caretaker
            .as_ref()
            .cloned();
        if let Some(coordinator) = caretaker {
            self.join_caretaker_stop(coordinator).await?;
        }
        loop {
            let snapshot = self.snapshot().await;
            if !snapshot.active {
                if let Some(id) = snapshot.run_id {
                    self.disconnect_all(&id).await?;
                }
                return self.snapshot().await.caretaker_error.map_or(Ok(()), Err);
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }
    pub async fn disconnect_all(&self, run_id: &str) -> Result<(), String> {
        let (drivers, work) = {
            let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
            if state.snapshot.run_id.as_deref() != Some(run_id) {
                return Err("批次已变化，请刷新后重试".into());
            }
            if state.snapshot.active {
                return Err("请先停止批次并等待收尾".into());
            }
            if state
                .caretaker_turn
                .as_ref()
                .is_some_and(|turn| turn.run_id.as_deref() != Some(run_id))
            {
                return Err("周期托管正在查询或交接，未断开其他批次".into());
            }
            state.snapshot.active = true;
            state.snapshot.stopping = true;
            (state.drivers.clone(), state.care_work.clone())
        };
        let mut error = None;
        for (index, driver) in drivers.into_iter().enumerate() {
            match guarded_disconnect(driver).await {
                Err(cause) => error = Some(cause),
                Ok(()) => self.update(run_id, index, |row| {
                    row.connected = false;
                    if row.status == Status::Connected {
                        row.status = Status::Disconnected;
                        row.detail = "已断开，未执行日常".into();
                    }
                }),
            }
        }
        let close_error = error.clone();
        before_final_state();
        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        let settlement = if error.is_none() {
            work.as_ref()
                .map(|work| work.finish(state.cancel.is_cancelled()&&!state.preserve_care_intent))
        } else {
            None
        };
        let finished = work.is_none() || settlement.as_ref().is_some_and(Result::is_ok);
        if let Some(settlement) = settlement {
            match settlement {
                Ok(()) => {
                    state.snapshot.caretaker_error = None;
                    state.snapshot.caretaker_settled =
                        matches!(work, Some(CareWork::Maintenance(_)|CareWork::Daily190(_)|CareWork::Exploration(_)));
                }
                Err(cause) => {
                    state.snapshot.caretaker_error = Some(cause.clone());
                    error = Some(cause);
                }
            }
            if finished {
                state.care_work = None;
            }
        }
        if let Some(CareWork::ReadRecovery(work)) = &work {
            state.snapshot.caretaker_recovered = work.recovered();
        }
        state.snapshot.cleanup_error = close_error.clone();
        if close_error.is_none() {
            state.drivers.clear();
        }
        state.snapshot.active = false;
        state.snapshot.stopping = false;
        error.map_or(Ok(()), Err)
    }
    pub async fn snapshot(&self) -> Snapshot {
        let (mut snapshot, drivers) = match self.state.lock() {
            Ok(state) => (state.snapshot.clone(), state.drivers.clone()),
            Err(_) => return Snapshot::default(),
        };
        snapshot.holds_sessions = !drivers.is_empty();
        for (row, driver) in snapshot.rows.iter_mut().zip(drivers) {
            if let Ok(current) = driver.snapshot().await {
                row.phase = current.phase;
                row.connected = current.connected;
                if row.status == Status::Connected && !current.connected {
                    row.status = Status::Disconnected;
                    row.detail = "连接已断开，未重放任务".into();
                }
            }
        }
        snapshot
    }

    pub fn progress(&self) -> Result<Snapshot, String> {
        let state = self.state.lock().map_err(|_| "批次状态不可用")?;
        let mut snapshot = state.snapshot.clone();
        snapshot.holds_sessions = !state.drivers.is_empty();
        Ok(snapshot)
    }
}
impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::{gateway::Role, Channel};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::{
        sync::Semaphore,
        time::{timeout, Duration},
    };

    #[test]
    fn manual_daily_verified_skip_is_settled_only_without_outstanding_work() {
        let mut row = crate::free_rewards::ResultSummary::failure("dispatch", "已按设置关闭".into());
        row.kind = Kind::Skipped;
        row.remaining_rewards = 0;
        let rows = [row];
        assert_eq!(task_batch_status(Mode::ManualDaily, &rows, false, false, false), Status::Completed);
        assert_eq!(task_batch_status(Mode::ManualDaily, &rows, true, true, false), Status::Incomplete);
        assert_eq!(task_batch_status(Mode::Tasks, &rows, false, false, false), Status::Incomplete);
    }

    #[test]
    fn scheduler109_batch_distinguishes_preview_deferral_and_confirmed_progress_from_unknown_writes() {
        use crate::free_rewards::{Observation, ResultSummary};
        use serde_json::json;
        let task_batch_status = |rows: &[ResultSummary], remaining, stopped, cancelled| {
            task_batch_status(Mode::Tasks, rows, remaining, stopped, cancelled)
        };
        let skipped=|kind,done|ResultSummary{task:"neworder",kind,done,remaining_rewards:1,
            detail:"test".into(),evidence:vec![],observations:vec![Observation{
                label:"tier".into(),state:ObservationState::Ready,detail:"test".into(),
            }]};
        for kind in [Kind::Skipped,Kind::Queried,Kind::Deferred,Kind::Completed] {
            assert_eq!(task_batch_status(&[skipped(kind,0)],false,false,false),Status::Incomplete);
        }
        let mut queried=skipped(Kind::Queried,0);
        queried.observations[0].state=ObservationState::Pending;
        assert_eq!(task_batch_status(&[queried],false,false,false),Status::Incomplete);
        assert_eq!(task_batch_status(&[],true,false,false),Status::Incomplete);
        assert_eq!(task_batch_status(&[],false,false,false),Status::Completed);
        assert_eq!(task_batch_status(&[skipped(Kind::Deferred,1)],true,false,true),Status::Cancelled);
        for cancelled in [false,true]{
            assert_eq!(task_batch_status(&[skipped(Kind::Deferred,1),skipped(Kind::Pending,0)],true,true,cancelled),Status::Pending);
            for fact in [json!({"unknownWrite":true}),json!({"mirrorFinalizationPending":true})] {
                let mut failed=ResultSummary::failure("giftcode","test".into());
                failed.evidence.push(fact);
                assert_eq!(task_batch_status(&[failed],false,true,cancelled),Status::Pending);
            }
        }
        let mut failed=ResultSummary::failure("giftcode","test".into());
        failed.evidence.push(json!({"unknownWrite":false,"mirrorFinalizationPending":false}));
        assert_eq!(task_batch_status(&[skipped(Kind::Skipped,0),failed],true,true,false),Status::Failed);
    }

    #[derive(Default)]
    struct Counts {
        connected: AtomicUsize,
        calls: AtomicUsize,
        running: AtomicUsize,
        peak: AtomicUsize,
        runs: AtomicUsize,
        closed: AtomicUsize,
    }
    struct Fake {
        counts: Arc<Counts>,
        state: Mutex<LoginSnapshot>,
        connect_gate: Option<Arc<Semaphore>>,
        close_gate: Option<Arc<Semaphore>>,
    }
    impl Driver for Fake {
        fn connect(
            self: Arc<Self>,
            account: LoginAccount,
            cancel: CancellationToken,
        ) -> Operation<LoginSnapshot> {
            Box::pin(async move {
                self.counts.calls.fetch_add(1, Ordering::SeqCst);
                let running = self.counts.running.fetch_add(1, Ordering::SeqCst) + 1;
                self.counts.peak.fetch_max(running, Ordering::SeqCst);
                if let Some(gate) = &self.connect_gate {
                    tokio::select! {
                        permit = gate.acquire() => { permit.unwrap().forget(); },
                        _ = cancel.cancelled() => {},
                    }
                } else {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                self.counts.running.fetch_sub(1, Ordering::SeqCst);
                if cancel.is_cancelled() {
                    return Err("已停止".into());
                }
                if account.account.as_str() == "bad" {
                    return Err("模拟登录拒绝".into());
                }
                if account.account.as_str() == "panic" {
                    panic!("synthetic executor panic");
                }
                let role = account.binding.unwrap();
                let state = LoginSnapshot {
                    generation: 9,
                    connected: true,
                    phase: "idle".into(),
                    selected: Some(Role {
                        rid: role.rid + u32::from(account.account.as_str() == "wrong"),
                        server_id: role.server_id,
                        name: role.name,
                        level: 1,
                    }),
                    ..LoginSnapshot::default()
                };
                *self.state.lock().unwrap() = state.clone();
                self.counts.connected.fetch_add(1, Ordering::SeqCst);
                Ok(state)
            })
        }
        fn run(
            self: Arc<Self>,
            state: LoginSnapshot,
            keys: Vec<String>,
            _admission: ExecutionAdmission,
            _cancel: CancellationToken,
        ) -> Operation<Batch> {
            Box::pin(async move {
                self.counts.runs.fetch_add(1, Ordering::SeqCst);
                let role = state.selected.unwrap();
                let partial = role.name == "partial";
                Ok(Batch {
                    role,
                    generation: state.generation,
                    resources: None,
                    results: if partial {
                        vec![crate::free_rewards::ResultSummary::failure(
                            "gapscan",
                            "模拟只读失败".into(),
                        )]
                    } else {
                        vec![]
                    },
                    remaining: if partial {
                        keys.into_iter().skip(1).collect()
                    } else {
                        vec![]
                    },
                    stop_reason: partial.then(|| "模拟只读失败".into()),
                    history_id: Some("fixture-record".into()),
                    history_error: None,
                    inventory: None,
                    recruit180:Vec::new(),
                })
            })
        }
        fn disconnect(self: Arc<Self>) -> Operation<()> {
            Box::pin(async move {
                if let Some(gate) = &self.close_gate {
                    let permit = gate.acquire().await.unwrap();
                    permit.forget();
                }
                let mut state = self.state.lock().unwrap();
                if state.connected {
                    self.counts.connected.fetch_sub(1, Ordering::SeqCst);
                    state.connected = false;
                }
                self.counts.closed.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        }
        fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
            Box::pin(async move { Ok(self.state.lock().unwrap().clone()) })
        }
        fn cancel(&self) {}
    }
    fn setup(
        connect_gate: Option<Arc<Semaphore>>,
        close_gate: Option<Arc<Semaphore>>,
    ) -> (Controller, Arc<Counts>) {
        let counts = Arc::new(Counts::default());
        let copy = counts.clone();
        let controller = Controller::with_factory(Arc::new(move || {
            Ok(Arc::new(Fake {
                counts: copy.clone(),
                state: Mutex::new(LoginSnapshot::default()),
                connect_gate: connect_gate.clone(),
                close_gate: close_gate.clone(),
            }))
        }));
        (controller, counts)
    }
    fn request(folder: &std::path::Path, count: usize, mode: Mode) -> Request {
        let store = crate::settings::Store::new(folder.join("settings.protected"));
        let saved = store.snapshot().unwrap();
        Request {
            accounts: BatchSelection::fixture((0..count)
                .map(|index| {
                    let role = Binding {
                        rid: index as u32 + 1,
                        server_id: "ns_300".into(),
                        name: format!("Fixture{index}"),
                    };
                    let account = format!("fixture{index}");
                    (
                        Summary {
                            id: uuid::Uuid::new_v4().to_string(),
                            account: account.clone(),
                            channel: Channel::Gjx,
                            note: "".into(),
                            enabled: true,
                            primary_role: Some(role.clone()),
                            has_password: true,
                        },
                        LoginAccount {
                            account: zeroize::Zeroizing::new(account),
                            password: zeroize::Zeroizing::new("fixture-password".into()),
                            channel: Channel::Gjx,
                            binding: Some(role),
                        },
                    )
                })
                .collect()),
            mode,
            concurrency: 12,
            keys: if mode == Mode::Tasks {
                vec!["gapscan".into(), "resources".into()]
            } else {
                vec![]
            },
            admission: ExecutionAdmission::load(
                &store,
                saved.revision.as_deref(),
                &folder.join("free-rewards-v1.sqlite3"),
            )
            .unwrap(),
        }
    }
    async fn finished(controller: &Controller) -> Snapshot {
        timeout(Duration::from_secs(5), async {
            loop {
                let state = controller.snapshot().await;
                if !state.active {
                    return state;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn confirmed_selection_is_persisted_before_the_original_batch_starts() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let store = crate::settings::Store::new(root.join("settings.protected"));
        let journal = root.join("free-rewards-v1.sqlite3");
        let (controller, counts) = setup(None, None);
        let original = || request(root, 1, Mode::Tasks);
        assert!(controller.start_confirmed_tasks(original(), |_, _, _, _| Err("changed".into())).is_err());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
        assert!(controller.progress().unwrap().run_id.is_none());

        let keys = original().keys;
        controller.start_confirmed_tasks(original(), |accounts, submitted, before, previous| {
            assert!(previous.is_none());
            assert_eq!(submitted, keys);
            assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
            let saved = store.remember_task_selection(before.settings_revision(), submitted,
                || accounts.recheck().map_err(|error| error.to_string()))?;
            assert_eq!(store.snapshot()?.selected, keys);
            ExecutionAdmission::load(&store, saved.revision.as_deref(), &journal)
        }).unwrap();
        let result = finished(&controller).await;
        assert_eq!(result.keys, keys);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn twelve_workers_connect_every_account_without_running_daily_tasks() {
        let folder = tempfile::tempdir().unwrap();
        let (controller, counts) = setup(None, None);
        let id = controller
            .start(request(folder.path(), 16, Mode::LoginOnly))
            .unwrap();
        let state = finished(&controller).await;
        assert_eq!(state.rows.len(), 16);
        assert!(state
            .rows
            .iter()
            .all(|row| row.status == Status::Connected && row.connected));
        assert_eq!(counts.peak.load(Ordering::SeqCst), 12);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 16);
        assert!(controller
            .start(request(folder.path(), 1, Mode::Tasks))
            .is_err());
        controller.disconnect_all(&id).await.unwrap();
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert!(controller
            .snapshot()
            .await
            .rows
            .iter()
            .all(|row| row.status == Status::Disconnected));
        assert!(!folder.path().join("run-history-v1.sqlite3").exists());
    }
    #[tokio::test]
    async fn stop_prevents_queued_accounts_and_waits_for_connection_cleanup() {
        let folder = tempfile::tempdir().unwrap();
        let connect = Arc::new(Semaphore::new(0));
        let close = Arc::new(Semaphore::new(0));
        let (controller, counts) = setup(Some(connect), Some(close.clone()));
        let id = controller
            .start(request(folder.path(), 16, Mode::LoginOnly))
            .unwrap();
        timeout(Duration::from_secs(2), async {
            while counts.calls.load(Ordering::SeqCst) < 12 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        controller.stop(&id).unwrap();
        assert!(controller.snapshot().await.stopping);
        assert!(controller
            .start(request(folder.path(), 1, Mode::LoginOnly))
            .is_err());
        assert!(controller.disconnect_all(&id).await.is_err());
        close.add_permits(100);
        let state = finished(&controller).await;
        assert_eq!(counts.calls.load(Ordering::SeqCst), 12);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        assert!(state
            .rows
            .iter()
            .all(|row| row.status == Status::Cancelled && !row.connected));
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert!(!state.stopping);
    }
    #[tokio::test]
    async fn invalid_mixed_plan_and_bad_accounts_are_rejected_before_login() {
        let folder = tempfile::tempdir().unwrap();
        let (controller, counts) = setup(None, None);
        for case in 0..8 {
            let mut plan = request(folder.path(), 2, Mode::Tasks);
            match case {
                0 => plan.keys.push("recruit".into()),
                1 => plan.accounts[0].0.enabled = false,
                2 => plan.accounts[0].1.binding = None,
                3 => plan.concurrency = 13,
                4 => plan.keys.clear(),
                5 => plan.accounts[1].0.id = plan.accounts[0].0.id.clone(),
                6 => plan.keys = vec!["sign".into()],
                _ => plan.mode = Mode::LoginOnly,
            }
            assert!(controller.start(plan).is_err());
        }
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
        assert!(!controller.snapshot().await.active);
    }

    #[tokio::test]
    async fn dispatch_public_last_of_twelve_legacy_fence_stops_every_login() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&serde_json::json!({"dispatch":{"max_orders":3}})).unwrap(),
        )
        .unwrap();
        std::fs::write(
            source.join("unattended_settings.json"),
            serde_json::to_vec(&crate::care::defaults()).unwrap(),
        )
        .unwrap();
        let store = crate::settings::Store::new(folder.path().join("settings.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        let (controller, counts) = setup(None, None);
        let mut plan = request(folder.path(), 12, Mode::Tasks);
        plan.keys = vec!["dispatch".into(), "resources".into()];
        plan.admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &folder.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let identity = crate::spending::identity("fixture11", "gjx", 12, "ns_300").unwrap();
        let bytes = serde_json::to_vec(&serde_json::json!({"schema":1,"enabled":false,"roles":{
            (identity):{"daily_blocked":{"dispatch":"unknown final account"}}
        }}))
        .unwrap();
        let path = source.join("unattended.json");
        std::fs::write(&path, &bytes).unwrap();
        assert!(controller.start(plan).is_err());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        assert!(!controller.snapshot().await.active);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        assert!(!folder.path().join("run-history-v1.sqlite3").exists());
        assert!(!folder.path().join("free-rewards-v1.sqlite3").exists());
    }
    fn rename(request: &mut Request, index: usize, name: &str) {
        request.accounts[index].0.account = name.into();
        *request.accounts[index].1.account = name.into();
    }
    #[tokio::test]
    async fn wrong_role_and_login_failure_are_persisted_without_task_replay() {
        let folder = tempfile::tempdir().unwrap();
        let (controller, counts) = setup(None, None);
        let mut plan = request(folder.path(), 3, Mode::Tasks);
        rename(&mut plan, 0, "wrong");
        rename(&mut plan, 1, "bad");
        controller.start(plan).unwrap();
        let state = finished(&controller).await;
        assert_eq!(state.rows[0].status, Status::Failed);
        assert_eq!(state.rows[1].status, Status::Failed);
        assert_eq!(state.rows[2].status, Status::Completed);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 1);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 3);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        let history = crate::history::Store::new(&folder.path().join("run-history-v1.sqlite3"))
            .list(&crate::history::Query {
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(history.total, 2);
        assert!(history
            .rows
            .iter()
            .all(|row| row.remaining.len() == 2 && row.stop_reason.is_some()));
        assert_eq!(state.rows[0].remaining.len(), 2);
        assert!(state.rows[0].history_id.is_some());
        assert!(!serde_json::to_string(&state)
            .unwrap()
            .contains("fixture-password"));
    }
    #[tokio::test]
    async fn partial_results_and_remaining_tasks_survive_other_accounts_finishing() {
        let folder = tempfile::tempdir().unwrap();
        let (controller, counts) = setup(None, None);
        let mut plan = request(folder.path(), 2, Mode::Tasks);
        plan.accounts[0].0.primary_role.as_mut().unwrap().name = "partial".into();
        plan.accounts[0].1.binding.as_mut().unwrap().name = "partial".into();
        controller.start(plan).unwrap();
        let state = finished(&controller).await;
        assert_eq!(state.rows[0].status, Status::Failed);
        assert_eq!(state.rows[0].results.len(), 1);
        assert_eq!(state.rows[0].remaining, vec!["resources"]);
        assert_eq!(state.rows[1].status, Status::Completed);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 2);
    }
    #[tokio::test]
    async fn stale_controls_cannot_stop_or_disconnect_a_new_run() {
        let folder = tempfile::tempdir().unwrap();
        let (controller, _) = setup(None, None);
        let old = controller
            .start(request(folder.path(), 1, Mode::Tasks))
            .unwrap();
        finished(&controller).await;
        let new = controller
            .start(request(folder.path(), 1, Mode::LoginOnly))
            .unwrap();
        assert!(controller.stop(&old).is_err());
        assert!(controller.disconnect_all(&old).await.is_err());
        let state = finished(&controller).await;
        assert_eq!(state.run_id.as_deref(), Some(new.as_str()));
        assert!(state.rows[0].connected);
        controller.disconnect_all(&new).await.unwrap();
    }
    #[tokio::test]
    async fn worker_panic_does_not_strand_active_state_or_other_jobs() {
        let folder = tempfile::tempdir().unwrap();
        let (controller, counts) = setup(None, None);
        let mut plan = request(folder.path(), 2, Mode::Tasks);
        rename(&mut plan, 0, "panic");
        controller.start(plan).unwrap();
        let state = finished(&controller).await;
        assert_eq!(state.rows[0].status, Status::Failed);
        assert_eq!(state.rows[1].status, Status::Completed);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 1);
    }
    #[tokio::test]
    async fn shutdown_waits_for_cleanup_and_never_accepts_a_new_batch() {
        let folder = tempfile::tempdir().unwrap();
        let gate = Arc::new(Semaphore::new(0));
        let close = Arc::new(Semaphore::new(0));
        let (controller, counts) = setup(Some(gate), Some(close.clone()));
        controller
            .start(request(folder.path(), 2, Mode::LoginOnly))
            .unwrap();
        while counts.calls.load(Ordering::SeqCst) < 2 {
            tokio::task::yield_now().await;
        }
        let worker = controller.clone();
        let shutdown = tokio::spawn(async move { worker.shutdown().await });
        tokio::task::yield_now().await;
        assert!(controller
            .start(request(folder.path(), 1, Mode::LoginOnly))
            .is_err());
        assert!(!shutdown.is_finished());
        close.add_permits(20);
        shutdown.await.unwrap().unwrap();
        assert!(!controller.snapshot().await.active);
        assert!(!controller.snapshot().await.holds_sessions);
        assert!(controller
            .start(request(folder.path(), 1, Mode::Tasks))
            .is_err());
    }

    fn rejected_before_factory(plan: Request) {
        let factories = Arc::new(AtomicUsize::new(0));
        let calls = factories.clone();
        let controller = Controller::with_factory(Arc::new(move || {
            calls.fetch_add(1, Ordering::SeqCst);
            Err("rejected requests must not construct a driver".into())
        }));
        assert!(controller.start(plan).is_err());
        assert_eq!(factories.load(Ordering::SeqCst), 0);
        assert!(!controller.state.lock().unwrap().snapshot.active);
    }

    #[cfg(windows)]
    fn imported_request(
        params: serde_json::Value,
        count: usize,
        mode: Mode,
    ) -> (
        tempfile::TempDir,
        tempfile::TempDir,
        crate::settings::Store,
        crate::settings::Snapshot,
        Request,
    ) {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
        let store = crate::settings::Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let mut plan = request(destination.path(), count, mode);
        plan.admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        (source, destination, store, saved, plan)
    }

    #[cfg(windows)]
    #[test]
    fn economic_missing_legacy_source_refuses_before_factory_creation() {
        let folder = tempfile::tempdir().unwrap();
        let store = crate::settings::Store::new(folder.path().join("settings.protected"));
        let saved = store
            .save_task(
                None,
                "donate",
                serde_json::json!({"do_donate":true,"claim":false}),
            )
            .unwrap();
        let mut plan = request(folder.path(), 1, Mode::Tasks);
        plan.admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &folder.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        plan.keys = vec!["donate".into()];
        let refusal = plan.selected_economic().err().unwrap();
        assert_eq!(plan.validate().unwrap_err(), refusal);
        rejected_before_factory(plan);
        assert!(!folder.path().join("free-rewards-v1.sqlite3").exists());
        assert!(!folder.path().join("diamond_spending.sqlite3").exists());
        assert!(!folder.path().join("run-history-v1.sqlite3").exists());
    }

    #[cfg(windows)]
    #[test]
    fn malformed_original_donation_rows_refuse_before_factory_creation() {
        for row in [
            serde_json::json!(null),
            serde_json::json!({"do_donate":false,"donate":"invalid","claim":false}),
            serde_json::json!({"do_donate":false,"types":[2],"dry_run":true}),
            serde_json::json!({"donate":true,"types":[true]}),
        ] {
            let (source, destination, _store, _saved, mut plan) =
                imported_request(serde_json::json!({"donate":row}), 1, Mode::Tasks);
            let original = std::fs::read(source.path().join("task_params.json")).unwrap();
            let protected = std::fs::read(destination.path().join("settings.protected")).unwrap();
            plan.keys = vec!["gapscan".into(), "donate".into()];
            let refusal = plan.selected_economic().err().unwrap();
            assert_eq!(plan.validate().unwrap_err(), refusal);
            rejected_before_factory(plan);
            assert_eq!(
                std::fs::read(source.path().join("task_params.json")).unwrap(),
                original
            );
            assert_eq!(
                std::fs::read(destination.path().join("settings.protected")).unwrap(),
                protected
            );
            assert!(!source.path().join("unattended.lock").exists());
            assert!(!source.path().join("diamond_spending.sqlite3").exists());
            assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
        }
    }

    #[test]
    fn fast_aliases_and_unmigrated_mixed_tasks_remain_blocked_before_factory() {
        let folder = tempfile::tempdir().unwrap();
        for key in ["fx_guilddonate", "fx_equip", "unknown-task"] {
            let mut plan = request(folder.path(), 1, Mode::Tasks);
            plan.keys = vec!["gapscan".into(), key.into()];
            assert!(!crate::tasks::ENABLED.contains(&key));
            rejected_before_factory(plan);
        }
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn unselected_invalid_donation_is_lazy_for_login_only_and_free_tasks() {
        for mode in [Mode::LoginOnly, Mode::Tasks] {
            let (source, destination, _store, _saved, plan) = imported_request(
                serde_json::json!({"donate":{"do_donate":false,"donate":"invalid","types":[2]}}),
                1,
                mode,
            );
            let original = std::fs::read(source.path().join("task_params.json")).unwrap();
            let protected = std::fs::read(destination.path().join("settings.protected")).unwrap();
            let (controller, counts) = setup(None, None);
            let id = controller.start(plan).unwrap();
            let state = finished(&controller).await;
            if mode == Mode::LoginOnly {
                assert_eq!(state.rows[0].status, Status::Connected);
                assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
                controller.disconnect_all(&id).await.unwrap();
            } else {
                assert_eq!(state.rows[0].status, Status::Completed);
                assert_eq!(counts.runs.load(Ordering::SeqCst), 1);
            }
            assert_eq!(
                std::fs::read(source.path().join("task_params.json")).unwrap(),
                original
            );
            assert_eq!(
                std::fs::read(destination.path().join("settings.protected")).unwrap(),
                protected
            );
            assert!(!source.path().join("unattended.lock").exists());
            assert!(!source.path().join("diamond_spending.sqlite3").exists());
            assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
        }
    }

    #[cfg(windows)]
    #[test]
    fn revision_drift_after_original_selection_refuses_before_factory_creation() {
        let (source, destination, store, saved, mut plan) = imported_request(
            serde_json::json!({"donate":{"donate":true,"claim":false,"dry_run":true}}),
            1,
            Mode::Tasks,
        );
        plan.keys = vec!["gapscan".into(), "donate".into()];
        let selected = plan.selected_economic().unwrap();
        assert!(plan.admission.recheck_selected_settings(&selected).is_ok());
        let later = store
            .save_task(
                saved.revision.as_deref(),
                "donate",
                serde_json::json!({"do_donate":false}),
            )
            .unwrap();
        assert_ne!(saved.revision, later.revision);
        assert!(plan.admission.recheck_selected_settings(&selected).is_err());
        let refusal = plan.selected_economic().err().unwrap();
        assert_eq!(plan.validate().unwrap_err(), refusal);
        rejected_before_factory(plan);
        assert!(!source.path().join("unattended.lock").exists());
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
        assert!(!destination.path().join("run-history-v1.sqlite3").exists());
    }

    #[test]
    fn request_admission_clones_share_origin_but_independent_loads_do_not() {
        let folder = tempfile::tempdir().unwrap();
        let mut plan = request(folder.path(), 1, Mode::Tasks);
        plan.keys = vec!["equipmake".into()];
        let selected = plan.selected_economic().unwrap();
        let cloned = plan.admission.clone();
        assert!(cloned.recheck_selected_settings(&selected).is_ok());
        let foreign = ExecutionAdmission::load(
            &crate::settings::Store::new(folder.path().join("settings.protected")),
            None,
            &folder.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        assert!(foreign.recheck_selected_settings(&selected).is_err());
        let foreign_selection = foreign.select(&["equipmake".to_owned()]).unwrap();
        assert!(plan
            .admission
            .recheck_selected_settings(&foreign_selection)
            .is_err());
        assert!(plan.validate().is_ok());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn batch_selection_preserves_original_alias_current_false_empty_types_and_dry_flags() {
        use crate::{
            economic_callers::EconomicRequest, economic_options::DonationTypes,
            legacy_admission::EconomicTask,
        };
        for (row, requested, coin, claim, dry) in [
            (
                serde_json::json!({"donate":true,"types":[1],"claim":false}),
                true,
                true,
                false,
                false,
            ),
            (
                serde_json::json!({"do_donate":false,"donate":true,"claim":false}),
                false,
                true,
                false,
                false,
            ),
            (
                serde_json::json!({"donate":true,"types":[],"claim":false}),
                true,
                false,
                false,
                false,
            ),
            (
                serde_json::json!({"donate":true,"types":[1],"claim":true,"dry_run":true}),
                true,
                true,
                true,
                true,
            ),
        ] {
            let (source, destination, _store, _saved, mut plan) =
                imported_request(serde_json::json!({"donate":row}), 1, Mode::Tasks);
            let original = std::fs::read(source.path().join("task_params.json")).unwrap();
            let protected = std::fs::read(destination.path().join("settings.protected")).unwrap();
            plan.keys = vec!["donate".into()];
            let selected = plan.selected_economic().unwrap();
            let Some(EconomicRequest::Donation(options)) = selected.request(EconomicTask::Donation)
            else {
                panic!("original donation options missing");
            };
            assert_eq!(options.requested_donation(), requested);
            assert_eq!(options.types() == DonationTypes::CoinOnly, coin);
            assert_eq!(options.claim(), claim);
            assert_eq!(options.dry_run(), dry);
            assert_eq!(
                std::fs::read(source.path().join("task_params.json")).unwrap(),
                original
            );
            assert_eq!(
                std::fs::read(destination.path().join("settings.protected")).unwrap(),
                protected
            );
            assert!(!source.path().join("unattended.lock").exists());
            assert!(!source.path().join("diamond_spending.sqlite3").exists());
        }
    }

    struct AdmittedFake {
        inner: Arc<Fake>,
        selected: crate::economic_callers::EconomicSelection,
        prefix_started: Option<Arc<Semaphore>>,
    }

    impl Driver for AdmittedFake {
        fn connect(
            self: Arc<Self>,
            account: LoginAccount,
            cancel: CancellationToken,
        ) -> Operation<LoginSnapshot> {
            self.inner.clone().connect(account, cancel)
        }
        fn run(
            self: Arc<Self>,
            state: LoginSnapshot,
            keys: Vec<String>,
            admission: ExecutionAdmission,
            cancel: CancellationToken,
        ) -> Operation<Batch> {
            Box::pin(async move {
                admission.recheck_selected_settings(&self.selected)?;
                if state.selected.as_ref().unwrap().name != "confirmed-prefix" {
                    return self.inner.clone().run(state, keys, admission, cancel).await;
                }
                self.inner.counts.runs.fetch_add(1, Ordering::SeqCst);
                if let Some(started) = &self.prefix_started {
                    started.add_permits(1);
                    cancel.cancelled().await;
                }
                Ok(Batch {
                    role: state.selected.unwrap(),
                    generation: state.generation,
                    resources: None,
                    results: vec![crate::free_rewards::ResultSummary {
                        task: "donate",
                        kind: Kind::Failed,
                        done: 1,
                        remaining_rewards: 1,
                        detail: "synthetic confirmed prefix; tail stopped".into(),
                        evidence: vec![],
                        observations: vec![],
                    }],
                    remaining: keys.into_iter().skip(1).collect(),
                    stop_reason: Some("synthetic confirmed prefix; tail stopped".into()),
                    history_id: Some("synthetic-prefix-record".into()),
                    history_error: None,
                    inventory: None,
                    recruit180:Vec::new(),
                })
            })
        }
        fn disconnect(self: Arc<Self>) -> Operation<()> {
            self.inner.clone().disconnect()
        }
        fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
            self.inner.clone().snapshot()
        }
        fn cancel(&self) {
            self.inner.cancel();
        }
    }

    fn admitted_setup(
        selected: crate::economic_callers::EconomicSelection,
        prefix_started: Option<Arc<Semaphore>>,
    ) -> (Controller, Arc<Counts>) {
        let counts = Arc::new(Counts::default());
        let copy = counts.clone();
        let controller = Controller::with_factory(Arc::new(move || {
            Ok(Arc::new(AdmittedFake {
                inner: Arc::new(Fake {
                    counts: copy.clone(),
                    state: Mutex::new(LoginSnapshot::default()),
                    connect_gate: None,
                    close_gate: None,
                }),
                selected: selected.clone(),
                prefix_started: prefix_started.clone(),
            }))
        }));
        (controller, counts)
    }

    #[tokio::test]
    async fn every_fake_worker_receives_a_clone_of_the_same_original_admission() {
        let folder = tempfile::tempdir().unwrap();
        let plan = request(folder.path(), 2, Mode::Tasks);
        let selected = plan.admission.select(&["equipmake".to_owned()]).unwrap();
        let (controller, counts) = admitted_setup(selected, None);
        controller.start(plan).unwrap();
        let state = finished(&controller).await;
        assert!(state.rows.iter().all(|row| row.status == Status::Completed));
        assert_eq!(counts.calls.load(Ordering::SeqCst), 2);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 2);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn failed_confirmed_prefix_is_retained_while_another_fake_role_completes() {
        let folder = tempfile::tempdir().unwrap();
        let mut plan = request(folder.path(), 2, Mode::Tasks);
        plan.accounts[0].0.primary_role.as_mut().unwrap().name = "confirmed-prefix".into();
        plan.accounts[0].1.binding.as_mut().unwrap().name = "confirmed-prefix".into();
        let selected = plan.admission.select(&["equipmake".to_owned()]).unwrap();
        let (controller, counts) = admitted_setup(selected, None);
        controller.start(plan).unwrap();
        let state = finished(&controller).await;
        assert_eq!(state.rows[0].status, Status::Failed);
        assert_eq!(state.rows[0].results.len(), 1);
        assert_eq!(state.rows[0].results[0].done, 1);
        assert_eq!(state.rows[0].results[0].kind, Kind::Failed);
        assert_eq!(state.rows[0].results[0].remaining_rewards, 1);
        assert_eq!(state.rows[0].remaining, vec!["resources"]);
        assert_eq!(
            state.rows[0].history_id.as_deref(),
            Some("synthetic-prefix-record")
        );
        assert_eq!(state.rows[1].status, Status::Completed);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 2);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert!(!controller.state.lock().unwrap().cancel.is_cancelled());
    }

    #[tokio::test]
    async fn independently_cancelled_role_retains_prefix_without_stopping_another_fake() {
        let folder = tempfile::tempdir().unwrap();
        let mut plan = request(folder.path(), 2, Mode::Tasks);
        plan.accounts[0].0.primary_role.as_mut().unwrap().name = "confirmed-prefix".into();
        plan.accounts[0].1.binding.as_mut().unwrap().name = "confirmed-prefix".into();
        let selected = plan.admission.select(&["equipmake".to_owned()]).unwrap();
        let started = Arc::new(Semaphore::new(0));
        let (controller, counts) = admitted_setup(selected, Some(started.clone()));
        let run_id = "independent-role-cancel";
        controller.state.lock().unwrap().snapshot = Snapshot {
            run_id: Some(run_id.into()),
            mode: Some(Mode::Tasks),
            rows: plan
                .accounts
                .iter()
                .map(|(summary, account)| Row {
                    id: summary.id.clone(),
                    account: summary.account.clone(),
                    channel: summary.channel,
                    role: account.binding.clone().unwrap(),
                    status: Status::Queued,
                    phase: "idle".into(),
                    connected: false,
                    detail: String::new(),
                    results: vec![],
                    steps: vec![],
                    remaining: plan.keys.clone(),
                    history_id: None,
                    history_error: None,
                    resources_queried: 0,
                })
                .collect(),
            ..Snapshot::default()
        };
        let first_cancel = CancellationToken::new();
        let second_cancel = CancellationToken::new();
        let mut workers = Vec::new();
        for (index, (_, account)) in plan.accounts.into_iter().enumerate() {
            let service = controller.clone();
            let driver = (controller.factory)().unwrap();
            let keys = plan.keys.clone();
            let admission = plan.admission.clone();
            let cancel = if index == 0 {
                first_cancel.clone()
            } else {
                second_cancel.clone()
            };
            workers.push(tokio::spawn(async move {
                service
                    .execute_one(
                        run_id,
                        index,
                        driver,
                        account,
                        Mode::Tasks,
                        keys,
                        admission,
                        cancel,
                    )
                    .await
                    .unwrap();
            }));
        }
        timeout(Duration::from_secs(2), started.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
        first_cancel.cancel();
        for worker in workers {
            timeout(Duration::from_secs(2), worker)
                .await
                .unwrap()
                .unwrap();
        }
        let state = controller.snapshot().await;
        assert_eq!(state.rows[0].status, Status::Cancelled);
        assert_eq!(state.rows[0].results.len(), 1);
        assert_eq!(state.rows[0].results[0].done, 1);
        assert_eq!(state.rows[0].results[0].kind, Kind::Failed);
        assert_eq!(state.rows[0].results[0].remaining_rewards, 1);
        assert_eq!(state.rows[0].remaining, vec!["resources"]);
        assert_eq!(
            state.rows[0].history_id.as_deref(),
            Some("synthetic-prefix-record")
        );
        assert_eq!(state.rows[1].status, Status::Completed);
        assert!(!second_cancel.is_cancelled());
        assert!(!controller.state.lock().unwrap().cancel.is_cancelled());
        assert_eq!(counts.runs.load(Ordering::SeqCst), 2);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert_eq!(counts.closed.load(Ordering::SeqCst), 2);
    }

    #[cfg(windows)]
    include!("batch_tower_public_tests.rs");
    #[cfg(windows)]
    include!("batch_equipment_public36_tests.rs");
    #[cfg(windows)]
    include!("batch_date_public38_tests.rs");
    #[cfg(windows)]
    include!("batch_quickbattle_public39_tests.rs");
    #[cfg(windows)]
    mod account_source {
        include!("batch_accounts30_tests.rs");
    }
    include!("batch_battlepass_public40_tests.rs");
    #[cfg(windows)]
    mod festivalclaim_native {include!("batch_festivalclaim_tests.rs");}
    #[cfg(windows)]
    mod caretaker {
        include!("batch_maintenance_tests.rs");
        include!("batch_maintenance_accounts30_tests.rs");
        include!("batch_read_recovery_tests.rs");
    }
}
