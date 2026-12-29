//! Child of the original login service; only its held Context binds a reader.
use super::*;
use crate::{
    accounts::AccountGuard,
    assets::SessionNonce,
    economic_callers::ExecutionAdmission,
    login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{
        stonedun_clock::{StonedunClockScope, StonedunResultGuard},
        Constraints, NativeClock, NativeClockUse, NativeTime, RunScope,
    },
    settings::stonedun::Admission as SavedAdmission,
    transport::{Cause, Packet},
};
use std::sync::{Arc, Mutex as ClockMutex, Weak};

#[cfg(all(test, windows))]
thread_local! {
    pub(crate) static CLOCK29_CURRENT_HOOK:
        std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    pub(crate) static CURRENT29_CHECKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(all(test, windows))]
fn clock29_current_boundary() {
    if let Some(hook) = CLOCK29_CURRENT_HOOK.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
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
}

/// Retains the original source/selection once. No wire or financial authority.
#[derive(Clone)]
pub(crate) struct ReadAdmission(Arc<Owner>);

impl ReadAdmission {
    pub(crate) fn same(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub(crate) fn nonce(&self) -> SessionNonce { self.0.nonce }
    pub(crate) fn cancellation(&self) -> &CancellationToken { &self.0.cancel }
    pub(crate) fn role(&self) -> &Role { self.0.saved.role() }
    pub(crate) fn options(&self) -> &crate::stonedun::StonedunOptions {
        self.0.saved.options()
    }
    pub(crate) fn matches_derived_options(&self, row: &Value) -> Result<bool, String> {
        self.0.saved.matches_derived(row)
    }
    pub(crate) fn day(&self) -> Result<i64, Cause> {
        self.0.clock.lock().map_err(|_| Cause::ScopeChanged).map(|clock| clock.day())
    }
    pub(crate) fn deadline(&self) -> Result<tokio::time::Instant, Cause> {
        self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?.deadline()
    }

    /// In-memory original lifecycle only. No file/source walk or replacement owner.
    pub(crate) fn check_live(&self) -> Result<(), String> {
        let generation = self.0.generation.upgrade().ok_or("Original login service ended")?;
        let active = self.0.operation_live.upgrade().ok_or("Original read operation ended")?;
        if generation.load(Ordering::SeqCst) != self.0.operation_generation
            || !active.load(Ordering::SeqCst)
            || self.0.cancel.is_cancelled()
            || !self.0.observer.is_connected()
        {
            return Err("Original stonedun login generation, operation or connection changed".into());
        }
        self.0.account_lease.recheck()?;
        self.0.role_lease.recheck()?;
        Ok(())
    }

    pub(crate) fn recheck(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        CURRENT29_CHECKS.with(|count| count.set(count.get() + 1));
        self.check_live()?;
        self.0.account.require_original(
            self.0.saved.account(), self.0.saved.channel(), self.role(),
        ).map_err(|error| error.to_string())?;
        self.0.execution.recheck_stonedun_admission(&self.0.saved, &self.0.account)?;
        self.check_live()
    }

    fn check_clock_custody(&self) -> Result<(), Cause> {
        self.check_live().map_err(|_| Cause::ScopeChanged)?;
        self.check_original_custody().map_err(|_| Cause::ScopeChanged)
    }

    pub(crate) fn check_session(&self, session: &Session) -> Result<(), String> {
        self.recheck()?;
        if !session.is_connected() || session.scope_nonce() != self.0.nonce {
            return Err("Stonedun read belongs to another original session".into());
        }
        Ok(())
    }

    pub(crate) fn clock_precheck(
        &self, codec: &crate::codec::Codec, nonce: SessionNonce, role: Option<&Packet>,
    ) -> Result<(), Cause> {
        self.check_clock_custody()?;
        self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?
            .clock_query_precheck(codec, nonce, role)?;
        #[cfg(all(test, windows))]
        clock29_current_boundary();
        self.recheck().map_err(|_| Cause::ScopeChanged)
    }

    pub(crate) fn check_actor(
        &self, codec: &crate::codec::Codec, nonce: SessionNonce, role: Option<&Packet>,
        native: Option<&NativeClock>, epoch: u64,
    ) -> Result<(StonedunResultGuard, NativeTime), Cause> {
        self.check_clock_custody()?;
        let observed = self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?
            .check_result_actor(codec, nonce, role, native, epoch)?;
        #[cfg(all(test, windows))]
        clock29_current_boundary();
        self.recheck().map_err(|_| Cause::ScopeChanged)?;
        Ok(observed)
    }

    pub(crate) fn evidence(&self) -> Value {
        serde_json::json!({
            "kind":"original-stonedun-read-selection",
            "role":{"rid":self.role().rid,"server":self.role().server_id,"name":self.role().name},
            "operationGeneration":self.0.operation_generation,
            "contextGeneration":self.0.context_generation,
            "savedOptions":self.options().saved_values(),
            "grantsNativeAction":false,"grantsFinanceAdmission":false
        })
    }
}

impl LoginService {
    // The caller must keep this SAME Context MutexGuard through the queued read.
    pub(super) async fn bind_stonedun_read_in_context(
        &self, context: &Context, operation: &Operation,
        execution: &ExecutionAdmission,
    ) -> Result<ReadAdmission, String> {
        self.active(operation)?;
        let role = context.selected.as_ref().ok_or("Original stonedun role is missing")?;
        let session = context.session.as_ref().ok_or("Original stonedun session is missing")?;
        let account = context.account_guard.as_ref()
            .ok_or("Original saved account selection is required for stonedun reads")?;
        account.require_original(&context.account, context.channel.id(), role)
            .map_err(|error| error.to_string())?;
        account.recheck().map_err(|error| error.to_string())?;
        let saved = execution.stonedun_admission(
            account, &context.account, context.channel.id(), role,
        )?;
        // File and account validation can consume the reusable clock sample.
        let clock = session.observe_clock_for(
            &operation.cancel, NativeClockUse::JournalMutationPreparation,
        ).await.map_err(|error| error.to_string())?;
        self.active(operation)?;
        let now = clock.server_time_for(session, NativeClockUse::MutationPreparation)
            .map_err(|error| error.to_string())?;
        if let Some(step) = execution.complete_four_step() {
            step.check_native_time(now)?;
        }
        let scope = RunScope::from_native(session, role, now, &clock)?;
        let constraints = Constraints::role_day();
        let native = if execution.complete_four_step().is_some_and(|step| step.is_manual())
            && saved.options().wait_seconds() == 60 {
            StonedunClockScope::capture_manual_daily(&scope, &clock, session, role, &constraints)
        } else {
            StonedunClockScope::capture(&scope, &clock, session, role, &constraints, saved.options().wait_seconds())
        }.map_err(|error| error.to_string())?;
        let role_lease = context.role_lease.as_ref().ok_or("Original stonedun role lease is missing")?;
        let admission = ReadAdmission(Arc::new(Owner {
            execution:execution.clone(), saved, account:account.clone(),
            nonce:session.scope_nonce(), generation:Arc::downgrade(&self.generation),
            operation_generation:operation.generation, context_generation:context.generation,
            operation_live:Arc::downgrade(&operation.stonedun_read_live),
            cancel:operation.cancel.clone(), observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(
                &context.account, context.channel,
            )?,
            role_lease:role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            clock:ClockMutex::new(native),
        }));
        admission.check_session(session)?;
        self.active(operation)?;
        Ok(admission)
    }
}

#[path = "stonedun_action_admission.rs"]
mod action;

#[cfg(all(test, windows))]
pub(crate) mod fixture {
    use super::*;
    use crate::login::{lease::Lease, Channel};
    use std::path::Path;

