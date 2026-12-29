//! One original caretaker/Tower lease shared by free and explicitly paid steps.
use super::*;
use crate::{
    daily_complete::DailyStep, economic::tower::sweep::PendingTowerOwner, login::gateway::Role,
    tower::TowerOptions,
};
use std::sync::Mutex;
use uuid::Uuid;

enum Caretaker {
    Legacy {
        guard: Guard,
        step: Option<Arc<DailyStep>>,
    },
    LocalStandalone {
        guard: Guard,
        owner: crate::settings::recruit::LegacyCustody,
    },
    LocalDaily(Arc<DailyStep>),
}

impl Caretaker {
    fn step(&self) -> Option<&Arc<DailyStep>> {
        match self {
            Self::Legacy { step, .. } => step.as_ref(),
            Self::LocalStandalone { .. } => None,
            Self::LocalDaily(step) => Some(step),
        }
    }

    fn recheck(&self, identity: &str, role: &Role) -> Result<(), String> {
        match self {
            Self::LocalDaily(step) => step.tower_economic_current(identity, role),
            Self::LocalStandalone { guard, owner } => {
                owner.current()?;
                guard.check_economic(identity, EconomicTask::TowerFirstBuy)
            }
            Self::Legacy { guard, step } => {
                if let Some(step) = step {
                    step.read_current(step.nonce())?;
                }
                guard.check_economic(identity, EconomicTask::TowerFirstBuy)
            }
        }
    }
}

pub(super) struct TowerRunLease {
    origin: Arc<AdmissionOrigin>,
    economic: EconomicAdmission,
    revision: Option<String>,
    source: PathBuf,
    source_hash: String,
    identity: String,
    account: String,
    channel: String,
    role: Role,
    options: TowerOptions,
    caretaker: Caretaker,
    tower_lock: crate::legacy_tower::Guard,
    journal: Journal,
    owner: Option<PendingTowerOwner>,
    full_approval: bool,
}

