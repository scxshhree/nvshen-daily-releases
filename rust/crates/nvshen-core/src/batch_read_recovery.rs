//! Recovery batches issue only fresh read admissions and never reserve gameplay work.
use super::*;
use crate::{
    care::runtime_store::{legacy_reconcile::Check, recovery::ReadResult, Store},
    economic_callers::dispatch_plan::read_admission::PreparedRead,
    login::service::LegacyCareKind,
};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{collections::BTreeSet, fs::File, path::PathBuf};

#[cfg(all(test, windows))]
thread_local! {
    static CONTROL_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce(Controller, String)>>> =
        const { std::cell::RefCell::new(None) };
    static DISABLE_ENTER_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
    static DISABLE_SNAPSHOT_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

struct Progress {
    revision: String,
    recovered: BTreeSet<usize>,
}
pub(super) struct Recovery {
    store: Store,
    prepared: Vec<PreparedRead>,
    progress: Mutex<Progress>,
    stopping: AtomicBool,
    reading: AtomicBool,
    disable_commit: Mutex<()>,
}
pub(super) struct LegacyRecovery {
    check: Check,
    kind: LegacyCareKind,
    source: PathBuf,
    _owner: Arc<File>,
}
pub(super) struct StatusRead {
    kind: LegacyCareKind,
    _owner: Arc<File>,
    _generation: Option<File>,
}
struct ActiveRead<'a>(&'a AtomicBool);
impl Drop for ActiveRead<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
impl Recovery {
    fn begin_read(&self) -> Result<ActiveRead<'_>, String> {
        if self.reading.swap(true, Ordering::SeqCst) {
            return Err("末态核查尚未结束，未重复查询".into());
        }
        let active = ActiveRead(&self.reading);
        if self.stopping.load(Ordering::SeqCst) {
            return Err("已停止，未开始末态核查".into());
        }
        Ok(active)
    }
    fn selected(&self, index: usize) -> Result<PreparedRead, String> {
        let progress = self.progress.lock().map_err(|_| "末态核查进度不可用")?;
        if progress.recovered.contains(&index) {
            return Err("末态核查角色已经返回结果，未重复下发".into());
        }
        self.prepared
            .get(index)
            .ok_or("末态核查角色不在原选择中")?
            .renew_read_check(&progress.revision)
    }
    fn record(
        &self,
        index: usize,
        selected: &PreparedRead,
        result: ReadResult,
    ) -> Result<Value, String> {
        let check = selected.read_check().ok_or("缺少原末态核查")?;
        check.require_result(&result)?;
        let mut progress = self.progress.lock().map_err(|_| "末态核查进度不可用")?;
        if progress.revision != check.revision() || !progress.recovered.insert(index) {
            return Err("末态核查结果属于其他日志版本或已返回".into());
        }
        progress.revision = result.revision().to_owned();
        Ok(result.evidence().clone())
    }
    pub(super) fn recovered(&self) -> usize {
        self.progress
            .lock()
            .map(|progress| progress.recovered.len())
            .unwrap_or(0)
    }
    pub(super) fn stop(&self) -> Result<(), String> {
        self.stopping.store(true, Ordering::SeqCst);
        // Cancellation is already delivered. Let its original read release any commit lock first.
        if self.reading.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.disable()
    }
    fn disable(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        if let Some(callback) = DISABLE_ENTER_HOOK.with(|slot| slot.borrow_mut().take()) {
            callback();
        }
        let _commit = self
            .disable_commit
            .lock()
            .map_err(|_| "末态核查收尾状态不可用")?;
        let state = self.store.snapshot()?;
        #[cfg(all(test, windows))]
        if let Some(callback) = DISABLE_SNAPSHOT_HOOK.with(|slot| slot.borrow_mut().take()) {
            callback();
        }
        if state.ledger.value()["enabled"] == true {
            self.store.set_enabled(state.revision.as_deref(), false)?;
        }
        Ok(())
    }
    pub(super) fn finish(&self) -> Result<(), String> {
        if self.stopping.load(Ordering::SeqCst) {
            self.disable()?;
        }
        Ok(())
    }
}

