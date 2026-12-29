//! Child of the original login::service; only its real held Context can mint this owner.
use super::*;
use crate::{
    assets::SessionNonce,
    economic_callers::dispatch_plan::read_admission::{PreparedRead, ReadAdmission},
    login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{NativeTime, RunScope},
};
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub(crate) struct LiveSelection {
    owner: Arc<()>,
    generation: Weak<AtomicU64>,
    operation_generation: u64,
    context_generation: u64,
    operation_live: Weak<AtomicBool>,
    cancel: CancellationToken,
    account: String,
    channel: String,
    role: Role,
    nonce: SessionNonce,
    observer: crate::transport::Observer,
    account_lease: LeaseWitness,
    role_lease: LeaseWitness,
    account_guard: Option<crate::accounts::AccountGuard>,
}

pub(crate) struct HeldSelection {
    _account: crate::login::lease::dispatch_read_life::LeaseHold,
    _role: crate::login::lease::dispatch_read_life::LeaseHold,
    _generation: Arc<AtomicU64>,
    _operation: Arc<AtomicBool>,
}

impl LiveSelection {
    pub(crate) fn account_guard(&self) -> Option<&crate::accounts::AccountGuard> {
        self.account_guard.as_ref()
    }

    pub(crate) fn check_new_work(&self) -> Result<(), String> {
        self.recheck()?;
        check_account_source(self.account_guard.as_ref())
    }

    pub(crate) fn retain_owners(&self) -> Result<HeldSelection, String> {
        self.recheck()?;
        let held = HeldSelection {
            _account: self.account_lease.retain()?,
            _role: self.role_lease.retain()?,
            _generation: self
                .generation
                .upgrade()
                .ok_or("The original login service ended")?,
            _operation: self
                .operation_live
                .upgrade()
                .ok_or("The original operation ended")?,
        };
        self.recheck()?;
        Ok(held)
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        let generation = self
            .generation
            .upgrade()
            .ok_or("The login service was dropped")?;
        let active = self
            .operation_live
            .upgrade()
            .ok_or("The original operation ended")?;
        if generation.load(Ordering::SeqCst) != self.operation_generation
            || !active.load(Ordering::SeqCst)
            || self.cancel.is_cancelled()
            || !self.observer.is_connected()
        {
            return Err("The original login generation, operation or actor changed".into());
        }
        self.account_lease.recheck()?;
        self.role_lease.recheck()
    }

    pub(crate) fn check_selected(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        nonce: SessionNonce,
    ) -> Result<(), String> {
        self.recheck()?;
        if self.account != account
            || self.channel != channel
            || self.role.rid != role.rid
            || self.role.server_id != role.server_id
            || self.role.name != role.name
            || self.nonce != nonce
        {
            return Err("The dispatch read is not the originally selected role".into());
        }
        Ok(())
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && self.operation_generation == other.operation_generation
            && self.context_generation == other.context_generation
            && self.nonce == other.nonce
    }
}

impl LoginService {
    // Called while the original Context MutexGuard remains held by the task coordinator.
    pub(super) fn bind_dispatch_read_in_context(
        &self,
        context: &Context,
        operation: &Operation,
        prepared: &PreparedRead,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Result<ReadAdmission, String> {
        self.active(operation)?;
        prepared.recheck()?;
        let role = context
            .selected
            .as_ref()
            .ok_or("No original selected role")?;
        let session = context
            .session
            .as_ref()
            .ok_or("No original selected session")?;
        if !session.is_connected() {
            return Err("The original selected session is disconnected".into());
        }
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("No original held role lease")?;
        let live = LiveSelection {
            owner: Arc::new(()),
            generation: Arc::downgrade(&self.generation),
            operation_generation: operation.generation,
            context_generation: context.generation,
            operation_live: Arc::downgrade(&operation.dispatch_read_live),
            cancel: operation.cancel.clone(),
            account: context.account.to_string(),
            channel: context.channel.id().to_owned(),
            role: role.clone(),
            nonce: session.scope_nonce(),
            observer: session.observer(),
            account_lease: context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease: role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            account_guard: context.account_guard.clone(),
        };
        live.check_selected(
            prepared.account(),
            prepared.channel(),
            prepared.role(),
            session.scope_nonce(),
        )?;
        let admission = prepared.bind_selected(live, session, scope, clock)?;
        self.active(operation)?;
        Ok(admission)
    }
}

#[cfg(all(test, windows))]
pub(crate) mod fixture {
    use super::*;

    pub(crate) struct Authority {
        pub(crate) admission: ReadAdmission,
        pub(crate) generation: Arc<AtomicU64>,
        pub(crate) active: Arc<AtomicBool>,
        pub(crate) cancel: CancellationToken,
        pub(crate) account_lease: Option<super::super::super::lease::Lease>,
        pub(crate) role_lease: Option<super::super::super::lease::Lease>,
    }
    pub(crate) fn selected(
        root: &std::path::Path,
        prepared: &PreparedRead,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Authority {
        let channel = match prepared.channel() {
            "gjx" => crate::login::Channel::Gjx,
            "h365" => crate::login::Channel::H365,
            _ => panic!("Fixture channel is not supported"),
        };
        let account_lease =
            super::super::super::lease::Lease::account(root, prepared.account(), channel).unwrap();
        let role_lease = super::super::super::lease::Lease::role(
            root,
            prepared.role().rid,
            &prepared.role().server_id,
        )
        .unwrap();
        let generation = Arc::new(AtomicU64::new(7));
        let active = Arc::new(AtomicBool::new(true));
        let cancel = CancellationToken::new();
        let live = LiveSelection {
            owner: Arc::new(()),
            generation: Arc::downgrade(&generation),
            operation_generation: 7,
            context_generation: 3,
            operation_live: Arc::downgrade(&active),
            cancel: cancel.clone(),
            account: prepared.account().to_owned(),
            channel: prepared.channel().to_owned(),
            role: prepared.role().clone(),
            nonce: session.scope_nonce(),
            observer: session.observer(),
            account_lease: account_lease
                .dispatch_account_witness(prepared.account(), channel)
                .unwrap(),
            role_lease: role_lease
                .dispatch_role_witness(prepared.role().rid, &prepared.role().server_id)
                .unwrap(),
            account_guard: prepared.account_guard().cloned(),
        };
        let admission = prepared.bind_selected(live, session, scope, clock).unwrap();
        Authority {
            admission,
            generation,
            active,
            cancel,
            account_lease: Some(account_lease),
            role_lease: Some(role_lease),
        }
    }
}