impl TowerRunLease {
    fn recheck(&self) -> Result<(), String> {
        self.origin
            .recheck_settings(self.revision.as_deref(), Some(&self.source))?;
        let (source, source_hash) = self.economic.tower_free_source(self.revision.as_deref())?;
        self.caretaker.recheck(&self.identity, &self.role)?;
        let options = match self.caretaker.step() {
            Some(step) => crate::daily_four::tower_options(step.parameters()?)?,
            None => self.economic.tower_options(self.revision.as_deref())?,
        };
        if source != self.source.as_path()
            || source_hash != self.source_hash.as_str()
            || options.saved_values() != self.options.saved_values()
        {
            return Err("Original Tower options or source changed".into());
        }
        let checked = if self.owner.is_none() {
            self.tower_lock.check_admission(
                &self.account,
                &self.channel,
                self.role.rid,
                &self.role.server_id,
            )
        } else {
            self.tower_lock.recheck(
                &self.account,
                &self.channel,
                self.role.rid,
                &self.role.server_id,
            )
        };
        checked.map_err(|error| format!("{error}; retained_lock={:?}", error.lock()))?;
        self.journal
            .check_tower_owner(self.owner.as_ref())
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub(crate) struct TowerRunAdmission {
    lease: Arc<Mutex<TowerRunLease>>,
    journal: Journal,
    options: TowerOptions,
    identity: String,
    role: crate::login::gateway::Role,
    revision: Option<String>,
    source_hash: String,
    run: Uuid,
}

impl ExecutionAdmission {
    pub(crate) fn tower_options(&self) -> Result<TowerOptions, String> {
        self.recheck_settings()?;
        if let Some(value) = self.complete_four_parameters("tower")? {
            return crate::daily_four::tower_options(&value);
        }
        self.economic.tower_options(self.revision.as_deref())
    }

    pub(crate) fn tower_run(
        &self,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
    ) -> Result<TowerRunAdmission, String> {
        let options = self.tower_options()?;
        if !options.requires_native_queries() || options.saved_values()["dry_run"] != false {
            return Err("Read-only Tower options must not acquire a mutation lease".into());
        }
        let (source, source_hash) = self.economic.tower_free_source(self.revision.as_deref())?;
        let source = source.to_owned();
        let source_hash = source_hash.to_owned();
        if self.reward.legacy_source.as_deref() != Some(source.as_path()) {
            return Err("Tower source differs from its original admission".into());
        }
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let journal = Journal::for_role(
            &source.join("diamond_spending.sqlite3"),
            &identity,
            role.rid,
            &role.server_id,
        )
        .map_err(|error| error.to_string())?;
        let step = self.complete_four_step().cloned();
        let caretaker = match (self.origin.task_source, step) {
            (Some(crate::settings::TaskSource::Local), Some(step)) => {
                step.tower_economic_current(&identity, role)?;
                Caretaker::LocalDaily(step)
            }
            (Some(crate::settings::TaskSource::Local), None) => {
                let (guard, owner) =
                    Guard::acquire_economic_workspace(&source, &identity, EconomicTask::TowerFirstBuy)?;
                self.economic.check_local_workspace_owner(&owner)?;
                Caretaker::LocalStandalone { guard, owner }
            }
            (_, step) => Caretaker::Legacy {
                guard: Guard::acquire_economic(&source, &identity, EconomicTask::TowerFirstBuy)?,
                step,
            },
        };
        journal
            .check_tower_owner(None)
            .map_err(|error| error.to_string())?;
        let tower_lock = crate::legacy_tower::Guard::acquire(
            &source,
            account,
            channel,
            role.rid,
            &role.server_id,
        )
        .map_err(|error| format!("{error}; retained_lock={:?}", error.lock()))?;
        let run = Uuid::new_v4();
        let lease = TowerRunLease {
            origin: Arc::clone(&self.origin),
            economic: self.economic.clone(),
            revision: self.revision.clone(),
            source,
            source_hash: source_hash.clone(),
            identity: identity.clone(),
            account: account.into(),
            channel: channel.into(),
            role: role.clone(),
            options: options.clone(),
            caretaker,
            tower_lock,
            journal: journal.clone(),
            owner: None,
            full_approval: self.full_approval,
        };
        lease.recheck()?;
        Ok(TowerRunAdmission {
            lease: Arc::new(Mutex::new(lease)),
            journal,
            options,
            identity,
            role: role.clone(),
            revision: self.revision.clone(),
            source_hash,
            run,
        })
    }
}

impl TowerRunAdmission {
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.lease
            .lock()
            .map_err(|_| "Original Tower lease is unavailable".to_string())?
            .recheck()
    }

    pub(crate) fn claim(&self, owner: PendingTowerOwner) -> Result<(), crate::economic::Error> {
        let mut lease = self
            .lease
            .lock()
            .map_err(|_| crate::economic::Error::Changed)?;
        if lease.owner.is_some() {
            return Err(crate::economic::Error::Pending);
        }
        lease.journal.check_tower_owner(Some(&owner))?;
        lease.owner = Some(owner);
        Ok(())
    }

    pub(crate) fn release_step(
        &self,
        owner: &PendingTowerOwner,
    ) -> Result<(), crate::economic::Error> {
        let mut lease = self
            .lease
            .lock()
            .map_err(|_| crate::economic::Error::Changed)?;
        if lease.owner.as_ref() != Some(owner) {
            return Err(crate::economic::Error::Changed);
        }
        lease.journal.check_tower_release()?;
        lease.owner = None;
        Ok(())
    }

    pub(crate) fn funding(&self) -> Result<TowerFundingAdmission, String> {
        use sha2::{Digest, Sha256};
        self.recheck()?;
        let lease = self
            .lease
            .lock()
            .map_err(|_| "Original Tower lease is unavailable".to_string())?;
        if lease.owner.is_some() {
            return Err("A Tower step is still unresolved".into());
        }
        let (options, policy) = lease
            .economic
            .first_tower_buy(lease.revision.as_deref(), &lease.identity)?;
        if options.saved_values() != lease.options.saved_values() {
            return Err("Explicit paid options differ from the held Tower run".into());
        }
        let policy_hash = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&policy).map_err(|error| error.to_string())?)
        );
        let budget = crate::spending::Gate::new(
            &lease.source.join("diamond_spending.sqlite3"),
            &lease.account,
            &lease.channel,
            lease.role.rid,
            &lease.role.server_id,
            policy.clone(),
        )
        .map_err(|error| error.to_string())?
        .with_full_approval(lease.full_approval);
        Ok(TowerFundingAdmission {
            origin: Arc::clone(&lease.origin),
            economic: lease.economic.clone(),
            revision: lease.revision.clone(),
            source: lease.source.clone(),
            identity: lease.identity.clone(),
            role: lease.role.clone(),
            options,
            policy,
            policy_hash,
            run: self.clone(),
            journal: lease.journal.clone(),
            budget,
        })
    }

    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }
    pub(crate) fn options(&self) -> &TowerOptions {
        &self.options
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn role(&self) -> &crate::login::gateway::Role {
        &self.role
    }
    pub(crate) fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }
    pub(crate) fn source_hash(&self) -> &str {
        &self.source_hash
    }
    pub(crate) fn stamp(&self) -> Uuid {
        self.run
    }
}

impl TowerFundingAdmission {
    pub(crate) fn run(&self) -> &TowerRunAdmission {
        &self.run
    }
}
impl TowerRunAdmission {
    pub(crate) fn daily_step(&self) -> Option<Arc<DailyStep>> {
        self.lease.lock().ok()?.caretaker.step().cloned()
    }
}
