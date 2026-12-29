//! Existing durable caretaker reservation, bound to its actual exploration producer.
use super::*;
use crate::{accounts::AccountGuard, assets::SessionNonce, economic_callers::ExecutionAdmission,
    login::{gateway::Role, service::SchedulerTime}};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::care) enum Disposition { NotStarted, Complete, Retryable, Blocked }
#[derive(Clone)]
pub(in crate::care) struct Report { pub(in crate::care) identity: String, pub(in crate::care) at: i64, pub(in crate::care) disposition: Disposition, pub(in crate::care) gem:Option<Value> }
struct Inner {
    store: Store, pending: Pending, digest: String, execution: ExecutionAdmission,
    settings_revision: String, revision: String, plan: Plan, clock: SchedulerTime,
    guards: BTreeMap<String, AccountGuard>, roles: Mutex<BTreeMap<String, std::sync::Weak<ExplorationRole>>>,
}
pub(crate) struct ExplorationExecution(Arc<Inner>);
enum State { Selected, Started(SessionNonce), Reported(Report) }
pub(crate) struct ExplorationRole {
    inner: Arc<Inner>, account: String, channel: String, role: Role, identity: String,
    guard: AccountGuard, state: Mutex<State>,
}
impl Inner {
    fn original(&self) -> Result<()> {
        self.plan.exploration_kind().map(|_| ())
    }
    fn reservation_current(&self) -> Result<()> {
        self.original()?;
        let loaded = journal::load(&self.store)?;
        let pending = loaded.document.pending.as_ref().ok_or_else(error)?;
        if loaded.revision.as_deref() != Some(self.revision.as_str()) || loaded.document.state["enabled"] != true
            || pending.id != self.pending.id || pending.digest()? != self.digest {
            return Err("原探索托管已停止或预约已变化".into());
        }
        Ok(())
    }
    fn current(&self) -> Result<()> {
        self.reservation_current()?; self.execution.recheck_settings()
    }
    fn at(&self) -> Result<i64> { self.clock.estimated_seconds().map(|now| now.max(self.plan.captured_at())) }
}
impl Store {
    pub(crate) fn bind_exploration(&self, reservation: &Reservation, plan: &Plan, execution: &ExecutionAdmission,
        selection: &crate::accounts::BatchSelection, clock: &SchedulerTime) -> Result<ExplorationExecution> {
        if !Arc::ptr_eq(&self.owner, &reservation.owner) { return Err(error()); }
        let mut bound = reservation.execution_bound.lock().map_err(|_| error())?;
        if *bound { return Err("原探索预约已绑定，未重复启动".into()); }
        let loaded = journal::load(self)?;
        let pending = loaded.document.pending.as_ref().ok_or_else(error)?;
        if loaded.revision.as_deref() != Some(reservation.revision()) || loaded.document.state["enabled"] != true
            || pending.id != reservation.id || pending.digest()? != reservation.pending_digest
            || serde_json::to_value(&pending.witness).map_err(|_| error())? != serde_json::to_value(plan.witness()?).map_err(|_| error())? { return Err(error()); }
        let (_, replay) = pending.plan()?;
        if replay.evidence() != plan.evidence() { return Err(error()); }
        plan.exploration_time(clock.fresh_seconds()?)?;
        execution.exploration_profile(&pending.witness.settings)?;
        selection.recheck().map_err(|error| error.to_string())?;
        plan.exploration_accounts(&selection.iter().map(|(summary, _)| summary.clone()).collect::<Vec<_>>())?;
        let mut guards = BTreeMap::new();
        for (summary, account) in selection.iter() {
            let binding = account.binding.as_ref().ok_or_else(error)?;
            let identity = crate::spending::identity(&account.account, account.channel.id(), binding.rid, &binding.server_id).map_err(|_| error())?;
            plan.exploration_profile(&identity, &pending.witness.settings)?;
            let guard = selection.guard_for(&summary.id).map_err(|error| error.to_string())?.ok_or_else(error)?;
            if guards.insert(identity, guard).is_some() { return Err(error()); }
        }
        let owner = ExplorationExecution(Arc::new(Inner { store: self.clone(), pending: pending.clone(), digest: reservation.pending_digest.clone(),
            execution: execution.clone(), settings_revision: execution.settings_revision().ok_or_else(error)?.into(), revision: reservation.revision.clone(), plan: replay,
            clock: clock.clone(), guards, roles: Mutex::new(BTreeMap::new()) }));
        owner.0.current()?; *bound = true; Ok(owner)
    }
}
impl ExplorationExecution {
    pub(crate) fn select(&self, guard: AccountGuard, account: &str, channel: &str, role: &Role) -> Result<Arc<ExplorationRole>> {
        self.0.current()?; guard.recheck().map_err(|error| error.to_string())?;
        guard.require_original(account, channel, role).map_err(|error| error.to_string())?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id).map_err(|_| error())?;
        if self.0.guards.get(&identity).is_none_or(|original| !original.same(&guard)) { return Err(error()); }
        let original = self.0.pending.witness.accounts.iter().find(|original| original.enabled && original.has_password
            && original.account == account && original.channel.id() == channel && original.primary_role.as_ref().is_some_and(|binding|
                binding.rid == role.rid && binding.server_id == role.server_id && binding.name == role.name)).ok_or_else(error)?;
        let _ = original;
        let owner = Arc::new(ExplorationRole { inner: self.0.clone(), account: account.into(), channel: channel.into(), role: role.clone(),
            identity: identity.clone(), guard, state: Mutex::new(State::Selected) });
        let mut roles = self.0.roles.lock().map_err(|_| error())?;
        if roles.contains_key(&identity) { return Err("原探索角色已选择，未重复启动".into()); }
        roles.insert(identity, Arc::downgrade(&owner)); Ok(owner)
    }
    pub(crate) fn settle(&self, reservation: &Reservation) -> Result<Snapshot> {
        self.0.original()?;
        if !Arc::ptr_eq(&self.0.store.owner, &reservation.owner) || reservation.id != self.0.pending.id
            || reservation.pending_digest != self.0.digest { return Err(error()); }
        let roles = self.0.roles.lock().map_err(|_| error())?;
        if roles.keys().cloned().collect::<BTreeSet<_>>() != self.0.plan.exploration_identities()?.into_iter().collect() { return Err(error()); }
        let mut reports = Vec::with_capacity(roles.len());
        for role in roles.values() {
            let role = role.upgrade().ok_or_else(error)?; role.original()?;
            let state = role.state.lock().map_err(|_| error())?;
            let State::Reported(report) = &*state else { return Err("原探索执行未返回，预约保留".into()); };
            reports.push(report.clone());
        }
        let completion = Completion::from_exploration(&self.0.plan, &reports)?;
        let current = self.0.store.snapshot()?;
        self.0.store.finish_tracked(current.revision.as_deref(), reservation, completion, &self.0.settings_revision)
    }
}
impl ExplorationRole {
    fn original(&self) -> Result<()> {
        self.inner.original()?;
        self.guard.require_original(&self.account, &self.channel, &self.role).map_err(|error| error.to_string())?;
        if crate::spending::identity(&self.account, &self.channel, self.role.rid, &self.role.server_id).map_err(|_| error())? != self.identity { return Err(error()); }
        self.inner.plan.exploration_profile(&self.identity, &self.inner.pending.witness.settings)
    }
    pub(crate) fn kind(&self) -> Result<&str> { self.original()?; self.inner.plan.exploration_kind() }
    pub(crate) fn same(&self, other: &Self) -> bool { std::ptr::eq(self, other) }
    pub(crate) fn options(&self, kind: &str, original: &Value) -> Result<Value> {
        self.original()?; if self.kind()? != kind { return Err(error()); }
        self.inner.plan.exploration_options(&self.identity, original)
    }
    /// Immutable receipt evidence only. The native admission still owns every send.
    pub(crate) fn receipt_selection(&self, kind: &str, protected_care: &Value) -> Result<Value> {
        self.original()?; self.inner.current()?;
        if self.kind()? != kind || crate::care::validate(protected_care)? != crate::care::validate(&self.inner.pending.witness.settings)? {
            return Err("探索原保护配置与托管预约不符".into());
        }
        self.inner.plan.exploration_profile(&self.identity, protected_care)?;
        Ok(json!({"kind":"caretaker-exploration-v1","task":kind,"identity":self.identity,"account":self.account,
            "channel":self.channel,"rid":self.role.rid,"server":self.role.server_id,"name":self.role.name}))
    }
    pub(crate) fn require_execution(&self, execution: &ExecutionAdmission) -> Result<()> {
        self.original()?; self.inner.execution.exploration_same_origin(execution)
    }
    pub(crate) fn start_actor(&self, execution: &ExecutionAdmission, guard: &AccountGuard, account: &str, channel: &str,
        role: &Role, nonce: SessionNonce, now: i64) -> Result<()> {
        self.require_execution(execution)?; self.inner.current()?; self.guard.recheck().map_err(|error| error.to_string())?;
        if !self.guard.same(guard) || self.account != account || self.channel != channel || self.role.rid != role.rid
            || self.role.server_id != role.server_id || self.role.name != role.name { return Err(error()); }
        self.inner.plan.exploration_time(now)?;
        let mut state = self.state.lock().map_err(|_| error())?;
        if !matches!(*state, State::Selected) { return Err("原探索角色已进入执行，未重复绑定".into()); }
        *state = State::Started(nonce); Ok(())
    }
    pub(crate) fn read_original(&self, nonce: SessionNonce) -> Result<()> {
        self.original()?;
        if !matches!(*self.state.lock().map_err(|_| error())?, State::Started(original) if original == nonce) { return Err("原探索执行已结束或属于其他连接".into()); }
        Ok(())
    }
    pub(crate) fn read_current(&self, nonce: SessionNonce) -> Result<()> {
        self.read_original(nonce)?; self.inner.current()?; self.guard.recheck().map_err(|error| error.to_string())
    }
    /// Internal reservation/account check only. The enclosing native admission
    /// still checks its SAME retained Original.current (protected bytes and all
    /// source files) before returning any send permission. No settings snapshot
    /// is rebuilt inside that same synchronous physical-source check.
    pub(crate) fn read_native_owner(&self, nonce: SessionNonce) -> Result<()> {
        self.read_original(nonce)?; self.inner.reservation_current()?;
        self.inner.execution.exploration_source_lease_current()?;
        self.guard.recheck().map_err(|error|error.to_string())
    }
    fn report(&self, nonce: SessionNonce, disposition: Disposition) -> Result<()> {
        self.read_original(nonce)?;
        let report = Report { identity: self.identity.clone(), at: self.inner.at()?, disposition,gem:None };
        let mut state = self.state.lock().map_err(|_| error())?;
        if !matches!(*state, State::Started(original) if original == nonce) { return Err(error()); }
        *state = State::Reported(report); Ok(())
    }
    pub(crate) fn report_interstellar(&self, admission: &crate::login::service::interstellar::InterstellarAdmission,
        report: &crate::transport::interstellar_native::InterstellarReport, _successful: bool) -> Result<()> {
        if self.kind()? != "interstellar" || admission.caretaker_owner().is_none_or(|owner| !self.same(owner)) { return Err(error()); }
        admission.original()?;
        let complete = !report.preview && !report.pending && report.stopped.is_none() && (report.all_finished || report.exhausted);
        self.report(admission.nonce(), if complete { Disposition::Complete } else if !report.pending && !report.caretaker_attempted() { Disposition::Retryable } else { Disposition::Blocked })
    }
    pub(crate) fn report_labyrinth(&self, admission: &crate::login::service::labyrinth::LabyrinthAdmission,
        report: &crate::transport::labyrinth_native::LabyrinthReport, _successful: bool) -> Result<()> {
        if self.kind()? != "labyrinth" || admission.caretaker_owner().is_none_or(|owner| !self.same(owner)) { return Err(error()); }
        admission.original()?;
        let complete = !report.preview && !report.pending && report.stopped.is_none() && (report.all_finished || report.idle);
        self.report(admission.nonce(), if complete { Disposition::Complete } else if !report.pending && !report.caretaker_attempted() { Disposition::Retryable } else { Disposition::Blocked })
    }
    pub(crate) fn report_actor_failure(&self, nonce: SessionNonce) -> Result<()> { self.report(nonce, Disposition::Blocked) }
    pub(crate) fn finish_service_failure(&self, nonce: SessionNonce, pending: bool) -> Result<()> {
        let started = matches!(*self.state.lock().map_err(|_| error())?, State::Started(_));
        if started { self.report(nonce, if pending { Disposition::Blocked } else { Disposition::Retryable }) }
        else { self.finish_before_actor(pending) }
    }
    /// Called only before a native Actor was bound. No gameplay call exists in this state.
    pub(crate) fn finish_before_actor(&self, pending: bool) -> Result<()> {
        self.original()?;
        let mut state = self.state.lock().map_err(|_| error())?;
        if matches!(*state, State::Selected) {
            *state = State::Reported(Report { identity: self.identity.clone(), at: self.inner.at()?,
                gem:None,disposition: if pending { Disposition::Blocked } else { Disposition::NotStarted } });
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[path = "runtime_exploration_tests.rs"]
mod tests;

impl ExplorationRole{pub(crate) fn report_gemrealm(&self,admission:&crate::login::service::gemrealm::GemrealmAdmission,report:&crate::transport::gemrealm_native::Report)->Result<()>{if self.kind()?!= "gem"||admission.caretaker_owner().is_none_or(|o|!self.same(o)){return Err(error());}admission.original()?;self.read_original(admission.nonce())?;let at=self.inner.at()?;let complete=!report.preview&&!report.pending&&report.stopped.is_none()&&report.satisfied;let retryable=!report.pending&&report.fights+report.resumed+report.bought+report.abandoned+report.formations==0;let snapshot=report.last.as_ref().and_then(|snapshot|snapshot.get("state")).cloned().unwrap_or(Value::Null);let occupied=snapshot["occupy_page_id"].as_u64().is_some_and(|n|n>0);let end=snapshot["end_time"].as_i64().unwrap_or(0);let value=json!({"ok":complete,"retryable":retryable,"occupied":occupied,"end_time":end,"snapshot":snapshot});let mut state=self.state.lock().map_err(|_|error())?;if !matches!(*state,State::Started(n)if n==admission.nonce()){return Err(error());}*state=State::Reported(Report{identity:self.identity.clone(),at,disposition:if complete{Disposition::Complete}else if retryable{Disposition::Retryable}else{Disposition::Blocked},gem:Some(value)});Ok(())}}
impl ExplorationRole{pub(crate) fn report_pointgold(&self,scope:&Arc<crate::login::service::periodic_gold::Scope>,facts:&crate::free_rewards::periodic_gold::PointGoldFacts)->Result<()>{if self.kind()?!="goldtouch"||!self.same(scope.owner()){return Err(error());}facts.require_scope(scope)?;self.read_original(scope.nonce())?;self.report(scope.nonce(),if facts.complete(){Disposition::Complete}else{Disposition::Blocked})}}
