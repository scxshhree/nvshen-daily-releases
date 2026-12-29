//! 多玩法合集 / 假面舞會 / 萬靈圖譜-only original Context/Operation/role/source native admission.
use super::*;
use crate::{
    accounts::{AccountGuard, SendPermit},
    assets::SessionNonce,
    codec::Codec,
    economic_callers::ExecutionAdmission,
    login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{
        crossladder_clock::CrossladderClock, Constraints, NativeClock, NativeTime, RunScope,
    },
    settings::{account_source::Custody, additional_play::Original},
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
                "[duel-admission-first-refusal] point={} rid={} error={error:?}",
                $point, $rid
            );
        }
        result
    }};
}
struct Held {
    reward: Option<Arc<crate::receipts::helper_boundary::FreeFence>>,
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
    clock: ClockMutex<CrossladderClock>,
    options: crate::additional_play::Options,
    settings_lease: Option<crate::settings::additional_play::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct AdditionalPlayAdmission(Arc<Held>);
impl AdditionalPlayAdmission {
    pub(crate) fn policy(&self) -> Result<crate::spending::Policy, String> {
        self.current()?;
        self.0.execution.guildboss_policy(&self.identity()?)
    }
    pub(crate) fn full_approval(&self) -> bool { self.0.execution.full_approval() }
    pub(crate) fn reward_current(&self) -> Result<(), String> {
        self.current()
    }
    pub(crate) fn prepare_journal(
        &self,
        economic: &crate::settings::recruit::DeferredJournalCustody,
    ) -> Result<(), String> {
        self.current()?;
        self.0
            .reward
            .as_ref()
            .ok_or("Original additional_play mutation reward fence missing")?
            .prepare_guildsecret_economic(economic)
    }
    pub(crate) fn reward_lease(
        &self,
        economic: &crate::settings::recruit::DeferredJournalCustody,
    ) -> Result<crate::receipts::helper_boundary::FreeLease, String> {
        self.current()?;
        self.0
            .reward
            .as_ref()
            .ok_or("Original additional_play mutation reward fence missing")?
            .lease_with_guildsecret_pair(economic)
    }
    pub(crate) fn options(&self) -> &crate::additional_play::Options {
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
            return Err("Original additional_play operation ended".into());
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
        Ok(self
            .0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .deadline())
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
        self.0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .check(codec, nonce, role, clock, epoch, refresh, control)?;
        Ok(())
    }
    pub(crate) fn bind_season(&self, end: u32) -> Result<(), Cause> {
        self.0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .bind_season(end)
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
    pub(super) fn bind_additional_play(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        scope: &RunScope,
        clock: &NativeTime,
        constraints: &Constraints,
        task: &str,
    ) -> Result<AdditionalPlayAdmission, String> {
        self.active(operation)?;
        let role = context
            .selected
            .as_ref()
            .ok_or("多玩法合集 / 假面舞會 / 萬靈圖譜 original role missing")?;
        let session = context
            .session
            .as_ref()
            .ok_or("多玩法合集 / 假面舞會 / 萬靈圖譜 original Session missing")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("多玩法合集 / 假面舞會 / 萬靈圖譜 requires saved account selection")?;
        let original = execution.additional_play_original()?;
        original.current()?;
        account
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let custody = account
            .recruit_source_custody(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let native =
            CrossladderClock::capture(scope, clock, session, role).map_err(|e| e.to_string())?;
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("多玩法合集 / 假面舞會 / 萬靈圖譜 original role lease missing")?;
        let options = crate::additional_play::Options::parse(
            crate::additional_play::Task::parse(task)?,
            Some(&original.options()[task]),
        )?;
        if options.writes() && original.source().is_none() {
            return Err("多玩法合集 / 假面舞會 / 萬靈圖譜原始配置来源缺失".into());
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
            Some(crate::receipts::helper_boundary::FreeFence::capture(
                &execution.reward_admission().journal_path,
                account
                    .reward_role_aliases(&context.account, context.channel.id(), role)
                    .map_err(|e| e.to_string())?,
            )?)
        } else {
            None
        };
        let held = AdditionalPlayAdmission(Arc::new(Held {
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
            live: Arc::downgrade(&operation.crossarena_live),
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
