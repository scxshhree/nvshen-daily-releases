use super::*;
use serde_json::Value;
use crate::{
    accounts::{AccountGuard, SendPermit},
    assets::SessionNonce,
    codec::Codec,
    economic_resources::complete_native_packet,
    legacy_admission::quickbattle::QuickGuard,
    login::gateway::Role,
    quickbattle::Options,
    run_scope::{Constraints, NativeClock, NativeTime, RunScope, SendGuard},
    settings::quickbattle::Original,
    transport::{Packet, Session},
};

#[derive(Clone)]
pub(crate) struct QuickAdmission {
    owner: Arc<()>,
    daily_options:Option<Options>,daily_step:Option<Arc<crate::daily_complete::DailyStep>>,
    run_id: String,
    original: ExecutionAdmission,
    row: Original,
    legacy: Option<Arc<QuickGuard>>,
    identity: String,
    role: Role,
    account: Option<AccountGuard>,
    scope: RunScope,
    clock: NativeTime,
    nonce: SessionNonce,
    journal: Option<Journal>,
    budget: Option<crate::spending::Gate>,
}

impl ExecutionAdmission {
    fn quickbattle_original(&self) -> Result<&Original, String> {
        self.recheck_settings()?;
        let row = self.origin.quickbattle.as_ref().map_err(Clone::clone)?;
        row.recheck()?;
        Ok(row)
    }

    pub(crate) fn quickbattle_options(&self) -> Result<Options, String> {
        let row = self.quickbattle_original()?;
        if row.options().writes() && row.source().is_none() {
            return Err("Import original settings before using quick-battle resources".into());
        }
        if let Some(value)=self.complete_four_parameters("fastcombat")?{return Options::parse(Some(&value));}
        Ok(row.options().clone())
    }

    pub(crate) fn quickbattle_public_preflight(
        &self,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), String> {
        let options = self.quickbattle_options()?;
        if !options.writes() {
            return Ok(());
        }
        let identity = crate::spending::identity(account, channel, rid, server)
            .map_err(|error| error.to_string())?;
        let row = self.quickbattle_original()?;
        let folder = row
            .source()
            .ok_or("Original quick-battle source is unavailable")?;
        let guard = crate::legacy_admission::quickbattle::QuickPreflight::capture(folder, &identity, rid, server)?;
        if options.buy_50{row.policy(&identity)?;}
        Journal::for_role(&folder.join("diamond_spending.sqlite3"), &identity, rid, server)
            .map_err(|error| error.to_string())?
            .quickbattle_preflight()
            .map_err(|error| error.to_string())?;
        guard.check()?;
        self.quickbattle_original().map(|_| ())
    }

    pub(crate) fn quickbattle_origin(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
        account_guard: Option<&AccountGuard>,
    ) -> Result<QuickAdmission, String> {
        let row = self.quickbattle_original()?.clone();
        let daily_options=self.complete_four_parameters("fastcombat")?.map(|value|Options::parse(Some(&value))).transpose()?;
        let options=daily_options.as_ref().unwrap_or_else(||row.options());
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        if let Some(guard) = account_guard {
            guard.require_original(account, channel, role).map_err(|error| error.to_string())?;
            guard.recheck().map_err(|error| error.to_string())?;
        } else if options.writes() && row.is_local_workspace() {
            return Err("本机快速作战需要原已保存的账号绑定".into());
        }
        let (legacy, journal, budget) = if options.writes() {
            let folder = row
                .source()
                .ok_or("Original quick-battle source is unavailable")?;
            let legacy = if row.is_local_workspace() {
                QuickGuard::acquire_workspace(&row, &identity, role.rid, &role.server_id)?
            } else {
                QuickGuard::acquire(folder, &identity, role.rid, &role.server_id)?
            };
            let path = folder.join("diamond_spending.sqlite3");
            let journal = Journal::for_role(&path, &identity, role.rid, &role.server_id)
                .map_err(|error| error.to_string())?;
            journal
                .quickbattle_preflight()
                .map_err(|error| error.to_string())?;
            let budget = (if options.buy_50{row.policy(&identity)?}else{None})
                .map(|policy| {
                    crate::spending::Gate::new(
                        &path,
                        account,
                        channel,
                        role.rid,
                        &role.server_id,
                        policy,
                    )
                    .map(|gate| gate.with_full_approval(self.full_approval))
                    .map_err(|error| error.to_string())
                })
                .transpose()?;
            (Some(Arc::new(legacy)), Some(journal), budget)
        } else {
            (None, None, None)
        };
        scope
            .selected_start(session, role)
            .map_err(|error| error.to_string())?;
        clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        let admission = QuickAdmission {
            owner: Arc::new(()),daily_options,daily_step:self.complete_four_step().cloned(),
            run_id: uuid::Uuid::new_v4().simple().to_string(),
            original: self.clone(),
            row,
            legacy,
            identity,
            role: role.clone(),
            account: account_guard.cloned(),
            scope: scope.clone(),
            clock: clock.clone(),
            nonce: session.scope_nonce(),
            journal,
            budget,
        };
        admission.recheck()?;
        Ok(admission)
    }
}

