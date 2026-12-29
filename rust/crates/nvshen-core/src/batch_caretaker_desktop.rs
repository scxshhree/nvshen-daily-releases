//! Desktop facts and explicit actions for the original Controller/coordinator.
//! No DTO here can supply an execution plan, result, credential, or source authority.
use super::*;
use crate::login::service::LegacyCareKind;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static OBSERVATION: AtomicU64 = AtomicU64::new(1);
pub use runtime_store::history::{Page as HistoryPage, Query as HistoryQuery};

#[cfg(all(test, windows))]
thread_local! {
    static AFTER_ENABLED_COMMIT: std::cell::RefCell<Option<Box<dyn FnOnce() -> Result<(), String>>>> =
        const { std::cell::RefCell::new(None) };
}
fn after_enabled_commit() -> Result<(), String> {
    #[cfg(all(test, windows))]
    if let Some(hook) = AFTER_ENABLED_COMMIT.with(|slot| slot.borrow_mut().take()) { return hook(); }
    Ok(())
}

#[derive(Clone)]
pub struct Stores {
    request: CaretakerRequest,
}
impl Stores {
    /// The desktop owning module supplies its fixed app-data folder, never an IPC path.
    pub fn new(
        accounts: crate::accounts::Store,
        settings: crate::settings::Store,
        data_folder: PathBuf,
    ) -> Result<Self, String> {
        let runtime = runtime_store::Store::new(data_folder.join("caretaker.protected"))?;
        Ok(Self {
            request: CaretakerRequest {
                accounts,
                settings,
                runtime,
                reward_journal: data_folder.join("free-rewards-v1.sqlite3"),
            },
        })
    }

    pub fn history(&self, query: &HistoryQuery) -> Result<HistoryPage, String> {
        self.request.runtime.history(query)
    }

