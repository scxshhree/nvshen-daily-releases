//! Child of the original login::lease. A witness does not own or prolong the OS lock.
use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Weak,
};

pub(super) struct ReadLife {
    key: String,
    active: AtomicBool,
}

impl ReadLife {
    pub(super) fn acquired(key: &str) -> Arc<Self> {
        Arc::new(Self {
            key: key.to_owned(),
            active: AtomicBool::new(true),
        })
    }
}

#[derive(Clone)]
pub(crate) struct LeaseWitness {
    life: Weak<ReadLife>,
    file: Weak<File>,
    key: String,
}

pub(crate) struct LeaseHold {
    _file: Arc<File>,
    _life: Arc<ReadLife>,
}

impl LeaseWitness {
    pub(crate) fn retain(&self) -> Result<LeaseHold,String> {
        self.recheck()?;
        let hold = LeaseHold {
            _file:self.file.upgrade().ok_or("The original OS lock handle was released")?,
            _life:self.life.upgrade().ok_or("The original lease owner was released")?,
        };
        self.recheck()?;
        Ok(hold)
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        let life = self.life.upgrade().ok_or("The original session lease was released")?;
        if !life.active.load(Ordering::SeqCst) || life.key != self.key {
            return Err("The original session lease is no longer current".into());
        }
        Ok(())
    }
}

impl Lease {
    fn witness(&self, key: String) -> Result<LeaseWitness, String> {
        if self.read_life.key != key || !self.read_life.active.load(Ordering::SeqCst) {
            return Err("The held OS lease belongs to another account or role".into());
        }
        let witness = LeaseWitness {
            life: Arc::downgrade(&self.read_life),
            file: Arc::downgrade(&self._file),
            key,
        };
        witness.recheck()?;
        Ok(witness)
    }

    pub(in crate::login) fn dispatch_account_witness(
        &self,
        account: &str,
        channel: super::super::Channel,
    ) -> Result<LeaseWitness, String> {
        self.witness(serde_json::json!(["account", channel.id(), account]).to_string())
    }

    pub(in crate::login) fn dispatch_role_witness(
        &self,
        rid: u32,
        server: &str,
    ) -> Result<LeaseWitness, String> {
        self.witness(serde_json::json!(["role", rid, server]).to_string())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.read_life.active.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
#[path = "dispatch_read_lease_tests.rs"]
mod tests;