impl QuickAdmission {
    pub(crate) fn options(&self) -> &Options {
        self.daily_options.as_ref().unwrap_or_else(||self.row.options())
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn run_id(&self) -> &str {
        &self.run_id
    }
    pub(crate) fn role(&self) -> &Role {
        &self.role
    }
    pub(crate) fn revision(&self) -> Option<&str> {
        self.original.revision.as_deref()
    }
    pub(crate) fn journal(&self) -> Result<&Journal, String> {
        self.journal
            .as_ref()
            .ok_or("Quick-battle mutation journal is unavailable".into())
    }
    pub(crate) fn budget(&self) -> Option<&crate::spending::Gate> {
        self.budget.as_ref()
    }
    pub(crate) fn journal_path(&self) -> Result<&Path, String> {
        self.journal().map(|journal| journal.quickbattle_path())
    }
    pub(crate) fn evidence(&self) -> serde_json::Value {
        let mut value=self.row.evidence();if let Some(step)=&self.daily_step{let original=value.clone();value["dailyOriginal"]=original;value["row"]=step.parameters().cloned().unwrap_or(Value::Null);value["options"]=serde_json::to_value(self.options()).unwrap_or(Value::Null);}value
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && Arc::ptr_eq(&self.original.origin, &other.original.origin)
            && self.run_id == other.run_id
            && self.nonce == other.nonce
            && self.identity == other.identity
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        if let Some(account) = &self.account {
            account.recheck().map_err(|error| error.to_string())?;
        }
        self.original.recheck_settings()?;
        self.row.recheck()?;
        if let Some(guard) = &self.legacy {
            guard.check()?;
        }
        if self.options().writes()
            && (self.legacy.is_none()
                || self.journal.is_none()
                || self.options().buy_50 && !self.row.permits_nonpaid_without_budget() && self.budget.is_none())
        {
            return Err("Original quick-battle mutation authorities are missing".into());
        }
        Ok(())
    }

    pub(crate) fn send_permit(&self) -> Result<Option<SendPermit>, String> {
        self.account.as_ref().map(AccountGuard::send_permit)
            .transpose().map_err(|error| error.to_string())
    }

    pub(crate) fn actor_guard(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<SendGuard, String> {
        self.actor_identity(codec, nonce, role)?;
        clock
            .ok_or("Native quick-battle clock is missing")?
            .observation(nonce)
            .and_then(|fresh| fresh.continue_from(&self.clock))
            .map_err(|error| error.to_string())?;
        self.scope
            .check(codec, nonce, role, clock, epoch, &Constraints::role_day())
            .map_err(|error| error.to_string())
    }
    pub(crate) fn actor_identity(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
    ) -> Result<(), String> {
        self.recheck()?;
        if nonce != self.nonce {
            return Err("Quick battle belongs to another actor".into());
        }
        let packet = role.ok_or("Native quick-battle role is missing")?;
        let value = complete_native_packet(codec, packet).map_err(|error| error.to_string())?;
        let native: Role = serde_json::from_value(value.clone())
            .map_err(|_| "Native quick-battle role is invalid")?;
        if packet.command != 10301
            || native.rid != self.role.rid
            || native.server_id != self.role.server_id
            || native.name != self.role.name
        {
            return Err("Original native quick-battle role changed".into());
        }
        Ok(())
    }
}
impl QuickAdmission{pub(crate) fn daily_step(&self)->Option<&Arc<crate::daily_complete::DailyStep>>{self.daily_step.as_ref()}}
