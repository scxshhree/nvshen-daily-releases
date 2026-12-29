//! Opaque original saved account/source/operation; no DTO can construct a sender.
use super::*;
use crate::{
    accounts::{AccountGuard, SendPermit},
    assets::SessionNonce,
    login::{gateway::Role, lease::dispatch_read_life::LeaseWitness},
    settings::account_source::Custody,
    transport::Observer,
};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, Weak,
};
use tokio_util::sync::CancellationToken;
pub(crate) struct Original {
    pub account: AccountGuard,
    pub account_source: Custody,
    pub settings: crate::settings::formation::Original,
    pub name: String,
    pub channel: String,
    pub role: Role,
    pub nonce: SessionNonce,
    pub account_lease: LeaseWitness,
    pub role_lease: LeaseWitness,
    pub generation: Weak<AtomicU64>,
    pub operation: u64,
    pub live: Weak<AtomicBool>,
    pub observer: Observer,
    pub cancel: CancellationToken,
}
struct Write {
    command: u16,
    body: Vec<u8>,
    pending: Arc<Mutex<super::receipts::Pending>>,
}
struct Held {
    original: Original,
    write: Mutex<Option<Write>>,
}
#[derive(Clone)]
pub(crate) struct Admission(Arc<Held>);
impl Admission {
    pub(crate) fn capture(original: Original) -> Result<Self> {
        let value = Self(Arc::new(Held {
            original,
            write: Mutex::new(None),
        }));
        value.current()?;
        Ok(value)
    }
    pub(crate) fn current(&self) -> Result<()> {
        let o = &self.0.original;
        if o.cancel.is_cancelled()
            || !o.observer.is_connected()
            || o.generation
                .upgrade()
                .is_none_or(|v| v.load(Ordering::SeqCst) != o.operation)
            || o.live.upgrade().is_none_or(|v| !v.load(Ordering::SeqCst))
        {
            return Err("布阵原连接或操作已结束".into());
        }
        o.account
            .require_original(&o.name, &o.channel, &o.role)
            .map_err(|e| e.to_string())?;
        o.account.recheck().map_err(|e| e.to_string())?;
        o.account_source.check_current()?;
        o.settings.current()?;
        o.account_lease.recheck()?;
        o.role_lease.recheck()?;
        crate::login::legacy_process::ensure_absent()?;
        Ok(())
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.0.original.nonce
    }
    pub(crate) fn role(&self) -> &Role {
        &self.0.original.role
    }
    pub(crate) fn account(&self) -> &str {
        &self.0.original.name
    }
    pub(crate) fn channel(&self) -> &str {
        &self.0.original.channel
    }
    pub(crate) fn journal(&self) -> &std::path::Path {
        self.0.original.settings.journal()
    }
    pub(crate) fn evidence(&self) -> Value {
        self.0.original.settings.evidence()
    }
    pub(crate) fn arm(
        &self,
        codec: &crate::codec::Codec,
        target: &State,
        pending: Arc<Mutex<super::receipts::Pending>>,
    ) -> Result<()> {
        self.current()?;
        let command = target.mode.command()?;
        let body = codec.encode(command, &target.body()?).map_err(|_| bad())?;
        let mut held = self.0.write.lock().map_err(|_| bad())?;
        if held.is_some() {
            return Err(bad());
        }
        pending.lock().map_err(|_| bad())?.current()?;
        *held = Some(Write {
            command,
            body,
            pending,
        });
        Ok(())
    }
    pub(crate) fn check_request(&self, command: u16, body: &[u8]) -> Result<()> {
        self.current()?;
        let held = self.0.write.lock().map_err(|_| bad())?;
        let write = held.as_ref().ok_or_else(bad)?;
        if write.command != command || write.body != body {
            return Err(bad());
        }
        write.pending.lock().map_err(|_| bad())?.current()?;
        Ok(())
    }
    pub(crate) fn send_permit(&self) -> Result<SendPermit> {
        self.current()?;
        let held = self.0.write.lock().map_err(|_| bad())?;
        held.as_ref()
            .ok_or_else(bad)?
            .pending
            .lock()
            .map_err(|_| bad())?
            .current()?;
        self.0
            .original
            .account
            .send_permit()
            .map_err(|e| e.to_string())
    }
}
