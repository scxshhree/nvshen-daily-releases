//! Exact original Context, Operation, account, role, settings and lease owner.
use super::*;
use crate::{
    accounts::{AccountGuard, SendPermit},
    assets::SessionNonce,
    codec::Codec,
    economic_callers::ExecutionAdmission,
    legacy_admission::guildboss::GuildGuard,
    login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{
        stonedun_clock::StonedunClockScope, Constraints, NativeClock, NativeTime, RunScope,
    },
    settings::{account_source::Custody, guildboss::Original},
    transport::{Cause, Packet},
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex as ClockMutex, Weak};
struct Held {
    daily: Option<Arc<crate::care::runtime_store::daily190::DailyRole190>>,
    execution: ExecutionAdmission,
    original: Original,
    options: Value,
    workspace_policy: Option<crate::spending::Policy>,
    account: AccountGuard,
    custody: Custody,
    role: Role,
    account_name: String,
    channel: String,
    nonce: SessionNonce,
    generation: Weak<AtomicU64>,
    operation_generation: u64,
    live: Weak<AtomicBool>,
    cancel: CancellationToken,
    observer: crate::transport::Observer,
    account_lease: LeaseWitness,
    role_lease: LeaseWitness,
    clock: ClockMutex<StonedunClockScope>,
}
#[derive(Clone)]
pub(crate) struct Admission(Arc<Held>);
impl Admission {
    pub(crate) fn bind_daily(
        mut self,
        owner: Arc<crate::care::runtime_store::daily190::DailyRole190>,
        execution: &ExecutionAdmission,
        guard: &AccountGuard,
    ) -> Result<Self, String> {
        if self.0.daily.is_some() {
            return Err("Guildboss DAILY admission already bound".into());
        }
        owner.original_for(
            execution,
            guard,
            self.account(),
            self.channel(),
            self.role(),
        )?;
        owner.read_current_guildboss(self.nonce())?;
        let held =
            Arc::get_mut(&mut self.0).ok_or("Original guildboss admission already shared")?;
        held.daily = Some(owner);
        self.current()?;
        Ok(self)
    }
    pub(crate) fn daily_owner(
        &self,
    ) -> Option<&Arc<crate::care::runtime_store::daily190::DailyRole190>> {
        self.0.daily.as_ref()
    }
    pub(crate) fn effective_options(&self) -> Result<crate::guildboss::Options, String> {
        if let Some(owner)=&self.0.daily {
            if owner.complete_guildboss_options_v8(&self.0.execution)?.is_some() {
                return crate::guildboss::Options::complete_daily(self.options());
            }
            crate::guildboss::Options::daily(self.options())
        } else {
            crate::guildboss::Options::parse(self.options())
        }
    }
    pub(crate) fn same(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
    pub(crate) fn options(&self) -> &Value {
        &self.0.options
    }
    pub(crate) fn role(&self) -> &Role {
        &self.0.role
    }
    pub(crate) fn account(&self) -> &str {
        &self.0.account_name
    }
    pub(crate) fn channel(&self) -> &str {
        &self.0.channel
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.0.nonce
    }
    pub(crate) fn cancel(&self) -> &CancellationToken {
        &self.0.cancel
    }
    pub(crate) fn journal_path(&self) -> std::path::PathBuf {
        self.0.original.journal_path()
    }
    pub(crate) fn source_guard(&self) -> Result<Option<GuildGuard>, String> {
        self.0.original.source().map(|_| {
            let role = self.role();
            GuildGuard::capture(&self.0.original, &self.identity()?, role.rid, &role.server_id)
        }).transpose()
    }
    pub(crate) fn identity(&self) -> Result<String, String> {
        crate::spending::identity(
            self.account(),
            self.channel(),
            self.role().rid,
            &self.role().server_id,
        )
        .map_err(|e| e.to_string())
    }
    pub(crate) fn policy(&self) -> Result<crate::spending::Policy, String> {
        self.current()?;
        if self.0.original.is_local_workspace() {
            return self.0.workspace_policy.clone().ok_or("本机公会 Boss 购买需要先保存该角色适用的钻石预算".into());
        }
        self.0.execution.guildboss_policy(&self.identity()?)
    }
    pub(crate) fn original(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("admission.original");
        #[cfg(all(test, windows))]
        let deep_daily_original = crate::transport::guildboss::cost_test("admission.daily.original");
        if let Some(owner) = &self.0.daily {
            owner.read_original_guildboss(self.nonce())?;
        }
        #[cfg(all(test, windows))]
        drop(deep_daily_original);
        self.0.original.original()?;
        self.0.custody.check_result_custody()?;
        self.0
            .account
            .require_original(self.account(), self.channel(), self.role())
            .map_err(|e| e.to_string())
    }
    fn live(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("admission.live");
        if self.cancel().is_cancelled()
            || !self.0.observer.is_connected()
            || self
                .0
                .generation
                .upgrade()
                .is_none_or(|v| v.load(Ordering::SeqCst) != self.0.operation_generation)
            || self
                .0
                .live
                .upgrade()
                .is_none_or(|v| !v.load(Ordering::SeqCst))
        {
            return Err("Original guildboss operation ended".into());
        }
        self.0.account_lease.recheck()?;
        self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("admission.current");
        #[cfg(all(test, windows))]
        let deep_daily_current = crate::transport::guildboss::cost_test("admission.daily.current");
        if let Some(owner) = &self.0.daily {
            owner.read_current_guildboss(self.nonce())?;
        }
        #[cfg(all(test, windows))]
        drop(deep_daily_current);
        self.original()?;
        self.live()?;
        #[cfg(all(test, windows))]
        let deep_account = crate::transport::guildboss::cost_test("admission.account.current");
        self.0.account.recheck().map_err(|e| e.to_string())?;
        #[cfg(all(test, windows))]
        drop(deep_account);
        #[cfg(all(test, windows))]
        let deep_source1 = crate::transport::guildboss::cost_test("admission.account-source.current1");
        self.0.custody.check_current()?;
        #[cfg(all(test, windows))]
        drop(deep_source1);
        #[cfg(all(test, windows))]
        let deep_settings = crate::transport::guildboss::cost_test("admission.settings.current");
        self.0.original.current()?;
        #[cfg(all(test, windows))]
        drop(deep_settings);
        #[cfg(all(test, windows))]
        let deep_source2 = crate::transport::guildboss::cost_test("admission.account-source.current2");
        self.0.custody.check_current()?;
        #[cfg(all(test, windows))]
        drop(deep_source2);
        self.live()
    }
    pub(crate) fn deadline(&self) -> Result<tokio::time::Instant, Cause> {
        self.0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .deadline()
    }
    pub(crate) fn day(&self) -> Result<i64, Cause> {
        Ok(self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?.day())
    }
    pub(crate) fn check_actor(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
        control: bool,
        refresh: bool,
    ) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("admission.actor-check");
        self.current().map_err(|_| Cause::ScopeChanged)?;
        let mut held = self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?;
        if refresh {
            held.clock_query_precheck(codec, nonce, role)?;
        } else if control {
            let now = held
                .check_control_actor(codec, nonce, role, clock, epoch)?
                .0
                .server_time()?;
            if let Some(owner) = &self.0.daily {
                owner
                    .check_native_time190(now)
                    .map_err(|_| Cause::ScopeChanged)?;
            }
        } else {
            let now = held
                .check_result_actor(codec, nonce, role, clock, epoch)?
                .0
                .server_time()?;
            if let Some(owner) = &self.0.daily {
                owner
                    .check_native_time190(now)
                    .map_err(|_| Cause::ScopeChanged)?;
            }
        }
        drop(held);
        self.current().map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn send_permit(&self) -> Result<SendPermit, String> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("admission.send-permit");
        self.current()?;
        self.0.account.send_permit().map_err(|e| e.to_string())
    }
    pub(crate) fn evidence(&self) -> Result<Value, String> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("admission.evidence");
        self.original()?;
        let mut evidence = json!({"source":self.0.original.evidence(self.options()),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        if self.0.daily.is_some() {
            evidence["executionProfile"] = if self.0.daily.as_ref().ok_or("Original daily owner missing")?.native_complete_v8()?{json!({"schema":2,"task":"guildboss","mode":"DAILY_V8"})}else{json!({"schema":1,"task":"guildboss","mode":"DAILY"})};
        }
        Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_guildboss(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        scope: &RunScope,
        clock: &NativeTime,
        constraints: &Constraints,
    ) -> Result<Admission, String> {
        self.active(operation)?;
        let role = context
            .selected
            .as_ref()
            .ok_or("Original guildboss role missing")?;
        let session = context
            .session
            .as_ref()
            .ok_or("Original guildboss Session missing")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("公會Boss需要原始已保存账号")?;
        let original = execution.guildboss_original()?;
        original.current()?;
        account
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let custody = account
            .recruit_source_custody(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let identity = crate::spending::identity(&context.account, context.channel.id(), role.rid, &role.server_id)
            .map_err(|e| e.to_string())?;
        let workspace_policy = original.workspace_policy(&identity)?;
        let mut options = original.options().clone();
        if original.is_local_workspace() && workspace_policy.is_none() {
            if let Some(row) = options.as_object_mut() {
                row.insert("buy_limit".into(), json!(0));
            }
        }
        let native = StonedunClockScope::capture(scope, clock, session, role, constraints, 180)
            .map_err(|e| e.to_string())?;
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("Original guildboss role lease missing")?;
        let value = Admission(Arc::new(Held {
            daily: None,
            execution: execution.clone(),
            original,
            options,
            workspace_policy,
            account: account.clone(),
            custody,
            role: role.clone(),
            account_name: context.account.to_string(),
            channel: context.channel.id().into(),
            nonce: session.scope_nonce(),
            generation: Arc::downgrade(&self.generation),
            operation_generation: operation.generation,
            live: Arc::downgrade(&operation.guildboss_live),
            cancel: operation.cancel.clone(),
            observer: session.observer(),
            account_lease: context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease: role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            clock: ClockMutex::new(native),
        }));
        value.current()?;
        self.active(operation)?;
        Ok(value)
    }
}
