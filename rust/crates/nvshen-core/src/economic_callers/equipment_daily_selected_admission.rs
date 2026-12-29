//! One original settings selection, actor origin, native scope and optional held lease.
use super::*;
use crate::{
    equipment_daily_selected::Options,
    login::gateway::Role,
    run_scope::{Constraints, NativeClock, NativeTime, RunScope, SendGuard},
    transport::{Cause, Packet, Session},
};

#[derive(Clone)]
pub(crate) struct ServerSelectedDailyAdmission {
    original: ExecutionAdmission,
    selected: EconomicSelection,
    actor: crate::transport::equipment_daily_selected::ActorOrigin,
    role: Role,
    scope: RunScope,
    initial: NativeTime,
    options: Options,
    source: Option<(PathBuf, String)>,
    started: i64,
    day: i64,
    write: Option<Arc<EconomicWriteAdmission>>,
    identity: Option<String>,
    daily:Option<Arc<crate::daily_complete::DailyStep>>,
}

#[cfg(test)]
#[path = "equipment_daily_selected_admission_tests.rs"]
mod tests;
impl ExecutionAdmission {
    pub(crate) fn server_selected_equipment_daily_options(
        &self,
        selected: &EconomicSelection,
    ) -> Result<Options, String> {
        self.recheck_selected_settings(selected)?;
        let Some(EconomicRequest::Equipment(original)) =
            selected.request(EconomicTask::EquipmentDaily)
        else {
            return Err("The original equipment task was not selected".into());
        };
        if let Some(step)=&selected.daily_complete{return self.economic.complete_equipment_daily_v8(self.revision.as_deref(),step.parameters()?).map(|(options,_)|options);}
        let (options, source) = self
            .economic
            .equipment_daily_selected(self.revision.as_deref())?;
        if original.is_idle_before_reads() != options.disabled()
            || original.requests_synthesis() == options.dry_run()
            || source.as_ref().map(|(path, _)| path.as_path())
                != self.reward.legacy_source.as_deref()
        {
            return Err("Equipment options differ from the same original selection".into());
        }
        Ok(options)
    }
    pub(crate) fn server_selected_equipment_daily(
        &self,
        selected: &EconomicSelection,
        session: &Session,
        role: &Role,
        scope: &RunScope,
        initial: &NativeTime,
    ) -> Result<ServerSelectedDailyAdmission, String> {
        let options = self.server_selected_equipment_daily_options(selected)?;
        let (_,source)=if let Some(step)=&selected.daily_complete{self.economic.complete_equipment_daily_v8(self.revision.as_deref(),step.parameters()?)?}else{self.economic.equipment_daily_selected(self.revision.as_deref())?};
        let started = scope
            .selected_start(session, role)
            .map_err(|error| format!("{error:?}"))?;
        let now = initial
            .server_time(session)
            .map_err(|error| format!("{error:?}"))?;
        let day = crate::spending::server_day(started).map_err(|error| error.to_string())?;
        if now < started || crate::spending::server_day(now).ok() != Some(day) {
            return Err("Original equipment scope crossed its native service day".into());
        }
        Ok(ServerSelectedDailyAdmission {
            original: self.clone(),
            selected: selected.clone(),
            actor: session.equipment_daily_origin(),
            role: role.clone(),
            scope: scope.clone(),
            initial: initial.clone(),
            options,
            source,
            started,
            day,
            write: None,
            identity: None,daily:selected.daily_complete.clone(),
        })
    }
}
impl ServerSelectedDailyAdmission {
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.original.recheck_selected_settings(&self.selected)?;
        let(options,source)=if let Some(step)=&self.daily{
            step.read_current(step.nonce())?;self.original.economic.complete_equipment_daily_v8(self.original.revision.as_deref(),step.parameters()?)?
        }else{self.original.economic.equipment_daily_selected(self.original.revision.as_deref())?};
        if options.raw() != self.options.raw()
            || options.revision() != self.options.revision()
            || source != self.source
        {
            return Err("Original equipment daily row or source changed".into());
        }
        if let Some(write) = &self.write {
            write.recheck_before_native_reads(
                &self.original,
                &self.selected,
                self.identity
                    .as_deref()
                    .ok_or("Missing original equipment identity")?,
                EconomicTask::EquipmentDaily,
            )?;
        }
        Ok(())
    }
    pub(crate) fn acquire_write(&self, account: &str, channel: &str) -> Result<Self, String> {
        self.recheck()?;
        if self.options.disabled() || self.options.dry_run() || self.write.is_some() {
            return Err("Read-only equipment options cannot acquire a mutation lease".into());
        }
        let identity =
            crate::spending::identity(account, channel, self.role.rid, &self.role.server_id)
                .map_err(|error| error.to_string())?;
        let write = self
            .original
            .prepare_economic_for_role(&self.selected, &identity, &self.role)?
            .ok_or("Original equipment selection has no mutation admission")?;
        write.recheck_before_reservation(
            &self.original,
            &self.selected,
            &identity,
            EconomicTask::EquipmentDaily,
        )?;
        let mut admitted = self.clone();
        admitted.identity = Some(identity);
        admitted.write = Some(Arc::new(write));
        admitted.recheck()?;
        admitted
            .journal()?
            .check_equipment_admission_on(admitted.daily_v8().map(|_| admitted.day()))
            .map_err(|error| error.to_string())?;
        Ok(admitted)
    }
    pub(crate) fn journal(&self) -> Result<&Journal, String> {
        self.write
            .as_ref()
            .map(|write| write.journal())
            .ok_or_else(|| "Original equipment mutation lease is absent".into())
    }
    #[cfg(test)]
    pub(crate) fn identity(&self) -> Result<&str, String> {
        self.identity
            .as_deref()
            .ok_or_else(|| "Original equipment identity is absent".into())
    }
    pub(crate) fn check_session(&self, session: &Session, clock: &NativeTime) -> Result<(), Cause> {
        self.recheck().inspect_err(|e|eprintln!("装备绑定复核 {e}")).map_err(|_| Cause::ScopeChanged)?;
        if !self.actor.matches(session)
            || self.scope.selected_start(session, &self.role).ok() != Some(self.started)
        {
            return Err(Cause::ScopeChanged);
        }
        let now = clock.server_time(session)?;
        if now < self.started || crate::spending::server_day(now).ok() != Some(self.day) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
    pub(crate) fn check_actor(
        &self,
        codec: &crate::codec::Codec,
        nonce: crate::assets::SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<(SendGuard, NativeTime), Cause> {
        let role = role.ok_or(Cause::ScopeChanged)?;
        let data = crate::economic_resources::complete_native_packet(codec, role)
            .map_err(|_| Cause::InvalidPacket)?;
        if role.command != 10301 || data["lev"].as_u64().is_none_or(|value| value < 30) {
            return Err(Cause::ScopeChanged);
        }
        let observation = clock
            .ok_or(Cause::ScopeChanged)?
            .observation(nonce)?
            .continue_from(&self.initial)?;
        let guard = self.scope.check(
            codec,
            nonce,
            Some(role),
            clock,
            epoch,
            &self.daily_constraints().map_err(|_|Cause::ScopeChanged)?,
        )?;
        if guard.server_time() < self.started || guard.service_day() != self.day {
            return Err(Cause::ScopeChanged);
        }
        Ok((guard, observation))
    }
    pub(crate) fn options(&self) -> &Options {
        &self.options
    }
    pub(crate) fn role(&self) -> &Role {
        &self.role
    }
    pub(crate) fn initial(&self) -> &NativeTime {
        &self.initial
    }
    pub(crate) fn actor(&self) -> &crate::transport::equipment_daily_selected::ActorOrigin {
        &self.actor
    }
    pub(crate) fn started(&self) -> i64 {
        self.started
    }
    pub(crate) fn day(&self) -> i64 {
        self.day
    }
    pub(crate) fn revision(&self) -> Option<&str> {
        self.original.revision.as_deref()
    }
    pub(crate) fn source(&self) -> Option<&str> {
        self.source.as_ref().map(|(_, hash)| hash.as_str())
    }
}

impl ServerSelectedDailyAdmission{
    fn daily_constraints(&self)->Result<Constraints,String>{let value=Constraints::role_day();if let Some(step)=&self.daily{value.hold_complete_daily(step.clone())?;}Ok(value)}
    pub(crate) fn daily_v8(&self)->Option<&Arc<crate::daily_complete::DailyStep>>{self.daily.as_ref()}
    pub(crate) fn require_daily_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if self.daily.as_ref().is_none_or(|held|!held.same(step))||step.rid()!=self.role.rid||step.server()!=self.role.server_id||step.role_name()!=self.role.name{return Err("Foreign original DAILY selected equipment admission".into());}step.read_original(step.nonce())?;self.original.daily_complete_original()?.original()
    }
}