impl Controller {
    #[cfg(all(test, windows))]
    pub(crate) fn on_next_read_recovery_fixture(callback: Box<dyn FnOnce(Controller, String)>) {
        CONTROL_HOOK.with(|slot| assert!(slot.borrow_mut().replace(callback).is_none()));
    }
    #[cfg(test)]
    pub(crate) fn start_read_recovery(
        &self,
        request: Request,
        store: Store,
    ) -> Result<String, String> {
        self.start_bound_read_recovery(request, store, None)
    }
    pub(super) fn start_bound_read_recovery(
        &self,
        request: Request,
        store: Store,
        expected: Option<(&str, &str, &str)>,
    ) -> Result<String, String> {
        if request.mode != Mode::LoginOnly || !request.keys.is_empty() {
            return Err("末态核查不能夹带普通任务".into());
        }
        request.validate()?;
        let mut prepared = Vec::with_capacity(request.accounts.len());
        let mut revision = None;
        for (summary, account) in request.accounts.iter() {
            let binding = account.binding.as_ref().ok_or("末态核查角色未绑定")?;
            let role = crate::login::gateway::Role {
                rid: binding.rid,
                server_id: binding.server_id.clone(),
                name: binding.name.clone(),
                level: 0,
            };
            let check =
                store.maintenance_read_check(&account.account, account.channel.id(), &role)?;
            if let Some((runtime_revision, original_batch, settings_revision)) = expected {
                check.require_desktop_selection(
                    summary,
                    runtime_revision,
                    original_batch,
                    settings_revision,
                )?;
            }
            if revision
                .as_deref()
                .is_some_and(|revision| revision != check.revision())
            {
                return Err("预检期间末态核查日志已变化".into());
            }
            revision = Some(check.revision().to_owned());
            let selected = request
                .admission
                .preflight_dispatch_read(
                    &account.account,
                    account.channel.id(),
                    &role,
                    crate::dispatch_plan::Entry::Maintenance,
                )?
                .bind_account_guard(
                    request
                        .accounts
                        .guard_for(&summary.id)
                        .map_err(|error| error.to_string())?,
                )?
                .bind_read_check(check)?;
            selected.public_preflight()?;
            prepared.push(selected);
        }
        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        self.require_read_slot(&state)?;
        request
            .accounts
            .recheck()
            .map_err(|error| error.to_string())?;
        let drivers = request
            .accounts
            .iter()
            .map(|_| (self.factory)())
            .collect::<Result<Vec<_>, _>>()?;
        for selected in &prepared {
            selected.public_preflight()?;
        }
        request
            .accounts
            .recheck()
            .map_err(|error| error.to_string())?;
        let work = Arc::new(Recovery {
            store,
            prepared,
            progress: Mutex::new(Progress {
                revision: revision.ok_or("缺少原末态核查版本")?,
                recovered: BTreeSet::new(),
            }),
            stopping: AtomicBool::new(false),
            reading: AtomicBool::new(false),
            disable_commit: Mutex::new(()),
        });
        // Each successful recovery advances the shared journal head before the next token is minted.
        Ok(self.publish_read_recovery(
            &mut state,
            request,
            drivers,
            CareWork::ReadRecovery(work),
            "dispatch",
            "等待末态只读核查",
        ))
    }

    pub(super) fn start_legacy_read_recovery(
        &self,
        request: Request,
        store: Store,
        expected: &str,
        kind: LegacyCareKind,
    ) -> Result<String, String> {
        if request.mode != Mode::LoginOnly
            || !request.keys.is_empty()
            || request.accounts.len() != 1
        {
            return Err("旧版核查仅允许原绑定的单个角色".into());
        }
        request.validate()?;
        request.admission.recheck_settings()?;
        let reward = request.admission.reward_admission();
        let source = reward.legacy_source.clone().ok_or("未接入原托管资料")?;
        let (summary, _) = request.accounts.iter().next().ok_or("缺少原核查账号")?;
        let check = Check::capture(&store, &source, summary, expected, kind)?;

        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        self.require_read_slot(&state)?;
        let owner = match &state.caretaker {
            Some(owner) => owner.retain_read_owner(&reward.journal_path)?,
            None => Arc::new(store.acquire_owner()?),
        };
        let driver = (self.factory)()?;
        request
            .accounts
            .recheck()
            .map_err(|error| error.to_string())?;
        request.admission.recheck_settings()?;
        let work = Arc::new(LegacyRecovery {
            check,
            kind,
            source,
            _owner: owner,
        });
        Ok(self.publish_read_recovery(
            &mut state,
            request,
            vec![driver],
            CareWork::LegacyRead(work),
            kind.key(),
            "等待旧版记录只读核查",
        ))
    }

