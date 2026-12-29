//! A live original reservation is distinct from its historical receipt evidence.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Evidence {
    schema: u8,
    batch: String,
    pending: Value,
    pending_digest: String,
    settings_revision: String,
    reservation_revision: String,
}
impl Evidence {
    fn pending(&self) -> Result<Pending> {
        let pending: Pending = serde_json::from_value(self.pending.clone()).map_err(|_| error())?;
        if self.schema != 1
            || self.batch != pending.id
            || uuid::Uuid::parse_str(&self.batch).is_err()
            || self.settings_revision.len() != 64
            || !self
                .settings_revision
                .bytes()
                .all(|v| v.is_ascii_hexdigit())
            || !self.reservation_revision.starts_with("journal-v1:")
            || self.reservation_revision.len() > 200
            || pending.digest()? != self.pending_digest
        {
            return Err(error());
        }
        Ok(pending)
    }
    pub(crate) fn budget(
        &self,
        identity: &str,
        settings_revision: &str,
        profile: &Value,
    ) -> Result<Option<u64>> {
        if self.settings_revision != settings_revision {
            return Err(error());
        }
        let pending = self.pending()?;
        let (before, plan) = pending.plan()?;
        before.reserve(&plan)?;
        plan.maintenance_budget(identity, profile)
    }
    fn role(&self, identity: &str) -> Result<crate::accounts::Summary> {
        self.pending()?
            .witness
            .accounts
            .into_iter()
            .find(|account| {
                account.enabled
                    && account.primary_role.as_ref().is_some_and(|role| {
                        crate::spending::identity(
                            &account.account,
                            account.channel.id(),
                            role.rid,
                            &role.server_id,
                        )
                        .ok()
                        .as_deref()
                            == Some(identity)
                    })
            })
            .ok_or_else(error)
    }
}

struct Inner {
    store: Store,
    evidence: Evidence,
    selected: Mutex<BTreeSet<String>>,
    results: Mutex<std::collections::BTreeMap<String, results::RoleResult>>,
    result_owner: Arc<()>,
}
pub(crate) struct Execution {
    inner: Arc<Inner>,
}
pub(crate) struct RoleExecution {
    inner: Arc<Inner>,
    identity: String,
    state: Mutex<RoleState>,
}
enum RoleState {
    Selected,
    Started,
    Reported,
}
#[path = "runtime_results.rs"]
pub(crate) mod results;
impl Store {
    pub(crate) fn bind_maintenance(
        &self,
        reservation: &Reservation,
        plan: &Plan,
        settings_revision: &str,
    ) -> Result<Execution> {
        if !Arc::ptr_eq(&self.owner, &reservation.owner) {
            return Err(error());
        }
        let mut bound = reservation.execution_bound.lock().map_err(|_| error())?;
        if *bound {
            return Err("托管预约已经绑定执行，未重复下发".into());
        }
        let loaded = journal::load(self)?;
        if loaded.revision.as_deref() != Some(reservation.revision())
            || loaded.document.state["enabled"] != true
        {
            return Err(error());
        }
        let pending = loaded.document.pending.as_ref().ok_or_else(error)?;
        if pending.id != reservation.id
            || pending.digest()? != reservation.pending_digest
            || serde_json::to_value(&pending.witness).map_err(|_| error())?
                != serde_json::to_value(plan.witness()?).map_err(|_| error())?
        {
            return Err(error());
        }
        let (_, recomputed) = pending.plan()?;
        if recomputed.evidence() != plan.evidence() {
            return Err(error());
        }
        let evidence = Evidence {
            schema: 1,
            batch: pending.id.clone(),
            pending: serde_json::to_value(pending).map_err(|_| error())?,
            pending_digest: pending.digest()?,
            settings_revision: settings_revision.into(),
            reservation_revision: reservation.revision.clone(),
        };
        // Validate kind, complete witness and budget before consuming the single binding.
        evidence.budget(
            plan.maintenance_first()?,
            settings_revision,
            &plan.evidence()["settings"],
        )?;
        let execution = Execution {
            inner: Arc::new(Inner {
                store: self.clone(),
                evidence,
                selected: Mutex::new(BTreeSet::new()),
                results: Mutex::new(std::collections::BTreeMap::new()),
                result_owner: Arc::new(()),
            }),
        };
        *bound = true;
        Ok(execution)
    }
}
impl Inner {
    fn recheck(&self) -> Result<()> {
        let loaded = journal::load(&self.store)?;
        let pending = loaded.document.pending.as_ref().ok_or_else(error)?;
        if loaded.revision.as_deref() != Some(&self.evidence.reservation_revision)
            || loaded.document.state["enabled"] != true
            || pending.id != self.evidence.batch
            || pending.digest()? != self.evidence.pending_digest
        {
            return Err("托管原预约已停止或变化，未发送新请求".into());
        }
        Ok(())
    }
}
impl Execution {
    pub(crate) fn select(
        &self,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
    ) -> Result<RoleExecution> {
        self.inner.recheck()?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|_| error())?;
        let original = self.inner.evidence.role(&identity)?;
        if original.account != account
            || original.channel.id() != channel
            || original.primary_role.as_ref().is_none_or(|binding| {
                binding.rid != role.rid
                    || binding.server_id != role.server_id
                    || binding.name != role.name
            })
        {
            return Err(error());
        }
        if !self
            .inner
            .selected
            .lock()
            .map_err(|_| error())?
            .insert(identity.clone())
        {
            return Err("托管角色已经下发，未重复执行".into());
        }
        Ok(RoleExecution {
            inner: self.inner.clone(),
            identity,
            state: Mutex::new(RoleState::Selected),
        })
    }
}
impl RoleExecution {
    pub(crate) fn check_server_time(&self, server_now: i64) -> Result<()> {
        self.inner.recheck()?;
        self.inner
            .evidence
            .pending()?
            .plan()?
            .1
            .maintenance_time(server_now)
    }
    pub(crate) fn evidence(&self) -> &Evidence {
        &self.inner.evidence
    }
    pub(crate) fn recheck(&self, identity: &str, revision: &str, profile: &Value) -> Result<()> {
        if identity != self.identity
            || matches!(
                *self.state.lock().map_err(|_| error())?,
                RoleState::Reported
            )
        {
            return Err(error());
        }
        self.inner.recheck()?;
        self.inner.evidence.budget(identity, revision, profile)?;
        Ok(())
    }
    pub(crate) fn start(&self) -> Result<()> {
        self.inner.recheck()?;
        let mut state = self.state.lock().map_err(|_| error())?;
        if !matches!(*state, RoleState::Selected) {
            return Err("托管角色执行已开始，未重复启动".into());
        }
        *state = RoleState::Started;
        Ok(())
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
    pub(crate) fn require_started(&self) -> Result<()> {
        if !matches!(*self.state.lock().map_err(|_| error())?, RoleState::Started) {
            return Err("托管角色尚未启动或已经返回结果".into());
        }
        Ok(())
    }
}
