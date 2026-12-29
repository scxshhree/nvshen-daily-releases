//! Single-owner update controller. Its errors never alter game/login policy.
use super::{Architecture, StagedUpdate, VerifiedUpdate};
use serde::Serialize;
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, String>;
pub type UpdateFuture<T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'static>>;
pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;
pub trait Driver: Send + Sync {
    fn check(&self, cancel: CancellationToken) -> UpdateFuture<Option<VerifiedUpdate>>;
    fn stage(
        &self,
        update: VerifiedUpdate,
        cancel: CancellationToken,
        progress: Progress,
    ) -> UpdateFuture<StagedUpdate>;
    fn launch(&self, staged: &StagedUpdate, restart: bool) -> Result<PathBuf>;
}
struct NativeDriver {
    target: PathBuf,
}

// A mobile app must never select or launch a Windows EXE update artifact. Keep
// the same observable controller and clean shutdown, without resolving an EXE
// path, contacting the desktop update endpoint or creating a staged package.
#[cfg(any(target_os="android",target_os="ios",test))]
struct MobileUnavailable;
#[cfg(any(target_os="android",target_os="ios",test))]
impl Driver for MobileUnavailable {
    fn check(&self,_cancel:CancellationToken)->UpdateFuture<Option<VerifiedUpdate>>{
        Box::pin(async{Err("移动版安装更新尚未接入，未查询或下载桌面EXE".into())})
    }
    fn stage(&self,_update:VerifiedUpdate,_cancel:CancellationToken,_progress:Progress)->UpdateFuture<StagedUpdate>{
        Box::pin(async{Err("移动版未授权暂存桌面EXE".into())})
    }
    fn launch(&self,_staged:&StagedUpdate,_restart:bool)->Result<PathBuf>{Err("移动版未授权启动桌面更新助手".into())}
}
impl Driver for NativeDriver {
    fn check(&self, cancel: CancellationToken) -> UpdateFuture<Option<VerifiedUpdate>> {
        let target = self.target.clone();
        Box::pin(async move { super::download::check_update_for_target(&target, &cancel).await })
    }
    fn stage(
        &self,
        update: VerifiedUpdate,
        cancel: CancellationToken,
        progress: Progress,
    ) -> UpdateFuture<StagedUpdate> {
        let target = self.target.clone();
        Box::pin(async move {
            super::download::stage_update_observed(&update, &target, &cancel, progress).await
        })
    }
    fn launch(&self, staged: &StagedUpdate, restart: bool) -> Result<PathBuf> {
        super::launch_after_exit(staged, restart)
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Current,
    Checking,
    Available,
    Downloading,
    Staged,
    Cancelled,
    Error,
    Prepared,
    ShuttingDown,
    AwaitingExit,
    RestartRequired,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    pub build: String,
    pub sequence: u64,
    pub size: u64,
    pub sha256: String,
    pub notes: String,
    pub architecture: Architecture,
    pub required: bool,
    pub rollback: bool,
    pub minimum_sequence: u64,
    pub allow_rollback: bool,
    #[serde(serialize_with = "serialize_policy_revision")]
    pub policy_revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub android_version_code: Option<u64>,
}
fn serialize_policy_revision<S: serde::Serializer>(
    revision: &u64, serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    if *revision <= (1_u64 << 53) - 1 {
        serializer.serialize_u64(*revision)
    } else {
        serializer.collect_str(revision)
    }
}
impl From<&VerifiedUpdate> for Release {
    fn from(update: &VerifiedUpdate) -> Self {
        let release = update.manifest();
        Self {
            version: release.version.clone(),
            build: release.build.clone(),
            sequence: release.sequence,
            size: release.size,
            sha256: release.sha256.clone(),
            notes: release.notes.clone(),
            architecture: update.architecture(),
            required: update.required(),
            rollback: update.rollback(),
            minimum_sequence: update.minimum_sequence(),
            allow_rollback: update.allows_rollback(),
            policy_revision: update.policy_revision(),
            android_version_code: update.android_version_code(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Orders actual observations within one original controller lifetime.
    /// This is a view sequence, never an install authority or a wire argument.
    pub observation: u64,
    pub generation: u64,
    pub phase: Phase,
    pub busy: bool,
    pub cancel_requested: bool,
    pub installed_sequence: u64,
    pub release: Option<Release>,
    pub downloaded: u64,
    pub total: u64,
    pub error: Option<String>,
    pub next_check_at: Option<i64>,
}
struct Active {
    id: u64,
    cancel: CancellationToken,
    done: watch::Sender<bool>,
}
struct State {
    snapshot: Snapshot,
    available: Option<VerifiedUpdate>,
    staged: Option<StagedUpdate>,
    active: Option<Active>,
    prepared: Option<u64>,
    closed: bool,
}
struct Inner {
    state: Mutex<State>,
    driver: Arc<dyn Driver>,
    stop: CancellationToken,
}
#[derive(Clone)]
pub struct Controller(Arc<Inner>);
pub struct InstallTicket {
    owner: std::sync::Weak<Inner>,
    generation: u64,
    staged: StagedUpdate,
    restart: bool,
    policy_revision: u64,
    android_version_code: Option<u64>,
}
impl InstallTicket {
    /// Called during normal desktop shutdown with its actual protected Store.
    pub fn bind_workspace_source(
        &self, store: &crate::settings::Store, guard: &crate::settings::GuildbossReplacementGuard,
        root: &Path,
    ) -> Result<()> {
        super::apply::bind_workspace_source(&self.staged, store, guard, root)
    }
    #[cfg(target_os = "android")]
    pub fn android_candidate(&self) -> Result<super::android::Candidate> {
        Ok(super::android::Candidate {
            sequence: self.staged.sequence,
            sha256: self.staged.sha256.clone(),
            policy_revision: self.policy_revision,
            version_code: self.android_version_code.ok_or("没有已验证的 APK 更新")?,
        })
    }
}
impl Drop for InstallTicket {
    fn drop(&mut self) {
        let Some(owner) = self.owner.upgrade() else { return };
        let Ok(mut state) = owner.state.lock() else { return };
        if !state.closed && state.prepared == Some(self.generation) {
            state.prepared = None;
            state.snapshot.phase = Phase::Staged;
        }
    }
}
struct Operation {
    id: u64,
    cancel: CancellationToken,
    done: watch::Sender<bool>,
    owner: std::sync::Weak<Inner>,
}
impl Drop for Operation {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(owner) = self.owner.upgrade() {
            if let Ok(mut state) = owner.state.lock() {
                if state
                    .active
                    .as_ref()
                    .is_some_and(|active| active.id == self.id)
                {
                    state.active = None;
                    state.snapshot.busy = false;
                    state.snapshot.phase = if state.closed {
                        Phase::ShuttingDown
                    } else {
                        Phase::Cancelled
                    };
                }
            }
        }
        self.done.send_replace(true);
    }
}
impl Controller {
    #[cfg(any(target_os="android",target_os="ios",test))]
    pub fn mobile_unavailable() -> Result<Self> {
        // An APK without release metadata may still open local data.
        #[cfg(target_os = "android")]
        let installed = super::build_sequence().unwrap_or(1);
        #[cfg(not(target_os = "android"))]
        let installed = super::build_sequence()?;
        Self::with_driver(Arc::new(MobileUnavailable), installed)
    }
    pub fn native() -> Result<Self> {
        let target = super::canonical_exe(&std::env::current_exe().map_err(|e| e.to_string())?)?;
        Self::with_driver(Arc::new(NativeDriver { target }), super::build_sequence()?)
    }
    pub fn with_driver(driver: Arc<dyn Driver>, installed_sequence: u64) -> Result<Self> {
        if installed_sequence == 0 {
            return Err("更新控制器版本无效".into());
        }
        Ok(Self(Arc::new(Inner {
            driver,
            stop: CancellationToken::new(),
            state: Mutex::new(State {
                snapshot: Snapshot {
                    observation: 0,
                    generation: 0,
                    phase: Phase::Idle,
                    busy: false,
                    cancel_requested: false,
                    installed_sequence,
                    release: None,
                    downloaded: 0,
                    total: 0,
                    error: None,
                    next_check_at: None,
                },
                available: None,
                staged: None,
                active: None,
                prepared: None,
                closed: false,
            }),
        })))
    }
    fn state(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.0.state.lock().map_err(|_| "更新状态不可用".into())
    }
    fn observe(state: &mut State) -> Result<Snapshot> {
        state.snapshot.observation = state.snapshot.observation.checked_add(1)
            .ok_or("更新状态观察轮次溢出，请重新启动程序")?;
        Ok(state.snapshot.clone())
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let mut state = self.state()?;
        Self::observe(&mut state)
    }
    fn begin(&self, phase: Phase, expected: Option<u64>) -> Result<Operation> {
        let mut state = self.state()?;
        if state.closed {
            return Err("程序正在退出，未启动更新操作".into());
        }
        if state.active.is_some() || state.prepared.is_some() {
            return Err("已有更新检查、下载或安装正在处理".into());
        }
        if expected.is_some_and(|expected| expected != state.snapshot.generation) {
            return Err("更新选择已变化，请重新读取".into());
        }
        state.snapshot.generation = state
            .snapshot
            .generation
            .checked_add(1)
            .ok_or("更新轮次溢出")?;
        state.snapshot.phase = phase;
        state.snapshot.error = None;
        state.snapshot.cancel_requested = false;
        state.snapshot.busy = true;
        let id = state.snapshot.generation;
        let cancel = CancellationToken::new();
        let (done, _) = watch::channel(false);
        state.active = Some(Active {
            id,
            cancel: cancel.clone(),
            done: done.clone(),
        });
        Ok(Operation {
            id,
            cancel,
            done,
            owner: Arc::downgrade(&self.0),
        })
    }
    fn finish(&self, operation: &Operation, apply: impl FnOnce(&mut State)) -> Result<Snapshot> {
        let mut state = self.state()?;
        if state
            .active
            .as_ref()
            .is_none_or(|active| active.id != operation.id)
        {
            return Err("更新操作已变化".into());
        }
        state.active = None;
        state.snapshot.busy = false;
        if state.closed {
            state.snapshot.phase = Phase::ShuttingDown;
        } else if operation.cancel.is_cancelled() {
            state.snapshot.phase = Phase::Cancelled;
            state.snapshot.error = None;
        } else {
            apply(&mut state);
        }
        let snapshot = Self::observe(&mut state)?;
        operation.done.send_replace(true);
        Ok(snapshot)
    }
    pub async fn check_now(&self) -> Result<Snapshot> {
        let operation = self.begin(Phase::Checking, None)?;
        let result = self.0.driver.check(operation.cancel.clone()).await;
        self.finish(&operation, |state| match result {
            Ok(Some(update)) => {
                state.snapshot.release = Some(Release::from(&update));
                state.snapshot.total = update.manifest().size;
                let same = state.staged.as_ref().is_some_and(|staged| {
                    staged.sequence == update.manifest().sequence
                        && staged.sha256 == update.manifest().sha256
                }) && state
                    .available
                    .as_ref()
                    .is_some_and(|previous| previous.policy_revision() == update.policy_revision());
                if !same {
                    state.staged = None;
                    state.snapshot.downloaded = 0;
                }
                state.snapshot.phase = if same {
                    Phase::Staged
                } else {
                    Phase::Available
                };
                state.available = Some(update);
            }
            Ok(None) => {
                state.snapshot.phase = Phase::Current;
                state.snapshot.release = None;
                state.snapshot.downloaded = 0;
                state.snapshot.total = 0;
                state.available = None;
                state.staged = None;
            }
            Err(error) => {
                state.snapshot.phase = Phase::Error;
                state.snapshot.error = Some(error);
            }
        })
    }
    pub async fn download(&self, generation: u64, sequence: u64, sha256: &str) -> Result<Snapshot> {
        let update = {
            let state = self.state()?;
            if state.snapshot.generation != generation {
                return Err("更新选择已变化，请重新读取".into());
            }
            let update = state.available.clone().ok_or("没有已验证的可用更新")?;
            if update.manifest().sequence != sequence || update.manifest().sha256 != sha256 {
                return Err("更新版本选择已变化".into());
            }
            update
        };
        let operation = self.begin(Phase::Downloading, Some(generation))?;
        {
            let mut state = self.state()?;
            state.snapshot.downloaded = 0;
            state.snapshot.total = update.manifest().size;
            state.staged = None;
        }
        let this = self.clone();
        let id = operation.id;
        let total = update.manifest().size;
        let progress: Progress = Arc::new(move |downloaded, expected| {
            if let Ok(mut state) = this.state() {
                if !state.closed
                    && expected == total
                    && downloaded <= expected
                    && state
                        .active
                        .as_ref()
                        .is_some_and(|active| active.id == id && !active.cancel.is_cancelled())
                {
                    state.snapshot.downloaded = downloaded;
                    state.snapshot.total = expected;
                }
            }
        });
        let result = self
            .0
            .driver
            .stage(update, operation.cancel.clone(), progress)
            .await;
        self.finish(&operation, |state| match result {
            Ok(staged) => {
                state.snapshot.phase = Phase::Staged;
                state.snapshot.downloaded = state.snapshot.total;
                state.staged = Some(staged);
            }
            Err(error) => {
                state.snapshot.phase = Phase::Error;
                state.snapshot.error = Some(error);
            }
        })
    }
    pub fn cancel(&self) -> Result<Snapshot> {
        let mut state = self.state()?;
        if let Some(active) = &state.active {
            active.cancel.cancel();
            state.snapshot.cancel_requested = true;
        } else if state.prepared.is_some() {
            return Err("安装已进入正常退出收尾，不能另行启动更新".into());
        }
        Self::observe(&mut state)
    }
    /// Recheck the fixed live signed documents before initiating normal app
    /// shutdown. A stale staged package is never selected by frontend path.
    pub async fn prepare_install(
        &self,
        generation: u64,
        sequence: u64,
        sha256: &str,
        restart: bool,
    ) -> Result<InstallTicket> {
        let (staged, policy_revision, android_version_code) = {
            let state = self.state()?;
            if state.snapshot.generation != generation {
                return Err("暂存更新选择已变化".into());
            }
            let staged = state.staged.clone().ok_or("没有已完成的暂存更新")?;
            if staged.sequence != sequence || staged.sha256 != sha256 {
                return Err("暂存更新版本已变化".into());
            }
            let available = state.available.as_ref().ok_or("暂存更新缺少已验证发行策略")?;
            (staged, available.policy_revision(), available.android_version_code())
        };
        let operation = self.begin(Phase::Checking, Some(generation))?;
        let ticket = InstallTicket {
            owner: Arc::downgrade(&self.0),
            generation: operation.id,
            staged,
            restart,
            policy_revision,
            android_version_code,
        };
        let result = self.0.driver.check(operation.cancel.clone()).await;
        let mut admitted = false;
        let snapshot = self.finish(&operation, |state| match result {
            Ok(Some(update))
                if update.manifest().sequence == ticket.staged.sequence
                    && update.manifest().sha256 == ticket.staged.sha256
                    && update.policy_revision() == ticket.policy_revision
                    && update.android_version_code() == ticket.android_version_code =>
            {
                state.available = Some(update);
                state.prepared = Some(operation.id);
                state.snapshot.phase = Phase::Prepared;
                admitted = true;
            }
            Ok(_) => {
                state.snapshot.phase = Phase::Error;
                state.snapshot.error = Some("发行策略已经变化，请重新检查并下载".into());
                state.staged = None;
            }
            Err(error) => {
                state.snapshot.phase = Phase::Error;
                state.snapshot.error = Some(error);
            }
        })?;
        if !admitted {
            return Err(snapshot
                .error
                .unwrap_or_else(|| "更新安装准备已取消".into()));
        }
        Ok(ticket)
    }
    pub fn begin_shutdown(&self) -> Result<()> {
        let mut state = self.state()?;
        state.closed = true;
        state.snapshot.phase = Phase::ShuttingDown;
        self.0.stop.cancel();
        if let Some(active) = &state.active {
            active.cancel.cancel();
        }
        Ok(())
    }
    pub async fn shutdown(&self) -> Result<()> {
        self.begin_shutdown()?;
        let done = {
            let state = self.state()?;
            state.active.as_ref().map(|active| active.done.subscribe())
        };
        if let Some(mut done) = done {
            while !*done.borrow() {
                done.changed().await.map_err(|_| "更新操作未完成退出收尾")?;
            }
        }
        Ok(())
    }
    /// Called only after the desktop's existing foreground+batch cleanup and
    /// independent disconnected/lease-free snapshots have all succeeded.
    pub fn launch_install(&self, ticket: InstallTicket) -> Result<PathBuf> {
        {
            let state = self.state()?;
            if !ticket.owner.ptr_eq(&Arc::downgrade(&self.0))
                || !state.closed || state.active.is_some() || state.prepared != Some(ticket.generation)
            {
                return Err("更新尚未完成原程序退出收尾".into());
            }
        }
        let result = self.0.driver.launch(&ticket.staged, ticket.restart);
        let mut state = self.state()?;
        match result {
            Ok(path) => {
                state.snapshot.phase = Phase::AwaitingExit;
                Ok(path)
            }
            Err(error) => {
                state.snapshot.phase = Phase::RestartRequired;
                state.snapshot.error = Some(format!("{error}；请关闭并重新启动原程序后重试"));
                Err(error)
            }
        }
    }
    pub fn install_failed(&self, error: String) -> Result<()> {
        let mut state = self.state()?;
        state.snapshot.phase = if state.closed {Phase::RestartRequired}else{Phase::Error};
        state.snapshot.error = Some(if state.closed {format!("{error}；请关闭并重新启动原程序后重试")}else{error});
        Ok(())
    }
    /// Only start a download for the still-current result of this check.
    pub async fn stage_periodic_release(
        &self, checked: Snapshot, optional_enabled: bool,
    ) -> Result<()> {
        let Some(release) = checked.release.filter(|release| release.required || optional_enabled) else {
            return Ok(());
        };
        if checked.phase != Phase::Available || checked.busy {
            return Ok(());
        }
        self.download(checked.generation, release.sequence, &release.sha256).await?;
        Ok(())
    }

    pub async fn run_periodic<F, T>(&self, mut cycle: F)
    where
        F: FnMut() -> T,
        T: Future<Output = ()>,
    {
        loop {
            if self.0.stop.is_cancelled() {
                break;
            }
            cycle().await;
            if let Ok(mut state) = self.state() {
                state.snapshot.next_check_at = Some(chrono::Utc::now().timestamp() + 1800);
            }
            tokio::select! {biased;_=self.0.stop.cancelled()=>break,_=tokio::time::sleep(Duration::from_secs(1800))=>{}}
        }
    }
}

#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
