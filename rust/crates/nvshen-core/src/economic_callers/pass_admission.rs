//! Dedicated original-source admission. Attach under economic_callers.
use super::*;
use crate::{
    assets::SessionNonce,
    codec::Codec,
    economic_resources::complete_native_packet,
    legacy_admission::battlepass::{Entry, Mode, PassGuard},
    login::gateway::Role,
    run_scope::{Constraints, NativeClock, NativeTime, RunScope, SendGuard},
    settings::battlepass::Original,
    transport::{Packet, Session},
};
use std::sync::Mutex;

#[derive(Clone)]
pub(crate) struct PassAdmission {
    owner: Arc<()>,
    original: ExecutionAdmission,
    saved: PassSaved,
    legacy: Arc<Mutex<PassGuard>>,
    account: String,
    channel: String,
    identity: String,
    role: Role,
    nonce: SessionNonce,
    scope: RunScope,
    clock: NativeTime,
    journal: Journal,
    journal_custody:Arc<crate::settings::recruit::DeferredJournalCustody>,
    run: String,
    entry: Entry,
    daily:Option<Arc<crate::daily_complete::DailyStep>>,
}

impl ExecutionAdmission {
    fn battlepass_original(&self) -> Result<&Original, String> {
        self.recheck_settings()?;
        let saved = self.origin.battlepass.as_ref().map_err(Clone::clone)?;
        saved.recheck()?;
        Ok(saved)
    }

    pub(crate) fn battlepass_options(&self) -> Result<crate::battlepass::Options, String> {
        let saved = self.battlepass_original()?;
        if !saved.options().preview() && saved.source().is_none() {
            return Err("Import original settings before executing battlepass".into());
        }
        Ok(saved.options().clone())
    }

    pub(crate) fn battlepass_public_preflight(
        &self,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), String> {
        let options = self.battlepass_options()?;
        if options.preview() {
            return Ok(());
        }
        crate::login::legacy_process::ensure_absent()?;
        let saved = self.battlepass_original()?;
        let source = saved
            .source()
            .ok_or("Original battlepass source is unavailable")?;
        let identity = crate::spending::identity(account, channel, rid, server)
            .map_err(|error| error.to_string())?;
        let guard = PassGuard::acquire_settings(
            saved,
            &identity,
            rid,
            server,
            Mode::Execute,
            Entry::Canonical,
        )?;
        Journal::for_role(&source.join("diamond_spending.sqlite3"), &identity, rid, server)
            .map_err(|error| error.to_string())?
            .pass_preflight(rid, server)
            .map_err(|error| error.to_string())?;
        guard.check()?;
        self.battlepass_original().map(|_| ())
    }

    // Keep the independently checked identity, session, scope and clock explicit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn battlepass_origin(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
        entry: Entry,
    ) -> Result<PassAdmission, String> {
        crate::login::legacy_process::ensure_absent()?;
        let saved = self.battlepass_original()?.clone();
        if saved.options().preview() {
            return Err("Read-only battlepass options cannot create a mutation admission".into());
        }
        let source = saved
            .source()
            .ok_or("Import original battlepass settings before executing")?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let legacy = PassGuard::acquire_settings(
            &saved,
            &identity,
            role.rid,
            &role.server_id,
            Mode::Execute,
            entry,
        )?;
        let journal = Journal::for_role(
            &source.join("diamond_spending.sqlite3"), &identity, role.rid, &role.server_id,
        )
            .map_err(|error| error.to_string())?;
        journal
            .pass_preflight(role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        scope
            .selected_start(session, role)
            .map_err(|error| error.to_string())?;
        clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        let journal_custody=Arc::new(crate::settings::recruit::DeferredJournalCustody::capture(journal.pass_path())?);
        let admission = PassAdmission {
            owner: Arc::new(()),
            original: self.clone(),
            saved:saved.into(),
            legacy: Arc::new(Mutex::new(legacy)),
            account: account.into(),
            channel: channel.into(),
            identity,
            role: role.clone(),
            nonce: session.scope_nonce(),
            scope: scope.clone(),
            clock: clock.clone(),
            journal,journal_custody,
            run: uuid::Uuid::new_v4().simple().to_string(),
            entry,daily:None,
        };
        admission.recheck()?;
        Ok(admission)
    }
}

