//! 商店购买-only original Context/Operation/role/source native admission.
use super::*;
use crate::{
    accounts::{AccountGuard, SendPermit},
    assets::SessionNonce,
    codec::Codec,
    economic_callers::ExecutionAdmission,
    login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{
        shop_purchase_clock::ShopPurchaseClockScope, Constraints, NativeClock, NativeTime, RunScope,
    },
    settings::{account_source::Custody, shop_purchase::Original},
    transport::{Cause, Packet},
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex as ClockMutex, Weak};

macro_rules! admission_observed {
    ($point:literal,$rid:expr,$result:expr) => {{
        let result = $result;
        #[cfg(all(test, windows))]
        if let Err(error) = &result {
            eprintln!(
                "[shop_purchase-admission-refusal] point={} rid={} error={:?}",
                $point, $rid, error
            );
        }
        result
    }};
}
struct Held {
    reward: Option<Arc<crate::receipts::shop_purchase_fence::RewardFence>>,
    execution: ExecutionAdmission,
    original: Original,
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
    clock: ClockMutex<ShopPurchaseClockScope>,
    options: crate::shop_purchase::Options,
    settings_lease: Option<crate::settings::shop_purchase::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct ShopPurchaseAdmission(Arc<Held>);
impl ShopPurchaseAdmission {
    pub(crate) fn reward_current(&self) -> Result<(), String> {
        match &self.0.reward {
            Some(reward) => reward.current(),
            None if !self.0.options.writes() => Ok(()),
            None => Err("Original shop_purchase mutation reward fence missing".into()),
        }
    }
    pub(crate) fn reward_lease(
        &self,
    ) -> Result<crate::receipts::shop_purchase_fence::RewardLease, String> {
        self.0
            .reward
            .as_ref()
            .ok_or("Original shop_purchase mutation reward fence missing")?
            .lease(&self.journal_path())
    }
    pub(crate) fn policy(&self) -> Result<crate::spending::Policy, String> {
        self.current()?;
        let identity=self.identity()?;
        if self.0.original.is_local_workspace() {self.0.original.workspace_spending_policy(&identity)}
        else {self.0.execution.guildboss_policy(&identity)}
    }
    pub(crate) fn full_approval(&self) -> bool { self.0.execution.full_approval() }
    pub(crate) fn options(&self) -> &crate::shop_purchase::Options {
        &self.0.options
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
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
    pub(crate) fn source_folder(&self) -> Option<&std::path::Path> {
        self.0.original.source()
    }
    pub(crate) fn identity(&self) -> Result<String, String> {
        crate::spending::identity(
            &self.0.account_name,
            &self.0.channel,
            self.role().rid,
            &self.role().server_id,
        )
        .map_err(|e| e.to_string())
    }
    pub(crate) fn original(&self) -> Result<(), String> {
        if let Some(lease) = &self.0.settings_lease {
            lease.current()?;
        }
        self.0.original.original()?;
        self.0.custody.check_result_custody()?;
        self.0
            .account
            .require_original(&self.0.account_name, &self.0.channel, self.role())
            .map_err(|e| e.to_string())
    }
    pub(crate) fn live(&self) -> Result<(), String> {
        if tokio::time::Instant::now() >= self.deadline().map_err(|e| e.to_string())?
            || self.0.cancel.is_cancelled()
            || !self.0.observer.is_connected()
            || self
                .0
                .generation
                .upgrade()
                .is_none_or(|value| value.load(Ordering::SeqCst) != self.0.operation_generation)
            || self
                .0
                .live
                .upgrade()
                .is_none_or(|value| !value.load(Ordering::SeqCst))
        {
            return Err("Original shop_purchase operation ended".into());
        }
        self.0.account_lease.recheck()?;
        self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self) -> Result<(), String> {
        admission_observed!("current-original", self.role().rid, self.original())?;
        admission_observed!("current-life", self.role().rid, self.live())?;
        admission_observed!(
            "current-process",
            self.role().rid,
            super::super::legacy_process::ensure_absent()
        )?;
        admission_observed!(
            "current-account",
            self.role().rid,
            self.0.account.recheck().map_err(|e| e.to_string())
        )?;
        admission_observed!(
            "current-custody",
            self.role().rid,
            self.0.custody.check_current()
        )?;
        admission_observed!(
            "current-settings",
            self.role().rid,
            self.0.original.current()
        )?;
        admission_observed!(
            "current-custody",
            self.role().rid,
            self.0.custody.check_current()
        )?;
        admission_observed!("current-life", self.role().rid, self.live())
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
    pub(crate) fn clock_after_current(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
        control: bool,
        refresh: bool,
    ) -> Result<(), Cause> {
        let mut held = self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?;
        if refresh {
            admission_observed!(
                "actor-clock-refresh",
                self.role().rid,
                held.clock_query_precheck(codec, nonce, role)
            )?;
        } else if control {
            admission_observed!(
                "actor-control-clock",
                self.role().rid,
                held.check_control_actor(codec, nonce, role, clock, epoch)
            )?
            .0
            .server_time()?;
        } else {
            admission_observed!(
                "actor-result-clock",
                self.role().rid,
                held.check_result_actor(codec, nonce, role, clock, epoch)
            )?
            .0
            .server_time()?;
        }
        drop(held);
        Ok(())
    }
    pub(crate) fn control_time_actor(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<i64, Cause> {
        admission_observed!("actor-admission-current", self.role().rid, self.current())
            .map_err(|_| Cause::ScopeChanged)?;
        self.0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .check_control_actor(codec, nonce, role, clock, epoch)?
            .0
            .server_time()
    }
    pub(crate) fn send_permit(&self) -> Result<SendPermit, String> {
        self.current()?;
        self.0.account.send_permit().map_err(|e| e.to_string())
    }
    pub(crate) fn evidence(&self) -> Result<Value, String> {
        self.original()?;
        let evidence = json!({"source":self.0.original.evidence(),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_shop_purchase(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        scope: &RunScope,
        clock: &NativeTime,
        constraints: &Constraints,
        task: &str,
    ) -> Result<ShopPurchaseAdmission, String> {
        self.active(operation)?;
        let role = context
            .selected
            .as_ref()
            .ok_or("商店购买 original role missing")?;
        let session = context
            .session
            .as_ref()
            .ok_or("商店购买 original Session missing")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("商店购买 requires saved account selection")?;
        let original = execution.shop_purchase_original()?;
        original.current()?;
        account
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let custody = account
            .recruit_source_custody(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let native = ShopPurchaseClockScope::capture(scope, clock, session, role, constraints)
            .map_err(|e| e.to_string())?;
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("商店购买 original role lease missing")?;
        let options = crate::shop_purchase::Options::for_task(task, original.options().get(task))?;
        if options.writes() && original.source().is_none() {
            return Err("商店购买原始配置来源缺失".into());
        }
        let settings_lease = if options.writes() {
            Some(original.mutation_lease()?)
        } else {
            None
        };
        // The original readonly preview precedes mutation-pending fences. Its
        // AccountGuard/role/source/clock checks remain the same; it has no SQL
        // mutation lease and cannot later obtain one through this admission.
        let reward = if options.writes() {
            Some(Arc::new(
                crate::receipts::shop_purchase_fence::RewardFence::capture(
                    &execution.reward_admission().journal_path,
                    account
                        .reward_role_aliases(&context.account, context.channel.id(), role)
                        .map_err(|e| e.to_string())?,
                )?,
            ))
        } else {
            None
        };
        let held = ShopPurchaseAdmission(Arc::new(Held {
            reward,
            execution: execution.clone(),
            original,
            account: account.clone(),
            custody,
            role: role.clone(),
            account_name: context.account.to_string(),
            channel: context.channel.id().into(),
            nonce: session.scope_nonce(),
            generation: Arc::downgrade(&self.generation),
            operation_generation: operation.generation,
            live: Arc::downgrade(&operation.shop_purchase_live),
            cancel: operation.cancel.clone(),
            observer: session.observer(),
            account_lease: context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease: role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            clock: ClockMutex::new(native),
            options,
            settings_lease,
        }));
        held.current()?;
        self.active(operation)?;
        Ok(held)
    }
}
