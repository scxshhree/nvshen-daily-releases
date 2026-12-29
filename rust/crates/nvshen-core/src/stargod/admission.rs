//! Opaque original Context/Operation account, role, file custody and each-open grant.
use super::{access::Grant, domain::Identity, Error, Result};
use crate::{
    accounts::{AccountGuard, SendPermit},
    assets::SessionNonce,
    login::{gateway::Role, lease::dispatch_read_life::LeaseWitness},
    settings::{account_source::Custody, stargod_paths::RuleSource},
    transport::{Observer, Packet},
};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, Weak,
};
use tokio_util::sync::CancellationToken;

pub(crate) struct Original {
    pub account: AccountGuard,
    pub account_source: Custody,
    pub rule_source: RuleSource,
    pub settings_source: Custody,
    pub account_name: String,
    pub channel: String,
    pub role: Role,
    pub nonce: SessionNonce,
    pub account_lease: LeaseWitness,
    pub role_lease: LeaseWitness,
    pub generation: Weak<AtomicU64>,
    pub operation_generation: u64,
    pub operation_live: Weak<AtomicBool>,
    pub observer: Observer,
    pub cancel: CancellationToken,
}
struct Held {
    original: Original,
    identity: Identity,
    grant: Grant,
    equipment_floor: AtomicU64,
    send: Mutex<Option<[u32; 3]>>,
}
#[derive(Clone)]
pub(crate) struct Admission(Arc<Held>);
impl Admission {
    pub(crate) fn capture(original: Original, grant: Grant) -> Result<Self> {
        let identity = Identity(original.role.rid, original.role.server_id.clone());
        let admission = Self(Arc::new(Held {
            original,
            identity,
            grant,
            equipment_floor: AtomicU64::new(0),
            send: Mutex::new(None),
        }));
        admission.current()?;
        Ok(admission)
    }
    pub(crate) fn identity(&self) -> &Identity {
        &self.0.identity
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.0.original.nonce
    }
    pub(crate) fn check_actor_role(
        &self,
        nonce: SessionNonce,
        rid: u32,
        server: &str,
        name: &str,
    ) -> Result<()> {
        self.current()?;
        let role = &self.0.original.role;
        if nonce != self.nonce() || role.rid != rid || role.server_id != server || role.name != name
        {
            return Err(Error::Custody);
        }
        Ok(())
    }
    pub(crate) fn current(&self) -> Result<()> {
        let o = &self.0.original;
        self.0.grant.current(&self.0.identity, o.nonce)?;
        if o.cancel.is_cancelled()
            || !o.observer.is_connected()
            || o.generation
                .upgrade()
                .is_none_or(|v| v.load(Ordering::SeqCst) != o.operation_generation)
            || o.operation_live
                .upgrade()
                .is_none_or(|v| !v.load(Ordering::SeqCst))
        {
            return Err(Error::Cancelled);
        }
        o.account
            .require_original(&o.account_name, &o.channel, &o.role)
            .map_err(|_| Error::Custody)?;
        o.account.recheck().map_err(|_| Error::Custody)?;
        o.settings_source.check_current().map_err(|_| Error::Custody)?;
        o.account_source
            .check_current()
            .map_err(|_| Error::Custody)?;
        o.rule_source.check_current().map_err(|_| Error::Custody)?;
        o.account_lease.recheck().map_err(|_| Error::Custody)?;
        o.role_lease.recheck().map_err(|_| Error::Custody)?;
        Ok(())
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn send_permit(&self) -> Result<SendPermit> {
        self.current()?;
        self.0
            .original
            .account
            .send_permit()
            .map_err(|_| Error::Custody)
    }
    pub(crate) fn expect_equipment(&self, sequence: u64) -> Result<()> {
        self.current()?;
        let old = self.0.equipment_floor.load(Ordering::SeqCst);
        if sequence == 0 || sequence <= old {
            return Err(Error::Custody);
        }
        self.0.equipment_floor.store(sequence, Ordering::SeqCst);
        Ok(())
    }
    pub(crate) fn check_equipment_window(
        &self,
        cache: &std::collections::VecDeque<Packet>,
        sequence: u64,
    ) -> Result<()> {
        self.current()?;
        let floor = self.0.equipment_floor.load(Ordering::SeqCst);
        if floor == 0
            || sequence < floor
            || cache
                .front()
                .is_some_and(|row| row.sequence > floor.saturating_add(1))
            || cache.iter().any(|row| {
                row.sequence > floor && matches!(row.command, 31604 | 31606 | 31607 | 10310)
            })
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
    pub(crate) fn arm(&self, operation: [u32; 3]) -> Result<()> {
        self.current()?;
        let mut send = self.0.send.lock().map_err(|_| Error::Custody)?;
        if send.is_some() {
            return Err(Error::Busy);
        }
        *send = Some(operation);
        Ok(())
    }
    pub(crate) fn check_operation(&self, body: &[u8]) -> Result<()> {
        self.current()?;
        let [pid, slot, fish] = self
            .0
            .send
            .lock()
            .map_err(|_| Error::Custody)?
            .ok_or(Error::Custody)?;
        let mut expected = pid.to_be_bytes().to_vec();
        expected.extend_from_slice(&(fish as u16).to_be_bytes());
        expected.push(slot as u8);
        if body != expected {
            return Err(Error::Custody);
        }
        Ok(())
    }
    pub(crate) fn disarm(&self) -> Result<()> {
        *self.0.send.lock().map_err(|_| Error::Custody)? = None;
        Ok(())
    }
}
