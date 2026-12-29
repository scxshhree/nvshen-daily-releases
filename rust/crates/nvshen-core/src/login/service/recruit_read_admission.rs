//! Original login Context custody for acquisition only; never a draw/delete permit.
use super::*;
use crate::{
    accounts::AccountGuard,
    assets::SessionNonce,
    economic_callers::ExecutionAdmission,
    login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{
        stonedun_clock::{StonedunClockScope, StonedunResultGuard},
        Constraints, NativeClock, NativeTime, RunScope,
    },
    settings::recruit::Admission as SavedAdmission,
    transport::{Cause, Packet},
};
use std::sync::{Arc, Mutex as ClockMutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Manual,
    Daily,
    Caretaker,
}

struct Owner {
    execution: ExecutionAdmission,
    saved: SavedAdmission,
    account: AccountGuard,
    nonce: SessionNonce,
    generation: Weak<AtomicU64>,
    operation_generation: u64,
    context_generation: u64,
    operation_live: Weak<AtomicBool>,
    cancel: CancellationToken,
    observer: crate::transport::Observer,
    account_lease: LeaseWitness,
    role_lease: LeaseWitness,
    clock: ClockMutex<StonedunClockScope>,
    purpose: Purpose,
    daily190:Option<Arc<crate::care::runtime_store::daily190::DailyRole190>>,
    manual_daily_options: Option<crate::recruit_domain::RecruitOptions>,
}

#[derive(Clone)]
pub(crate) struct ReadAdmission(Arc<Owner>);