    pub(super) fn start_status_read(
        &self,
        request: Request,
        store: &Store,
        kind: LegacyCareKind,
    ) -> Result<String, String> {
        if kind == LegacyCareKind::Daily || request.mode != Mode::LoginOnly
            || !request.keys.is_empty() || request.accounts.len() != 1
        {
            return Err("状态查询仅接受一个已绑定角色和一个维护项目".into());
        }
        request.validate()?;
        request.admission.recheck_settings()?;
        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        self.require_read_slot(&state)?;
        let reward = request.admission.reward_admission();
        let generation = crate::migration::generation::write_lease(&reward.journal_path)?;
        let owner = match &state.caretaker {
            Some(owner) => owner.retain_read_owner(&reward.journal_path)?,
            None => Arc::new(store.acquire_owner()?),
        };
        let driver = (self.factory)()?;
        request.accounts.recheck().map_err(|error| error.to_string())?;
        request.admission.recheck_settings()?;
        let work = Arc::new(StatusRead { kind, _owner: owner, _generation: generation });
        Ok(self.publish_read_recovery(
            &mut state, request, vec![driver], CareWork::StatusRead(work),
            &format!("status:{}", kind.key()), "等待查询原角色当前状态",
        ))
    }

    fn require_read_slot(&self, state: &State) -> Result<(), String> {
        if self.power_is_paused()
            || state.closing
            || state.snapshot.active
            || !state.drivers.is_empty()
            || state.care_work.is_some()
            || state.caretaker_turn.is_some()
            || state
                .caretaker
                .as_ref()
                .is_some_and(|owner| owner.is_cancelled())
        {
            return Err("当前多开仍在执行、持有连接或收尾，未开始核查".into());
        }
        Ok(())
    }

