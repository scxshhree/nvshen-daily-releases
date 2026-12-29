//! One reserved maintenance batch uses the existing bounded controller and drivers.
use super::*;
use crate::{
    care::{
        planner::Plan,
        runtime_store::{execution::Execution, Reservation, Store},
    },
    economic_callers::dispatch_plan::read_admission::PreparedRead,
};

#[cfg(all(test, windows))]
thread_local! {
    static CONNECTED_CLOSE_FAULT: std::cell::RefCell<Option<Arc<std::sync::atomic::AtomicUsize>>> =
        const { std::cell::RefCell::new(None) };
    static CONNECTED_RESULT_FAULT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) struct Maintenance {
    store: Store,
    reservation: Reservation,
    execution: Execution,
    prepared: Vec<PreparedRead>,
    commit: Mutex<()>,
}
impl Maintenance {
    pub(super) fn stop(&self) -> Result<(), String> {
        let _commit = self.commit.lock().map_err(|_| "维护收尾状态不可用")?;
        let state = self.store.snapshot()?;
        if state.ledger.value()["enabled"] == true {
            self.store.set_enabled(state.revision.as_deref(), false)?;
        }
        Ok(())
    }
    pub(super) fn finish(&self) -> Result<(), String> {
        let _commit = self.commit.lock().map_err(|_| "维护收尾状态不可用")?;
        // Tokens, not row text, distinguish queued/log-in-only failures from started work.
        for prepared in &self.prepared {
            let owner = prepared
                .retained_plan()
                .caretaker_owner()
                .ok_or("原维护角色缺失")?;
            if let Ok(result) = owner.not_started() {
                self.execution.record(result)?;
            }
        }
        self.execution.settle(&self.reservation)?;
        Ok(())
    }
}