impl ReadAdmission {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.0.nonce
    }
    pub(crate) fn role(&self) -> &Role {
        self.0.saved.role()
    }
    pub(crate) fn cancellation(&self) -> &CancellationToken {
        &self.0.cancel
    }
    pub(crate) fn daily(&self) -> bool {
        self.0.purpose == Purpose::Daily
    }
    pub(crate) fn revision(&self) -> Result<&str, Cause> {
        self.0
            .saved
            .original()
            .revision()
            .ok_or(Cause::ScopeChanged)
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
    // Only for synchronous buffered checks bracketed by the full current check.
    pub(crate) fn check_buffered_live(&self) -> Result<(), String> {
        if let Some(owner)=&self.0.daily190 {owner.check_recruit_life(self.0.nonce)?;}
        self.check_operation_live()
    }
    fn check_operation_live(&self) -> Result<(), String> {
        let generation = self
            .0
            .generation
            .upgrade()
            .ok_or("Original login service ended")?;
        let live = self
            .0
            .operation_live
            .upgrade()
            .ok_or("Original recruit operation ended")?;
        if generation.load(Ordering::SeqCst) != self.0.operation_generation
            || !live.load(Ordering::SeqCst)
            || self.0.cancel.is_cancelled()
            || !self.0.observer.is_connected()
        {
            return Err("Original recruit operation, generation or connection changed".into());
        }
        self.0.account_lease.recheck()?;
        self.0.role_lease.recheck()
    }
    pub(crate) fn check_live(&self) -> Result<(), String> {
        if let Some(owner)=&self.0.daily190 {owner.read_current(self.0.nonce)?;}
        self.check_operation_live()
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.check_buffered_live()?;
        self.0
            .account
            .require_original(self.0.saved.account(), self.0.saved.channel(), self.role())
            .map_err(|error| error.to_string())?;
        self.0
            .execution
            .recheck_recruit_admission(&self.0.saved, &self.0.account)?;
        self.check_live()
    }
    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        if let Some(owner)=&self.0.daily190 {owner.read_original(self.0.nonce)?;}
        self.0
            .execution
            .check_recruit_result_owner(&self.0.saved, &self.0.account)
    }
    pub(crate) fn check_session(&self, session: &Session) -> Result<(), String> {
        self.recheck()?;
        if session.scope_nonce() != self.0.nonce || !session.is_connected() {
            return Err("Recruit read belongs to another original Session".into());
        }
        Ok(())
    }
    pub(crate) fn clock_precheck(
        &self,
        codec: &crate::codec::Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
    ) -> Result<(), Cause> {
        self.recheck().map_err(|_| Cause::ScopeChanged)?;
        self.clock_precheck_buffered(codec, nonce, role)?;
        self.recheck().map_err(|_| Cause::ScopeChanged)
    }
    // Only for synchronous buffered frames bracketed by full current-source checks.
    pub(crate) fn clock_precheck_buffered(
        &self,
        codec: &crate::codec::Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
    ) -> Result<(), Cause> {
        self.check_buffered_live().map_err(|_| Cause::ScopeChanged)?;
        self.0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .clock_query_precheck(codec, nonce, role)?;
        self.check_buffered_live().map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn check_actor(
        &self,
        codec: &crate::codec::Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<(StonedunResultGuard, NativeTime), Cause> {
        self.recheck().map_err(|_| Cause::ScopeChanged)?;
        let observed = self.check_buffered_actor(codec, nonce, role, native, epoch)?;
        self.recheck().map_err(|_| Cause::ScopeChanged)?;
        Ok(observed)
    }
    // This does not validate current files and must never guard an await or send.
    pub(crate) fn check_buffered_actor(
        &self,
        codec: &crate::codec::Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<(StonedunResultGuard, NativeTime), Cause> {
        self.check_buffered_live().map_err(|_| Cause::ScopeChanged)?;
        let observed = self
            .0
            .clock
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .check_result_actor(codec, nonce, role, native, epoch)?;
        self.check_daily_clock190(observed.0.server_time()?)?;
        self.check_buffered_live().map_err(|_| Cause::ScopeChanged)?;
        Ok(observed)
    }
    pub(crate) fn evidence(&self) -> Value {
        serde_json::json!({"kind":"original-recruit-read-selection",
            "purpose":format!("{:?}",self.0.purpose),
            "role":{"rid":self.role().rid,"server":self.role().server_id,"name":self.role().name},
            "operationGeneration":self.0.operation_generation,
            "contextGeneration":self.0.context_generation,
            "savedOptions":self.0.saved.options().normalized_values(),
            "grantsDraw":false,"grantsDelete":false,"grantsSpending":false})
    }
}

impl LoginService {
    // The caller retains this exact Context MutexGuard until the queued read returns.
    pub(super) fn bind_recruit_read_in_context(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        scope: &RunScope,
        clock: &NativeTime,
        constraints: &Constraints,
        purpose: Purpose,
    ) -> Result<ReadAdmission, String> {
        self.bind_recruit_read_with_budget(context,operation,execution,scope,clock,constraints,purpose,60)
    }

    pub(super) fn bind_recruit_read_with_budget(
        &self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,purpose:Purpose,seconds:u16,
    )->Result<ReadAdmission,String>{
        self.active(operation)?;
        let role = context
            .selected
            .as_ref()
            .ok_or("Original recruit role missing")?;
        let session = context
            .session
            .as_ref()
            .ok_or("Original recruit session missing")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("Original saved account required")?;
        account
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|error| error.to_string())?;
        let saved =
            execution.recruit_admission(account, &context.account, context.channel.id(), role)?;
        // The existing call deadline always wins. This bounded read does not renew it.
        let native = StonedunClockScope::capture(scope, clock, session, role, constraints, seconds)
            .map_err(|error| error.to_string())?;
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("Original recruit role lease missing")?;
        let admission = ReadAdmission(Arc::new(Owner {
            execution: execution.clone(),
            saved,
            account: account.clone(),
            nonce: session.scope_nonce(),
            generation: Arc::downgrade(&self.generation),
            operation_generation: operation.generation,
            context_generation: context.generation,
            operation_live: Arc::downgrade(&operation.recruit_read_live),
            cancel: operation.cancel.clone(),
            observer: session.observer(),
            account_lease: context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease: role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            clock: ClockMutex::new(native),
            purpose,
            daily190:None,
            manual_daily_options:None,
        }));
        admission.check_session(session)?;
        self.active(operation)?;
        Ok(admission)
    }
}

#[path = "recruit_action_admission.rs"]
mod action;
#[path="recruit_daily190_admission.rs"]
mod daily190;

#[cfg(all(test, windows))]
#[path = "recruit_read_fixture.rs"]
pub(crate) mod fixture;