    fn publish_read_recovery(
        &self,
        state: &mut State,
        mut request: Request,
        drivers: Vec<Arc<dyn Driver>>,
        work: CareWork,
        key: &str,
        queued: &str,
    ) -> String {
        request.concurrency = 1;
        let id = uuid::Uuid::new_v4().to_string();
        state.snapshot = Snapshot {
            run_id: Some(id.clone()),
            mode: Some(Mode::ReadRecovery),
            active: true,
            holds_sessions: true,
            concurrency: 1,
            keys: vec![key.into()],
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
                    detail: queued.into(),
                    results: vec![],
                    steps: vec![],
                    remaining: vec![key.into()],
                    history_id: None,
                    history_error: None,
                    resources_queried: 0,
                })
                .collect(),
            ..Snapshot::default()
        };
        state.cancel = CancellationToken::new();
        state.preserve_care_intent = false;
        state.completion = Some((id.clone(), tokio::sync::watch::channel(false).0));
        state.drivers = drivers.clone();
        state.care_work = Some(work.clone());
        let cancel = state.cancel.clone();
        let this = self.clone();
        let run_id = id.clone();
        #[cfg(all(test, windows))]
        if matches!(&work, CareWork::ReadRecovery(_)) {
            if let Some(callback) = CONTROL_HOOK.with(|slot| slot.borrow_mut().take()) {
                callback(self.clone(), id.clone());
            }
        }
        tokio::spawn(async move {
            this.dispatch(run_id, request, drivers, cancel, Some(work))
                .await;
        });
        id
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_read_recovery_one(
        &self,
        run_id: &str,
        index: usize,
        driver: Arc<dyn Driver>,
        account: SelectedLogin,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
        work: Arc<Recovery>,
    ) -> Result<(), String> {
        let binding = account.binding().cloned().ok_or("原核查绑定角色缺失")?;
        self.update(run_id, index, |row| {
            row.status = Status::Connecting;
            row.detail = "登录原末态核查角色".into();
        });
        let outcome = async {
            let selected = work.selected(index)?;
            selected.public_preflight()?;
            if cancel.is_cancelled() {
                return Err("已停止，未开始末态核查".into());
            }
            selected.check_new_work()?;
            account.recheck().map_err(|error| error.to_string())?;
            let state = driver
                .clone()
                .connect_selected(account, cancel.clone())
                .await?;
            let role = state
                .selected
                .as_ref()
                .filter(|role| {
                    state.connected
                        && role.rid == binding.rid
                        && role.server_id == binding.server_id
                        && role.name == binding.name
                })
                .cloned()
                .ok_or("核查连接与原角色不符")?;
            if cancel.is_cancelled() {
                return Err("已停止，未开始末态核查".into());
            }
            selected.check_new_work()?;
            self.update(run_id, index, |row| {
                row.status = Status::Running;
                row.connected = true;
                row.detail = "只读核查已确认操作的末态".into();
            });
            let active_read = work.begin_read()?;
            let result = driver
                .clone()
                .recover_maintenance(
                    state.clone(),
                    admission.clone(),
                    selected.clone(),
                    cancel.clone(),
                )
                .await;
            drop(active_read);
            let result = result?;
            let evidence = work.record(index, &selected, result)?;
            let batch = Batch {
                role,
                generation: state.generation,
                resources: None,
                remaining: vec![],
                stop_reason: None,
                history_id: None,
                history_error: None,
                inventory: None,
                recruit180: Vec::new(),
                results: vec![crate::free_rewards::ResultSummary {
                    task: "dispatch",
                    kind: Kind::Queried,
                    done: 0,
                    remaining_rewards: 0,
                    detail: "已确认操作的末态已只读核实，未领取、派单或刷新".into(),
                    evidence: vec![evidence],
                    observations: vec![],
                }],
            };
            let record = Record::from_batch(&batch);
            let outcomes = record.results.clone();
            let id = record.id.clone();
            let path = admission
                .reward_admission()
                .journal_path
                .with_file_name("run-history-v1.sqlite3");
            let history = tokio::task::spawn_blocking(move || {
                crate::history::Store::new(&path).append(&record)
            })
            .await;
            let (history_id, history_error) = match history {
                Ok(Ok(())) => (Some(id), None),
                Ok(Err(error)) => (None, Some(error)),
                Err(_) => (None, Some("核查显示历史保存未完成".into())),
            };
            self.update(run_id, index, |row| {
                row.status = if cancel.is_cancelled() {
                    Status::Cancelled
                } else {
                    Status::Completed
                };
                row.detail = batch.results[0].detail.clone();
                row.results = outcomes;
                row.remaining.clear();
                row.history_id = history_id;
                row.history_error = history_error;
            });
            Ok::<(), String>(())
        }
        .await;
        if let Err(error) = outcome {
            let (history_id, history_error) =
                save_failure(&binding, vec!["dispatch".into()], error.clone(), &admission).await;
            self.update(run_id, index, |row| {
                row.status = if cancel.is_cancelled() {
                    Status::Cancelled
                } else {
                    Status::Failed
                };
                row.detail = error;
                row.history_id = history_id;
                row.history_error = history_error;
            });
        }
        driver.disconnect().await?;
        self.update(run_id, index, |row| row.connected = false);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_legacy_recovery(
        &self,
        run_id: &str,
        index: usize,
        driver: Arc<dyn Driver>,
        account: SelectedLogin,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
        work: Arc<LegacyRecovery>,
    ) -> Result<(), String> {
        let binding = account.binding().cloned().ok_or("原核查绑定角色缺失")?;
        let key = work.kind.key();
        self.update(run_id, index, |row| {
            row.status = Status::Connecting;
            row.detail = "登录原核查角色".into();
        });
        let outcome = async {
            let guard = account.guard().cloned().ok_or("缺少原核查账号校验")?;
            let (account_name, channel) = account.identity();
            let account_name = account_name.to_owned();
            {
                let work = Arc::clone(&work);
                let guard = guard.clone();
                let admission = admission.clone();
                let cancel = cancel.clone();
                tokio::task::spawn_blocking(move || {
                    check_legacy_read_current(&guard, &admission, &cancel)?;
                    work.check.current()
                })
                .await
                .map_err(|_| "旧版核查资料检查未完成")??;
            }
            let state = driver.clone().connect_selected(account, cancel.clone()).await?;
            let role = state
                .selected
                .as_ref()
                .filter(|role| {
                    state.connected
                        && role.rid == binding.rid
                        && role.server_id == binding.server_id
                        && role.name == binding.name
                })
                .cloned()
                .ok_or("核查连接与原角色不符")?;
            let generation = state.generation;
            guard.require_original(&account_name, channel.id(), &role)
                .map_err(|error| error.to_string())?;
            check_legacy_read_current(&guard, &admission, &cancel)?;
            self.update(run_id, index, |row| {
                row.status = Status::Running;
                row.connected = true;
                row.detail = "查询旧版待核实记录".into();
            });
            let result = driver
                .clone()
                .investigate_legacy_care(
                    state,
                    work.kind,
                    work.check.row().clone(),
                    work.source.clone(),
                    cancel.clone(),
                )
                .await?;
            let (detail, evidence) = {
                let work = Arc::clone(&work);
                let admission = admission.clone();
                let cancel = cancel.clone();
                tokio::task::spawn_blocking(move || {
                    let current = || check_legacy_read_current(&guard, &admission, &cancel);
                    work.check.commit(&result, &current)?;
                    let evidence = serde_json::json!({
                        "legacyKind": work.kind,
                        "serverDay": result.server_day,
                        "at": result.at,
                        "resolved": result.resolved,
                        "release": result.release,
                        "commands": result.queries.iter().filter_map(|query| query["command"].as_u64()).collect::<Vec<_>>(),
                    });
                    Ok::<_, String>((result.detail, evidence))
                })
                .await
                .map_err(|_| "旧版核查结果未保存")??
            };
            let batch = Batch {
                role,
                generation,
                resources: None,
                remaining: vec![],
                stop_reason: None,
                history_id: None,
                history_error: None,
                inventory: None,
                recruit180: Vec::new(),
                results: vec![crate::free_rewards::ResultSummary {
                    task: key,
                    kind: Kind::Queried,
                    done: 0,
                    remaining_rewards: 0,
                    detail: detail.clone(),
                    evidence: vec![evidence],
                    observations: vec![],
                }],
            };
            let record = Record::from_batch(&batch);
            let outcomes = record.results.clone();
            let (history_id, history_error) = save_batch_record(record, &admission).await;
            self.update(run_id, index, |row| {
                row.status = Status::Completed;
                row.detail = detail;
                row.results = outcomes;
                row.remaining.clear();
                row.history_id = history_id;
                row.history_error = history_error;
            });
            Ok::<(), String>(())
        }.await;
        if let Err(error) = outcome {
            let (history_id, history_error) =
                save_failure(&binding, vec![key.into()], error.clone(), &admission).await;
            self.update(run_id, index, |row| {
                row.status = if cancel.is_cancelled() {
                    Status::Cancelled
                } else {
                    Status::Failed
                };
                row.detail = error;
                row.history_id = history_id;
                row.history_error = history_error;
            });
        }
        driver.disconnect().await?;
        self.update(run_id, index, |row| row.connected = false);
        Ok(())
    }

    pub(super) async fn execute_care_status(
        &self,
        run_id: &str,
        index: usize,
        driver: Arc<dyn Driver>,
        account: SelectedLogin,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
        work: Arc<StatusRead>,
    ) -> Result<(), String> {
        self.update(run_id, index, |row| {
            row.status = Status::Connecting;
            row.detail = "登录原绑定角色".into();
        });
        let outcome = async {
            let binding = account.binding().cloned().ok_or("缺少原绑定角色")?;
            let guard = account.guard().cloned().ok_or("缺少原账号校验")?;
            let (name, channel) = account.identity();
            let name = name.to_owned();
            let current = || -> Result<(), String> {
                if cancel.is_cancelled() { return Err("已停止本次状态查询".into()); }
                guard.recheck().map_err(|error| error.to_string())?;
                admission.recheck_settings()?;
                if cancel.is_cancelled() { return Err("已停止本次状态查询".into()); }
                Ok(())
            };
            current()?;
            let state = driver.clone().connect_selected(account, cancel.clone()).await?;
            let role = state.selected.as_ref().filter(|role| state.connected
                && role.rid == binding.rid && role.server_id == binding.server_id && role.name == binding.name)
                .ok_or("当前连接不属于原绑定角色")?;
            guard.require_original(&name, channel.id(), role).map_err(|error| error.to_string())?;
            current()?;
            self.update(run_id, index, |row| {
                row.status = Status::Running;
                row.connected = true;
                row.detail = "正在查询当前状态".into();
            });
            let detail = driver.clone().inspect_current_care(state, work.kind, cancel.clone()).await?;
            current()?;
            Ok::<_, String>(detail)
        }.await;
        self.update(run_id, index, |row| match outcome {
            Ok(detail) => {
                row.status = Status::Completed;
                row.detail = detail;
                row.remaining.clear();
            }
            Err(error) => {
                row.status = if cancel.is_cancelled() { Status::Cancelled } else { Status::Failed };
                row.detail = error;
            }
        });
        driver.disconnect().await?;
        self.update(run_id, index, |row| row.connected = false);
        Ok(())
    }
}

fn check_legacy_read_current(
    guard: &crate::accounts::AccountGuard,
    admission: &ExecutionAdmission,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let check_cancel = || {
        if cancel.is_cancelled() {
            Err("已停止，未应用旧版核查结果".to_owned())
        } else {
            Ok(())
        }
    };
    check_cancel()?;
    guard.recheck().map_err(|error| error.to_string())?;
    admission.recheck_settings()?;
    check_cancel()
}

#[cfg(all(test, windows))]
#[path = "batch_read_recovery_disable_tests.rs"]
mod disable_tests;