impl PassAdmission {
    pub(crate) fn composite_stage(&self)->Option<&crate::login::service::festivalclaim_scope::StageScope>{self.saved.stage()}
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.journal_custody.current()?;
        if let Some(step)=&self.daily{step.read_current(self.nonce)?;step.require_execution_origin(&self.original)?;}
        self.original.recheck_settings()?;
        self.saved.recheck()?;
        if self.options().preview() {
            return Err("Battlepass admission became a preview".into());
        }
        let legacy = self
            .legacy
            .lock()
            .map_err(|_| "Original pass lock custody was poisoned")?;
        if legacy.mode() != Mode::Execute || Some(legacy.source()) != self.saved.source() {
            return Err("Original pass source or execution custody changed".into());
        }
        legacy.check()
    }
    pub(crate) fn retain_sentinel(&self) {
        match self.legacy.lock() {
            Ok(guard) => guard.retain_sentinel(),
            Err(poisoned) => poisoned.into_inner().retain_sentinel(),
        }
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && self.nonce == other.nonce
            && self.identity == other.identity
            && self.run == other.run
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn role(&self) -> &Role {
        &self.role
    }
    pub(crate) fn run_id(&self) -> &str {
        &self.run
    }
    pub(crate) fn options(&self) -> &crate::battlepass::Options {
        self.saved.options()
    }
    pub(crate) fn allows(&self, query: u16, activation: bool) -> bool {
        if self.entry == Entry::NativeHoliday {
            query == 29331 && !activation
        } else {
            self.options().queries().contains(&query) && (!activation || self.saved.allows_activation(Some(&self.identity)))
        }
    }
    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }
    pub(crate) fn path(&self) -> &Path {
        self.journal.pass_path()
    }
    pub(crate) fn gate(&self) -> Result<Option<crate::spending::Gate>, String> {
        self.recheck()?;
        self.saved
            .activation_policy(&self.identity)?
            .map(|policy| {
                crate::spending::Gate::new(
                    self.path(),
                    &self.account,
                    &self.channel,
                    self.role.rid,
                    &self.role.server_id,
                    policy,
                )
                .map_err(|error| error.to_string())
            })
            .transpose()
            .map(|opt| opt.map(|gate| gate.with_full_approval(self.original.full_approval())))
    }
    pub(crate) fn evidence(&self) -> Result<serde_json::Value, String> {
        let legacy = self
            .legacy
            .lock()
            .map_err(|_| "Original pass custody was poisoned")?;
        Ok(serde_json::json!({
            "settings": self.saved.evidence(), "legacy": legacy.evidence(),
        }))
    }
    pub(crate) fn completion(
        &self,
        input: crate::legacy_admission::battlepass::CompletionInput<'_>,
    ) -> Result<(), String> {
        self.legacy
            .lock()
            .map_err(|_| "Original pass custody was poisoned")?
            .check_completion(input)
            .map(|_| ())
    }
    pub(crate) fn actor_guard(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<SendGuard, String> {
        crate::login::legacy_process::ensure_absent()?;
        self.recheck()?;
        if nonce != self.nonce {
            return Err("Battlepass belongs to another native actor".into());
        }
        let packet = role.ok_or("Native pass role is missing")?;
        let native: Role = serde_json::from_value(
            complete_native_packet(codec, packet)
                .map_err(|error| error.to_string())?
                .clone(),
        )
        .map_err(|_| "Native pass role is invalid")?;
        if packet.command != 10301
            || native.rid != self.role.rid
            || native.server_id != self.role.server_id
            || native.name != self.role.name
        {
            return Err("Original native pass role changed".into());
        }
        clock
            .ok_or("Native pass clock is missing")?
            .observation(nonce)
            .and_then(|fresh| fresh.continue_from(&self.clock))
            .map_err(|error| error.to_string())?;
        let constraints=self.complete_daily_constraints_v8()?;if let Some(stage)=self.composite_stage(){constraints.hold_festivalclaim(stage.clone())?;}
        self.scope
            .check(codec, nonce, role, clock, epoch, &constraints)
            .map_err(|error| error.to_string())
    }
}