    pub fn read_recovery_options(&self) -> Result<ReadRecoveryOptions, String> {
        let accounts = self.request.accounts.snapshot().map_err(|error| error.to_string())?;
        let settings = self.request.settings.snapshot()?;
        let settings_revision = settings.revision;
        let (runtime_revision, candidates) = self.request.runtime.maintenance_read_candidates(
            &accounts.accounts,
            settings_revision.as_deref(),
        )?;
        let options = candidates
            .into_iter()
            .filter_map(|(account, original_batch)| {
                Some(ReadRecoveryOption {
                    account_id: account.id,
                    account: account.account,
                    channel: account.channel,
                    role: account.primary_role?,
                    original_batch,
                })
            })
            .collect();
        let mut legacy_options = Vec::new();
        if let (Some(crate::settings::TaskSource::Legacy), Some(revision), Some(source)) = (
            settings.task_source, runtime_revision.as_deref(), self.request.settings.legacy_source()?,
        ) {
            for account in &accounts.accounts {
                if !account.enabled || !account.has_password {
                    continue;
                }
                let Some(role) = &account.primary_role else { continue; };
                let kinds = runtime_store::legacy_reconcile::Check::kinds(
                    &self.request.runtime, &source, account, revision,
                )?;
                if !kinds.is_empty() {
                    legacy_options.push(LegacyReadOption {
                        account_id: account.id.clone(), account: account.account.clone(),
                        channel: account.channel, role: role.clone(), kinds,
                    });
                }
            }
        }
        Ok(ReadRecoveryOptions {
            account_revision: accounts.revision,
            settings_revision,
            runtime_revision,
            options,
            legacy_options,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadRecoveryOptions {
    account_revision: Option<String>,
    settings_revision: Option<String>,
    runtime_revision: Option<String>,
    options: Vec<ReadRecoveryOption>,
    legacy_options: Vec<LegacyReadOption>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LegacyReadOption {
    account_id: String,
    account: String,
    channel: crate::login::Channel,
    role: crate::accounts::Binding,
    kinds: Vec<LegacyCareKind>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadRecoveryOption {
    account_id: String,
    account: String,
    channel: crate::login::Channel,
    role: crate::accounts::Binding,
    original_batch: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadRecoveryRequest {
    account_revision: String,
    settings_revision: String,
    runtime_revision: String,
    account_id: String,
    original_batch: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyReconciliationRequest {
    account_revision: String,
    settings_revision: String,
    runtime_revision: String,
    account_id: String,
    kind: LegacyCareKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatusQueryRequest {
    account_revision: String,
    settings_revision: String,
    account_id: String,
    kind: LegacyCareKind,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartRequest {
    pub account_revision: Option<String>,
    pub settings_revision: Option<String>,
    pub runtime_revision: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "target", rename_all = "camelCase", deny_unknown_fields)]
pub enum StopRequest {
    Owner { id: String },
    #[serde(rename_all = "camelCase")]
    StoredIntent { runtime_revision: Option<String> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleView {
    pub account: crate::accounts::Summary,
    pub profile_key: Option<String>,
    pub profile_scope: String,
    pub effective_profile: Option<Value>,
    /// Original row, including unknown historical fields; never accepted as an input.
    pub runtime: Value,
    pub blockers: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerView {
    pub id: String,
    pub phase: String,
    pub stopping: bool,
    pub completed_rounds: u64,
    pub last_run_id: Option<String>,
    pub next_at: Option<i64>,
    pub error: Option<String>,
}
impl From<CaretakerSnapshot> for OwnerView {
    fn from(value: CaretakerSnapshot) -> Self {
        Self {
            id: value.id,
            phase: value.phase,
            stopping: value.stopping,
            completed_rounds: value.completed_rounds,
            last_run_id: value.last_run_id,
            next_at: value.next_at,
            error: value.error,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub observation: u64,
    /// If false, store facts below are absent/unknown, never an empty valid plan.
    pub store_readable: bool,
    pub read_error: Option<String>,
    pub account_revision: Option<String>,
    pub settings_revision: Option<String>,
    pub runtime_revision: Option<String>,
    pub global_profile: Value,
    pub runtime_enabled: Option<bool>,
    pub pending_id: Option<String>,
    /// Full original ledger so records for other/saved-disabled roles remain observable.
    pub runtime: Value,
    pub roles: Vec<RoleView>,
    pub owner: Option<OwnerView>,
    pub blockers: Vec<String>,
    pub daily_native_keys: Vec<String>,
    pub daily_deferred_keys: Vec<String>,
    pub daily_finalization_available: bool,
    pub legacy_reconciliation_available: bool,
}

fn role_view(account: &crate::accounts::Summary, care: &Value, ledger: &Value) -> RoleView {
    let mut blockers = Vec::new();
    let key = account.primary_role.as_ref().and_then(|role| {
        crate::spending::identity(&account.account, account.channel.id(), role.rid, &role.server_id)
            .ok()
    });
    if key.is_none() {
        blockers.push("账号未完整绑定托管角色".into());
    }
    if !account.has_password {
        blockers.push("账号缺少已保存登录资料".into());
    }
    let profile = key.as_ref().and_then(|key| crate::care::for_identity(care, key).ok());
    if let Some(profile) = &profile {
        for (kind,label,task)in[("gem","宝石秘境","gemrealm"),("goldtouch","点金","goldtouch")]{if profile[kind]["enabled"]==true&&!crate::plan(&[task.into()]).is_ok_and(|plan|plan.runnable){blockers.push(format!("{label}托管生产者尚未开放"));}}
        if profile["exploration"]["enabled"] == true {
            for (kind, label) in [("interstellar", "星際開拓"), ("labyrinth", "隕落迷宮")] {
                if profile["exploration"][kind] == true && !crate::plan(&[kind.to_owned()]).is_ok_and(|plan|plan.runnable) {
                    blockers.push(format!("{label}托管运行链尚未接入"));
                }
            }
        }
    }
    let overridden = key.as_ref().is_some_and(|key| care["roles"].get(key).is_some());
    let runtime = key.as_ref().and_then(|key| ledger["roles"].get(key)).cloned().unwrap_or(Value::Null);
    RoleView {
        account: account.clone(),
        profile_key: key,
        profile_scope: if overridden { "role" } else { "global" }.into(),
        effective_profile: profile,
        runtime,
        blockers,
    }
}

fn new_owner(request: CaretakerRequest, owner_lock: File, phase: &str) -> Arc<Coordinator> {
    let id = uuid::Uuid::new_v4().to_string();
    let (returned, _) = watch::channel(false);
    Arc::new(Coordinator {
        id: id.clone(),
        request,
        owner_lock: Mutex::new(Some(Arc::new(owner_lock))),
        cancel: CancellationToken::new(),
        keep_enabled_on_exit: AtomicBool::new(false),
        turn_cancel:Mutex::new(CancellationToken::new()),
        returned,
        stop_commit: tokio::sync::Mutex::new(()),
        snapshot: Mutex::new(CaretakerSnapshot {
            id,
            phase: phase.into(),
            ..CaretakerSnapshot::default()
        }),
    })
}

impl Controller {
    pub fn start_care_status_query(
        &self,
        stores: &Stores,
        expected: StatusQueryRequest,
    ) -> Result<String, String> {
        let request = &stores.request;
        let accounts = request.accounts
            .select_batch(Some(&expected.account_revision), std::slice::from_ref(&expected.account_id))
            .map_err(|error| error.to_string())?;
        let admission = ExecutionAdmission::load(
            &request.settings, Some(&expected.settings_revision), &request.reward_journal,
        )?;
        self.start_status_read(
            Request { accounts, mode: Mode::LoginOnly, concurrency: 1, keys: vec![], admission },
            &request.runtime, expected.kind,
        )
    }

    pub fn start_care_legacy_reconciliation(
        &self,
        stores: &Stores,
        expected: LegacyReconciliationRequest,
    ) -> Result<String, String> {
        let request = &stores.request;
        if request.settings.snapshot()?.task_source != Some(crate::settings::TaskSource::Legacy) {
            return Err("未接入原版托管资料".into());
        }
        let accounts = request.accounts
            .select_batch(Some(&expected.account_revision), std::slice::from_ref(&expected.account_id))
            .map_err(|error| error.to_string())?;
        let admission = ExecutionAdmission::load(
            &request.settings,
            Some(&expected.settings_revision),
            &request.reward_journal,
        )?;
        self.start_legacy_read_recovery(
            Request { accounts, mode: Mode::LoginOnly, concurrency: 1, keys: vec![], admission },
            request.runtime.clone(), &expected.runtime_revision, expected.kind,
        )
    }

    pub fn start_care_read_recovery(
        &self,
        stores: &Stores,
        expected: ReadRecoveryRequest,
    ) -> Result<String, String> {
        let request = &stores.request;
        let accounts = request.accounts
            .select_batch(Some(&expected.account_revision), std::slice::from_ref(&expected.account_id))
            .map_err(|error| error.to_string())?;
        let admission = ExecutionAdmission::load(
            &request.settings,
            Some(&expected.settings_revision),
            &request.reward_journal,
        )?;
        self.start_bound_read_recovery(
            Request { accounts, mode: Mode::LoginOnly, concurrency: 1, keys: vec![], admission },
            request.runtime.clone(),
            Some((&expected.runtime_revision, &expected.original_batch, &expected.settings_revision)),
        )
    }

    /// This owning state remains observable even when app-data/Stores cannot open.
    pub fn care_unavailable_view(&self, error: String) -> Result<View, String> {
        let state = self.state.lock().map_err(|_| "托管状态不可用")?;
        let owner = state.caretaker.as_ref().map(|owner| {
            owner.snapshot.lock().map(|value| value.clone().into()).map_err(|_| "托管拥有者状态不可用")
        }).transpose()?;
        Ok(unavailable(owner, error))
    }

    /// Stopping a registered owner never requires reopening accounts/settings.
    pub async fn stop_care_owner(&self, id: &str) -> Result<(), String> {
        self.stop_caretaker(id).await
    }

    /// Reads current stores only. It never enables, restores, reserves, connects, or starts.
    pub fn care_view(&self, stores: &Stores) -> Result<View, String> {
        let state = self.state.lock().map_err(|_| "托管状态不可用")?;
        let request = state.caretaker.as_ref().map_or(&stores.request, |owner| &owner.request);
        let owner: Option<OwnerView> = state.caretaker.as_ref().map(|owner| {
            owner.snapshot.lock().map(|value| value.clone().into()).map_err(|_| "托管拥有者状态不可用")
        }).transpose()?;
        let data: Result<View, String> = (|| {
        let accounts = request.accounts.snapshot().map_err(|_| "托管账号库读取失败")?;
        let settings = request.settings.snapshot().map_err(|_| "托管方案读取失败")?;
        let runtime = request.runtime.snapshot()?;
        let mut ledger = runtime.ledger.value().clone();
        if let Some(fields) = ledger.as_object_mut() {
            fields.remove(crate::settings::legacy_caretaker_pin::BACKFILL_MARK_FIELD);
        }
        let roles = accounts.accounts.iter().filter(|account| account.enabled)
            .map(|account| role_view(account, &settings.care, &ledger)).collect::<Vec<_>>();
        let mut blockers = Vec::new();
        if state.closing { blockers.push("程序正在收尾退出".into()); }
        if self.power_is_paused(){blockers.push("系统电源暂停，等待原连接收尾".into());}
        if roles.is_empty() { blockers.push("没有已启用且绑定的保存账号".into()); }
        if runtime.has_pending() { blockers.push("原批次预约待核实，未自动恢复或重放".into()); }
        if let Err(error) = request.sources() { blockers.push(error); }
        for role in &roles {
            for error in &role.blockers {
                blockers.push(format!("{}：{error}", role.account.account));
            }
        }
        // A mixed store read is an error, never an executable preview.
        if request.accounts.snapshot().map_err(|_| "托管账号库读取失败")?.revision != accounts.revision
            || request.settings.snapshot()?.revision != settings.revision
            || request.runtime.snapshot()?.revision != runtime.revision {
            return Err("托管资料正在变化，请重新读取".into());
        }
        let (daily_native_keys, daily_deferred_keys) = crate::care::planner::daily_coverage();
        let legacy_reconciliation_available = !runtime.has_pending()
            && runtime.revision.is_some()
            && settings.task_source == Some(crate::settings::TaskSource::Legacy)
            && request.settings.legacy_source()?.is_some()
            && roles.iter().any(|role| runtime_store::legacy_reconcile::has_candidate(&role.runtime));
        Ok(View {
            observation: OBSERVATION.fetch_add(1, Ordering::SeqCst),
            store_readable: true,
            read_error: None,
            account_revision: accounts.revision,
            settings_revision: settings.revision,
            runtime_revision: runtime.revision.clone(),
            global_profile: settings.care,
            runtime_enabled: Some(runtime.is_enabled()),
            pending_id: runtime.pending_id,
            runtime: ledger,
            roles,
            owner: owner.clone(),
            blockers,
            daily_native_keys,
            daily_deferred_keys,
            daily_finalization_available: crate::daily_complete::Coverage::capture().is_ok_and(|coverage|coverage.keys().is_ok_and(|keys|keys.len()==27)),
            legacy_reconciliation_available,
        })
        })();
        Ok(data.unwrap_or_else(|error| unavailable(owner, error)))
    }

    pub fn start_care(&self, stores: &Stores, expected: StartRequest) -> Result<String, String> {
        self.activate_care(stores, Some(expected))?
            .ok_or_else(|| "托管未启动，请重新读取状态".into())
    }

    /// A saved inactive or unresolved plan is never enabled by reopening.
    pub fn resume_saved_care(&self, stores: &Stores) -> Result<Option<String>, String> {
        self.activate_care(stores, None)
    }

    #[cfg(all(test, windows))]
    pub(crate) fn start_caretaker(&self, request: CaretakerRequest) -> Result<String, String> {
        self.resume_saved_care(&Stores { request })?
            .ok_or_else(|| "周期托管未启用、已运行或有原预约待结算，未自动恢复".into())
    }

    fn activate_care(&self, stores: &Stores, expected: Option<StartRequest>) -> Result<Option<String>, String> {
        let runtime_revision = if let Some(expected) = &expected {
            expected.runtime_revision.clone()
        } else {
            let runtime = stores.request.runtime.snapshot()?;
            if !runtime.is_enabled() || runtime.has_pending() {
                return Ok(None);
            }
            runtime.revision
        };
        let executor = tokio::runtime::Handle::try_current().map_err(|_| "托管运行环境尚未就绪")?;
        let sources = stores.request.sources()?;
        if sources.accounts.accounts.iter().all(|account| !account.enabled)
            || expected.as_ref().is_some_and(|expected| {
                sources.accounts.revision != expected.account_revision
                    || sources.settings_revision != expected.settings_revision
            }) {
            return Err("托管账号或设置已变化，请重新读取有效方案".into());
        }
        let mut state = self.state.lock().map_err(|_| "托管状态不可用")?;
        if expected.is_none() && state.caretaker.is_some() {
            return Ok(None);
        }
        if self.power_is_paused() || state.closing || state.caretaker.is_some() || state.caretaker_turn.is_some() {
            return Err("托管仍在运行或收尾，未重复启动".into());
        }
        let owner_lock = stores.request.runtime.acquire_owner()?;
        sources.recheck(&stores.request)?;
        let runtime = stores.request.runtime.snapshot()?;
        if runtime.revision != runtime_revision || runtime.has_pending() {
            if expected.is_none() {
                return Ok(None);
            }
            return Err("原托管记录已变化或有预约待核实，未自动恢复".into());
        }
        if expected.is_none() && !runtime.is_enabled() {
            return Ok(None);
        }
        let owner = new_owner(stores.request.clone(), owner_lock, "starting");
        // Publish the same owner before the durable enabled append. If the append fails
        // before/after COMMIT, keep this owner for original stop and never restore before.
        state.caretaker = Some(owner.clone());
        if !runtime.is_enabled() {
            let enabled = stores.request.runtime.set_enabled(runtime.revision.as_deref(), true)
                .and_then(|_| after_enabled_commit());
            if let Err(error) = enabled {
                owner.request_stop();
                owner.phase("stopRequired", Some("托管启用保存未确认，请重试停止后重新读取"));
                owner.returned.send_replace(true);
                let _ = error;
                return Err("托管启用保存未确认，已保留原停止拥有者".into());
            }
        }
        owner.phase("waiting", None);
        let id = owner.id.clone();
        let controller = self.clone();
        executor.spawn(async move { controller.caretaker_loop(owner).await; });
        Ok(Some(id))
    }

    pub async fn stop_care(&self, stores: &Stores, input: StopRequest) -> Result<(), String> {
        match input {
            StopRequest::Owner { id } => self.stop_care_owner(&id).await,
            StopRequest::StoredIntent { runtime_revision } => {
                // Explicitly stop a saved intent after reopening. This never claims or
                // restores a pending batch and cannot stop a different live owner.
                let owner = {
                    let mut state = self.state.lock().map_err(|_| "托管状态不可用")?;
                    if state.closing || state.caretaker.is_some() || state.caretaker_turn.is_some() {
                        return Err("托管拥有者已变化，请按当前ID停止".into());
                    }
                    let owner_lock = stores.request.runtime.acquire_owner()?;
                    let runtime = stores.request.runtime.snapshot()?;
                    if runtime.revision != runtime_revision {
                        return Err("托管记录已变化，请重新读取后停用".into());
                    }
                    let owner = new_owner(stores.request.clone(), owner_lock, "stopRequired");
                    owner.request_stop();
                    owner.returned.send_replace(true);
                    state.caretaker = Some(owner.clone());
                    owner
                };
                self.join_caretaker_stop(owner).await
            }
        }
    }
}

fn unavailable(owner: Option<OwnerView>, error: String) -> View {
    let (daily_native_keys, daily_deferred_keys) = crate::care::planner::daily_coverage();
    View {
        observation: OBSERVATION.fetch_add(1, Ordering::SeqCst), store_readable: false,
        read_error: Some(error), account_revision: None, settings_revision: None, runtime_revision: None,
        global_profile: Value::Null, runtime_enabled: None, pending_id: None, runtime: Value::Null,
        roles: vec![], owner, blockers: vec!["托管资料读取失败，保留原拥有者并禁止启动".into()],
        daily_native_keys, daily_deferred_keys, daily_finalization_available: false,
        legacy_reconciliation_available: false,
    }
}

#[cfg(all(test, windows))]
#[path = "batch_caretaker_desktop_tests.rs"]
mod tests;