    pub(crate) struct Authority {
        pub(crate) admission: ReadAdmission,
        pub(crate) generation: Arc<AtomicU64>,
        pub(crate) active: Arc<AtomicBool>,
        pub(crate) cancel: CancellationToken,
        pub(crate) _account: Lease,
        pub(crate) _role: Lease,
    }

    pub(crate) struct SelectedContext<'a> {
        pub(crate) session: &'a Session,
        pub(crate) scope: &'a RunScope,
        pub(crate) clock: &'a NativeTime,
        pub(crate) constraints: &'a Constraints,
    }

    pub(crate) fn selected(
        root: &Path, execution: ExecutionAdmission, account: AccountGuard,
        account_name: &str, role: &Role, context: SelectedContext<'_>,
    ) -> Authority {
        let SelectedContext { session, scope, clock, constraints } = context;
        let account_lease = Lease::account(root, account_name, Channel::Gjx).unwrap();
        let role_lease = Lease::role(root, role.rid, &role.server_id).unwrap();
        let generation = Arc::new(AtomicU64::new(7));
        let active = Arc::new(AtomicBool::new(true));
        let cancel = CancellationToken::new();
        let saved = execution.stonedun_admission(
            &account, account_name, "gjx", role,
        ).unwrap();
        let native = StonedunClockScope::capture(
            scope, clock, session, role, constraints, saved.options().wait_seconds(),
        ).unwrap();
        let admission = ReadAdmission(Arc::new(Owner {
            execution, saved, account, nonce:session.scope_nonce(),
            generation:Arc::downgrade(&generation), operation_generation:7, context_generation:3,
            operation_live:Arc::downgrade(&active), cancel:cancel.clone(),
            observer:session.observer(),
            account_lease:account_lease.dispatch_account_witness(account_name, Channel::Gjx).unwrap(),
            role_lease:role_lease.dispatch_role_witness(role.rid, &role.server_id).unwrap(),
            clock:ClockMutex::new(native),
        }));
        admission.check_session(session).unwrap();
        Authority { admission, generation, active, cancel, _account:account_lease, _role:role_lease }
    }
}
impl ReadAdmission{pub(crate) fn complete_daily_step(&self)->Option<&Arc<crate::daily_complete::DailyStep>>{self.0.execution.complete_four_step()}}