#[path = "pass_execution_admission.rs"]
pub(crate) mod executor;

impl ExecutionAdmission{
    fn battlepass_complete_saved_v8(&self,step:&crate::daily_complete::DailyStep)->Result<Original,String>{
        self.recheck_settings()?;step.require_execution_origin(self)?;step.read_current(step.nonce())?;
        Original::capture_complete_daily_v8(&self.origin.store,self.revision.as_deref(),self.reward.legacy_source.as_deref(),step)
    }
    // Keep the independently checked identity, session, scope and clock explicit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn battlepass_complete_origin_v8(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
        entry: Entry,
        step:Arc<crate::daily_complete::DailyStep>,
    ) -> Result<PassAdmission, String> {
        crate::login::legacy_process::ensure_absent()?;
        let saved=self.battlepass_complete_saved_v8(&step)?;
        if saved.options().preview() {
            return Err("Read-only battlepass options cannot create a mutation admission".into());
        }
        let source = saved
            .source()
            .ok_or("Import original battlepass settings before executing")?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let legacy = PassGuard::acquire_settings(
            &saved,
            &identity,
            role.rid,
            &role.server_id,
            Mode::Execute,
            entry,
        )?;
        let journal = Journal::for_role(
            &source.join("diamond_spending.sqlite3"), &identity, role.rid, &role.server_id,
        )
            .map_err(|error| error.to_string())?;
        journal
            .pass_preflight(role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        scope
            .selected_start(session, role)
            .map_err(|error| error.to_string())?;
        clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        let journal_custody=Arc::new(crate::settings::recruit::DeferredJournalCustody::capture(journal.pass_path())?);
        let admission = PassAdmission {
            owner: Arc::new(()),
            original: self.clone(),
            saved:saved.into(),
            legacy: Arc::new(Mutex::new(legacy)),
            account: account.into(),
            channel: channel.into(),
            identity,
            role: role.clone(),
            nonce: session.scope_nonce(),
            scope: scope.clone(),
            clock: clock.clone(),
            journal,journal_custody,
            run: uuid::Uuid::new_v4().simple().to_string(),
            entry,daily:Some(step),
        };
        admission.recheck()?;
        Ok(admission)
    }}

impl PassAdmission{
    fn complete_daily_constraints_v8(&self)->Result<Constraints,String>{let value=Constraints::role_day();if let Some(step)=&self.daily{value.hold_complete_daily(step.clone())?;}Ok(value)}
    pub(crate) fn daily_v8(&self)->Option<&Arc<crate::daily_complete::DailyStep>>{self.daily.as_ref()}
    pub(crate) fn require_daily_step_v8(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if self.daily.as_ref().is_none_or(|held|!held.same(step))||self.nonce!=step.nonce()||self.identity!=step.identity()||self.role.rid!=step.rid()||self.role.server_id!=step.server()||self.role.name!=step.role_name(){return Err("Foreign original DAILY battlepass admission".into());}
        step.read_original(self.nonce)?;step.require_execution_origin(&self.original)?;self.original.daily_complete_original()?.original()
    }
}
#[path="festivalclaim_pass_origin.rs"]
mod festivalclaim_origin;
pub(crate) use festivalclaim_origin::PassSaved;

impl PassAdmission{
    // Capture happened with the original native admission, before any new row
    // could be reserved. Only its original positive mutation lazy-creates it.
    pub(crate) fn prepare_original_journal(&self)->Result<(),String>{self.recheck()?;self.journal_custody.ensure_present()?;self.recheck()}
}