impl Controller {
    #[cfg(all(test, windows))]
    pub(crate) fn panic_next_disconnect_fixture() -> Arc<std::sync::atomic::AtomicUsize> {
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        CONNECTED_CLOSE_FAULT.with(|slot| {
            assert!(slot.borrow_mut().replace(attempts.clone()).is_none());
        });
        attempts
    }
    #[cfg(all(test, windows))]
    pub(crate) fn connected_maintenance_fixture(service: LoginService) -> Self {
        Self::connected_maintenance_fixtures(vec![service])
    }
    #[cfg(all(test, windows))]
    pub(crate) fn reject_next_maintenance_result_fixture() {
        CONNECTED_RESULT_FAULT.with(|slot| assert!(!slot.replace(true)));
    }
    #[cfg(all(test, windows))]
    pub(crate) fn connected_maintenance_fixtures(services: Vec<LoginService>) -> Self {
        struct Connected(
            Arc<NativeDriver>,
            Option<Arc<std::sync::atomic::AtomicUsize>>,
            bool,
        );
        impl Driver for Connected {
            fn connect(
                self: Arc<Self>,
                account: LoginAccount,
                _cancel: CancellationToken,
            ) -> Operation<LoginSnapshot> {
                Box::pin(async move {
                    let state = self.0 .0.snapshot().await;
                    if state.account.as_deref() != Some(account.account.as_str())
                        || state.channel != Some(account.channel)
                    {
                        return Err("Loopback fixture account mismatch".into());
                    }
                    Ok(state)
                })
            }
            fn run(
                self: Arc<Self>,
                _state: LoginSnapshot,
                _keys: Vec<String>,
                _admission: ExecutionAdmission,
                _cancel: CancellationToken,
            ) -> Operation<Batch> {
                Box::pin(async { Err("No manual execution in this fixture".into()) })
            }
            fn run_maintenance(
                self: Arc<Self>,
                state: LoginSnapshot,
                admission: ExecutionAdmission,
                prepared: PreparedRead,
                cancel: CancellationToken,
            ) -> Operation<crate::login::service::DispatchRun> {
                Box::pin(async move {
                    let mut run = self.0.clone()
                        .run_maintenance(state, admission, prepared, cancel).await?;
                    if self.2 {
                        assert!(matches!(run.caretaker_result, Some(Ok(_))));
                        run.caretaker_result = Some(Err("fixture rejected the maintenance result".into()));
                    }
                    Ok(run)
                })
            }
            fn recover_maintenance(
                self: Arc<Self>,
                state: LoginSnapshot,
                admission: ExecutionAdmission,
                prepared: PreparedRead,
                cancel: CancellationToken,
            ) -> Operation<crate::care::runtime_store::recovery::ReadResult> {
                self.0
                    .clone()
                    .recover_maintenance(state, admission, prepared, cancel)
            }
            fn disconnect(self: Arc<Self>) -> Operation<()> {
                Box::pin(async move {
                    if let Some(attempts) = &self.1 {
                        assert_ne!(
                            attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
                            0,
                            "synthetic first close panic before original native disconnect"
                        );
                    }
                    self.0.clone().disconnect().await
                })
            }
            fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
                self.0.clone().snapshot()
            }
            fn cancel(&self) {
                self.0.cancel();
            }
        }
        let close_fault = CONNECTED_CLOSE_FAULT.with(|slot| slot.borrow_mut().take());
        let result_fault = CONNECTED_RESULT_FAULT.with(|slot| slot.replace(false));
        let original = Mutex::new(
            services
                .into_iter()
                .map(|service| {
                    Arc::new(Connected(
                        Arc::new(NativeDriver(service)),
                        close_fault.clone(),
                        result_fault,
                    )) as Arc<dyn Driver>
                })
                .collect::<VecDeque<_>>(),
        );
        Self::with_factory(Arc::new(move || {
            original
                .lock()
                .unwrap()
                .pop_front()
                .ok_or("Fixture driver selection exhausted".into())
        }))
    }
    pub(crate) fn start_maintenance(
        &self,
        request: Request,
        store: Store,
        plan: &Plan,
    ) -> Result<String, String> {
        self.start_maintenance_owned(request, store, plan, None)
    }
    pub(super) fn start_maintenance_owned(
        &self,
        request: Request,
        store: Store,
        plan: &Plan,
        turn: Option<(&str, &crate::login::service::SchedulerTime)>,
    ) -> Result<String, String> {
        if request.mode != Mode::LoginOnly || !request.keys.is_empty() {
            return Err("维护批次不能夹带普通任务".into());
        }
        request.validate()?;
        let accounts = request
            .accounts
            .iter()
            .map(|(summary, _)| summary.clone())
            .collect::<Vec<_>>();
        plan.check_maintenance_accounts(&accounts)?;
        let roles = request
            .accounts
            .iter()
            .map(|(_, account)| {
                let role = account.binding.as_ref().ok_or("维护角色未绑定")?;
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
        let all = request
            .admission
            .preflight_all_dispatch_reads(&roles, crate::dispatch_plan::Entry::Maintenance)?;
        all.public_preflight()?;
        let mut selected = roles
            .iter()
            .zip(request.accounts.iter())
            .map(|((account, channel, role), (summary, _))| {
                all.selected(&request.admission, account, channel, role)
                    ?.bind_account_guard(
                        request.accounts.guard_for(&summary.id).map_err(|error| error.to_string())?
                    )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let revision = selected
            .first()
            .and_then(|prepared| prepared.retained_plan().revision())
            .ok_or("维护缺少原设置版本")?
            .to_owned();
        for prepared in &selected {
            let saved = prepared.retained_plan();
            plan.check_maintenance_profile(saved.identity(), saved.plan().resolved_profile())?;
        }
        let mut state = self.state.lock().map_err(|_| "批次状态不可用")?;
        if self.power_is_paused() || state.closing
            || state.snapshot.active
            || !state.drivers.is_empty()
            || state.care_work.is_some()
            || match (&state.caretaker_turn, turn) {
                (None, None) => false,
                (Some(owner), Some((id, _))) => {
                    owner.owner != id
                        || owner.probe.is_some()
                        || owner.run_id.is_some()
                        || state.caretaker.as_ref().is_none_or(|work| {
                            work.id() != id || work.is_cancelled()
                        })
                }
                _ => true,
            }
            || state.caretaker.as_ref().is_some_and(|owner| owner.is_cancelled())
        {
            return Err("当前多开仍在执行、持有连接或收尾，未启动维护".into());
        }
        request.accounts.recheck().map_err(|error| error.to_string())?;
        let mut drivers = Vec::with_capacity(request.accounts.len());
        for _ in request.accounts.iter() {
            let driver = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.factory)()))
                .map_err(|_| "维护执行器创建异常，原执行器保留待收尾")??;
            if turn.is_some() {
                state.caretaker_turn.as_mut().expect("checked original timer turn")
                    .unpublished.push(driver.clone());
            }
            drivers.push(driver);
        }
        all.public_preflight()?;
        request.accounts.recheck().map_err(|error| error.to_string())?;
        let snapshot = store.snapshot()?;
        let reservation = if let Some((_, clock)) = turn {
            let check = || {
                clock.fresh_seconds()?;
                all.public_preflight()?;
                Ok(())
            };
            store.reserve_selected_guarded(
                snapshot.revision.as_deref(), plan, &request.accounts, &check,
            )?
        } else {
            store.reserve_selected(snapshot.revision.as_deref(), plan, &request.accounts)?
        };
        let execution = store.bind_maintenance(&reservation, plan, &revision)?;
        selected = selected
            .into_iter()
            .zip(roles.iter())
            .map(|(prepared, (account, channel, role))| {
                prepared.bind_caretaker(execution.select(account, channel, role)?)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let work = Arc::new(Maintenance {
            store,
            reservation,
            execution,
            prepared: selected,
            commit: Mutex::new(()),
        });
        let id = uuid::Uuid::new_v4().to_string();
        state.snapshot = Snapshot {
            run_id: Some(id.clone()),
            mode: Some(Mode::Maintenance),
            active: true,
            holds_sessions: true,
            concurrency: request.concurrency,
            keys: vec!["dispatch".into()],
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
                    detail: "等待维护".into(),
                    results: vec![],
                    steps: vec![],
                    remaining: vec!["dispatch".into()],
                    history_id: None,
                    history_error: None,
                    resources_queried: 0,
                })
                .collect(),
            ..Snapshot::default()
        };
        state.cancel = CancellationToken::new();state.preserve_care_intent=false;
        state.completion = Some((id.clone(), tokio::sync::watch::channel(false).0));
        state.drivers = drivers.clone();
        state.care_work = Some(CareWork::Maintenance(work.clone()));
        if let Some((owner, _)) = turn {
            let current = state.caretaker_turn.as_mut().expect("checked original timer turn");
            debug_assert_eq!(current.owner, owner);
            current.run_id = Some(id.clone());
            current.unpublished.clear();
        }
        let stop = state.cancel.clone();
        let this = self.clone();
        let run_id = id.clone();
        tokio::spawn(async move {
            this.dispatch(
                run_id,
                request,
                drivers,
                stop,
                Some(CareWork::Maintenance(work)),
            )
            .await;
        });
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_maintenance_one(
        &self,
        run_id: &str,
        index: usize,
        driver: Arc<dyn Driver>,
        account: SelectedLogin,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
        work: Arc<Maintenance>,
    ) -> Result<(), String> {
        let selected = work.prepared[index].clone();
        let binding = account.binding().cloned().ok_or("原维护绑定角色缺失")?;
        self.update(run_id, index, |row| {
            row.status = Status::Connecting;
            row.detail = "登录已绑定维护角色".into();
        });
        let outcome = async {
            selected.check_new_work()?;
            account.recheck().map_err(|error| error.to_string())?;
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
                .ok_or("维护连接与原角色不符")?;
            if cancel.is_cancelled() {
                return Err("已停止，未执行维护".into());
            }
            selected.check_new_work()?;
            self.update(run_id, index, |row| {
                row.status = Status::Running;
                row.connected = true;
                row.detail = "执行维护".into();
            });
            let run = driver
                .clone()
                .run_maintenance(
                    state.clone(),
                    self.observe_task_row(admission.clone(), run_id, index, Mode::Maintenance),
                    selected,
                    cancel.clone(),
                )
                .await?;
            let registered = run
                .caretaker_result
                .unwrap_or_else(|| Err("原维护结果缺失，预约保留".into()))
                .and_then(|result| work.execution.record(result));
            // A failed handoff keeps its reservation fence but is not evidence
            // that the service's confirmed work or uncertain writes disappeared.
            let mut stop_reason = (run.summary.kind == Kind::Failed).then(|| run.summary.detail.clone());
            if let Err(error) = registered {
                let reason = format!("托管结果登记失败：{error}");
                stop_reason = Some(match stop_reason {
                    Some(detail) => format!("{detail}；{reason}"),
                    None => reason,
                });
            }
            let failed = stop_reason.is_some();
            let row_detail = stop_reason.clone().unwrap_or_else(|| run.summary.detail.clone());
            let batch = Batch {
                role,
                generation: state.generation,
                resources: None,
                remaining: if failed {
                    vec!["dispatch".into()]
                } else {
                    vec![]
                },
                stop_reason,
                results: vec![run.summary],
                history_id: None,
                history_error: None,
                inventory: None,
                recruit180:Vec::new(),
            };
            let mut record = Record::from_batch(&batch);
            record.caretaker_maintenance = true;
            record.steps = self.maintenance_steps(run_id, index);
            let outcomes = record.results.clone();
            let (history_id, history_error) = save_batch_record(record, &admission).await;
            self.update(run_id, index, |row| {
                row.status = if cancel.is_cancelled() {
                    Status::Cancelled
                } else if failed {
                    Status::Failed
                } else {
                    Status::Completed
                };
                row.detail = row_detail;
                row.results = outcomes;
                row.remaining = batch.remaining;
                row.history_id = history_id;
                row.history_error = history_error;
            });
            Ok::<(), String>(())
        }
        .await;
        if let Err(error) = outcome {
            let mut record = Record::failed_attempt(&binding, vec!["dispatch".into()], error.clone());
            record.caretaker_maintenance = true;
            record.steps = self.maintenance_steps(run_id, index);
            let (history_id, history_error) = save_batch_record(record, &admission).await;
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

    fn maintenance_steps(&self, run_id: &str, index: usize) -> Vec<ManualDailyHistoryStep> {
        self.state.lock().ok()
            .filter(|state| state.snapshot.run_id.as_deref() == Some(run_id)
                && state.snapshot.mode == Some(Mode::Maintenance))
            .and_then(|state| state.snapshot.rows.get(index).map(|row| row.steps.clone()))
            .unwrap_or_default()
    }
}
