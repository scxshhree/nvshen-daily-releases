use super::*;
use crate::{
    assets::SessionNonce,
    codec::Codec,
    economic_resources::complete_native_packet,
    free_rewards::hotel_date::rules::Plan,
    login::gateway::Role,
    run_scope::{Constraints, NativeClock, NativeTime, RunScope, SendGuard},
    settings::hotel_date::Original,
    transport::{Packet, Session},
};
use serde_json::Value;

#[cfg(all(test, windows))]
#[path = "hotel_date_origin_lifetime_tests.rs"]
mod origin_lifetime_tests;

enum DateFence {
    Legacy(crate::legacy_admission::Guard),
    Workspace(crate::legacy_admission::daily_complete::DailyGuard),
}

impl DateFence {
    fn current(&self, identity: &str) -> Result<(), String> {
        match self {
            Self::Legacy(guard) => guard.check_hotel_date(identity),
            Self::Workspace(guard) => guard.current(identity),
        }
    }
}

#[derive(Clone)]
pub(crate) struct DateAdmission {
    owner: Arc<()>,
    daily_plan: Option<Plan>,
    daily_step: Option<Arc<crate::daily_complete::DailyStep>>,
    original: ExecutionAdmission,
    row: Original,
    fence: Option<Arc<DateFence>>,
    identity: String,
    role: Role,
    scope: RunScope,
    clock: NativeTime,
    nonce: SessionNonce,
}
impl ExecutionAdmission {
    fn hotel_date_original(&self) -> Result<&Original, String> {
        self.recheck_settings()?;
        let row = self
            .origin
            .hotel_date
            .as_ref()
            .map_err(|error| error.clone())?;
        row.recheck()?;
        Ok(row)
    }
    fn hotel_date_fence(&self, source: &Path, identity: &str) -> Result<DateFence, String> {
        if self.origin.task_source == Some(crate::settings::TaskSource::Local) {
            let original = self.daily_complete_original()?;
            original.current()?;
            if !original.is_local_workspace() || original.source() != Some(source) {
                return Err("Hotel date belongs to another workspace".into());
            }
            return crate::legacy_admission::daily_complete::DailyGuard::capture(
                &original, identity, "date",
            )
            .map(DateFence::Workspace);
        }
        crate::legacy_admission::Guard::hotel_date(source, identity).map(DateFence::Legacy)
    }
    pub(crate) fn hotel_date_options(&self) -> Result<Plan, String> {
        let row = self.hotel_date_original()?;
        let plan = self
            .complete_four_parameters("date")?
            .as_ref()
            .map(|value| Plan::parse(Some(value)))
            .transpose()?
            .unwrap_or_else(|| row.plan().clone());
        if !plan.dry && !plan.tiers.is_empty() && row.source().is_none() {
            return Err("Import original settings before hotel dating".into());
        }
        Ok(plan)
    }
    pub(crate) fn hotel_date_public_preflight(
        &self,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), String> {
        let plan = self.hotel_date_options()?;
        if !plan.dry && !plan.tiers.is_empty() {
            let identity = crate::spending::identity(account, channel, rid, server)
                .map_err(|error| error.to_string())?;
            let source = self
                .reward
                .legacy_source
                .as_deref()
                .ok_or("Original hotel-date source is unavailable")?;
            let guard = self.hotel_date_fence(source, &identity)?;
            guard.current(&identity)?;
            crate::receipts::Journal::new(&self.reward.journal_path)
                .hotel_date_public_preflight(&identity, rid, server)?;
            guard.current(&identity)?;
        }
        self.hotel_date_original().map(|_| ())
    }
    pub(crate) fn hotel_date_origin(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Result<DateAdmission, String> {
        let row = self.hotel_date_original()?.clone();
        let daily_plan = self
            .complete_four_parameters("date")?
            .as_ref()
            .map(|value| Plan::parse(Some(value)))
            .transpose()?;
        let plan = daily_plan.as_ref().unwrap_or_else(|| row.plan());
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let daily_step = self.complete_four_step().cloned();
        if let Some(step) = &daily_step {
            if step.key() != "date"
                || step.identity() != identity
                || step.rid() != role.rid
                || step.server() != role.server_id
                || step.role_name() != role.name
            {
                return Err("Hotel date belongs to another original DAILY step or role".into());
            }
            step.read_current(session.scope_nonce())?;
        }
        let fence = if !plan.dry && !plan.tiers.is_empty() {
            let folder = row
                .source()
                .ok_or("Import original settings before hotel dating")?;
            if daily_step.is_some() {
                // The bound daily step already keeps the original source lock.
                None
            } else {
                Some(Arc::new(self.hotel_date_fence(folder, &identity)?))
            }
        } else {
            None
        };
        scope
            .selected_start(session, role)
            .map_err(|error| error.to_string())?;
        clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        let admission = DateAdmission {
            owner: Arc::new(()),
            daily_plan,
            daily_step,
            original: self.clone(),
            row,
            fence,
            identity,
            role: role.clone(),
            scope: scope.clone(),
            clock: clock.clone(),
            nonce: session.scope_nonce(),
        };
        admission.recheck()?;
        Ok(admission)
    }
}
impl DateAdmission {
    pub(crate) fn plan(&self) -> &Plan {
        self.daily_plan.as_ref().unwrap_or_else(|| self.row.plan())
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn journal_path(&self) -> &Path {
        &self.original.reward.journal_path
    }
    pub(crate) fn role_key(&self) -> (u32, &str) {
        (self.role.rid, &self.role.server_id)
    }
    pub(crate) fn evidence(&self) -> Value {
        self.row.evidence()
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && Arc::ptr_eq(&self.original.origin, &other.original.origin)
            && self.nonce == other.nonce
            && self.identity == other.identity
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.original.recheck_settings()?;
        self.row.recheck()?;
        if let Some(fence) = &self.fence {
            fence.current(&self.identity)?;
        }
        Ok(())
    }
    pub(crate) fn actor_guard(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<SendGuard, String> {
        self.recheck()?;
        if nonce != self.nonce {
            return Err("Date belongs to another actor".into());
        }
        let value = complete_native_packet(codec, role.ok_or("Native date role missing")?)
            .map_err(|error| error.to_string())?;
        let native: Role =
            serde_json::from_value(value.clone()).map_err(|_| "Invalid native date role")?;
        if native.rid != self.role.rid
            || native.server_id != self.role.server_id
            || native.name != self.role.name
        {
            return Err("Native date role changed".into());
        }
        clock
            .ok_or("Native date clock missing")?
            .observation(nonce)
            .and_then(|fresh| fresh.continue_from(&self.clock))
            .map_err(|error| error.to_string())?;
        self.scope
            .check(codec, nonce, role, clock, epoch, &Constraints::role_day())
            .map_err(|error| error.to_string())
    }
}
impl DateAdmission {
    pub(crate) fn daily_step(&self) -> Option<&Arc<crate::daily_complete::DailyStep>> {
        self.daily_step.as_ref()
    }
}
