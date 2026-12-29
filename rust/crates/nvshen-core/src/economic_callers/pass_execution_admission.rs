//! Private whole-run admission; previews never acquire a mutation permit.
use super::*;

#[derive(Clone)]
pub(crate) enum RunAdmission {
    Execute(PassAdmission),
    Preview(PreviewAdmission),
}

#[derive(Clone)]
pub(crate) struct PreviewAdmission {
    original: ExecutionAdmission,
    saved: PassSaved,
    legacy: Option<Arc<Mutex<PassGuard>>>,
    role: Role,
    nonce: SessionNonce,
    scope: RunScope,
    clock: NativeTime,
    entry: Entry,
    daily:Option<Arc<crate::daily_complete::DailyStep>>,
}

impl ExecutionAdmission {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn battlepass_run_origin(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
        entry: Entry,
    ) -> Result<RunAdmission, String> {
        let saved = self.battlepass_original()?.clone();
        let admission = if saved.options().preview() {
            let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
                .map_err(|error| error.to_string())?;
            let legacy = saved
                .source()
                .map(|_| {
                    PassGuard::acquire_settings(
                        &saved,
                        &identity,
                        role.rid,
                        &role.server_id,
                        Mode::Preview,
                        entry,
                    )
                    .map(|guard| Arc::new(Mutex::new(guard)))
                })
                .transpose()?;
            scope
                .selected_start(session, role)
                .map_err(|error| error.to_string())?;
            clock
                .server_time(session)
                .map_err(|error| error.to_string())?;
            RunAdmission::Preview(PreviewAdmission {
                original: self.clone(),
                saved:saved.into(),
                legacy,
                role: role.clone(),
                nonce: session.scope_nonce(),
                scope: scope.clone(),
                clock: clock.clone(),
                entry,daily:None,
            })
        } else {
            // The existing exclusive legacy/native preflight precedes every execute query.
            RunAdmission::Execute(
                self.battlepass_origin(account, channel, role, session, scope, clock, entry)?,
            )
        };
        admission.recheck()?;
        admission.queries()?;
        Ok(admission)
    }
}

impl RunAdmission {
    pub(crate) fn composite_stage(&self)->Option<&crate::login::service::festivalclaim_scope::StageScope>{match self{Self::Execute(admission)=>admission.saved.stage(),Self::Preview(admission)=>admission.saved.stage()}}
    pub(crate) fn options(&self) -> &crate::battlepass::Options {
        match self {
            Self::Execute(admission) => admission.options(),
            Self::Preview(admission) => admission.saved.options(),
        }
    }

    pub(crate) fn queries(&self) -> Result<&'static [u16], String> {
        let entry = match self {
            Self::Execute(admission) => admission.entry,
            Self::Preview(admission) => admission.entry,
        };
        if entry == Entry::NativeHoliday {
            if self.options().meme_only {
                return Err("The native holiday entry cannot expand a meme-only profile".into());
            }
            Ok(&[29331])
        } else {
            Ok(self.options().queries())
        }
    }

    pub(crate) fn scope(&self) -> &RunScope {
        match self {
            Self::Execute(admission) => &admission.scope,
            Self::Preview(admission) => &admission.scope,
        }
    }

    pub(crate) fn execution(&self) -> Option<&PassAdmission> {
        match self {
            Self::Execute(admission) => Some(admission),
            Self::Preview(_) => None,
        }
    }

    pub(crate) fn allows(&self, query: u16, activation: bool) -> bool {
        match self {
            Self::Execute(admission) => admission.allows(query, activation),
            Self::Preview(admission) => {
                self.options().queries().contains(&query)
                    && (!activation || admission.saved.allows_activation(None))
                    && (admission.entry == Entry::Canonical || query == 29331 && !activation)
            }
        }
    }

    pub(crate) fn recheck(&self) -> Result<(), String> {
        if let Some(step)=self.daily_v8(){step.read_current(step.nonce())?;}
        match self {
            Self::Execute(admission) => admission.recheck(),
            Self::Preview(admission) => {
                admission.original.recheck_settings()?;
                admission.saved.recheck()?;
                if !admission.saved.options().preview() {
                    return Err("A preview cannot become an execution admission".into());
                }
                if let Some(legacy) = &admission.legacy {
                    let legacy = legacy
                        .lock()
                        .map_err(|_| "Original preview custody changed")?;
                    if legacy.mode() != Mode::Preview
                        || Some(legacy.source()) != admission.saved.source()
                    {
                        return Err("Original preview source or mode changed".into());
                    }
                    legacy.check()?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn actor_guard(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<SendGuard, String> {
        match self {
            Self::Execute(admission) => admission.actor_guard(codec, nonce, role, clock, epoch),
            Self::Preview(admission) => {
                self.recheck()?;
                if nonce != admission.nonce {
                    return Err("The pass preview belongs to another actor".into());
                }
                let packet = role.ok_or("The original preview role is missing")?;
                let native: Role = serde_json::from_value(
                    complete_native_packet(codec, packet)
                        .map_err(|error| error.to_string())?
                        .clone(),
                )
                .map_err(|_| "The original preview role is invalid")?;
                if packet.command != 10301
                    || native.rid != admission.role.rid
                    || native.server_id != admission.role.server_id
                    || native.name != admission.role.name
                {
                    return Err("The original preview role changed".into());
                }
                clock
                    .ok_or("The native preview clock is missing")?
                    .observation(nonce)
                    .and_then(|fresh| fresh.continue_from(&admission.clock))
                    .map_err(|error| error.to_string())?;
                let constraints=self.complete_daily_constraints_v8()?;if let Some(stage)=admission.saved.stage(){constraints.hold_festivalclaim(stage.clone())?;}
                admission
                    .scope
                    .check(codec, nonce, role, clock, epoch, &constraints)
                    .map_err(|error| error.to_string())
            }
        }
    }

    pub(crate) fn evidence(&self) -> Result<serde_json::Value, String> {
        match self {
            Self::Execute(admission) => admission.evidence(),
            Self::Preview(admission) => Ok(serde_json::json!({
                "settings": admission.saved.evidence(),
                "legacy": admission.legacy.as_ref().map(|legacy| {
                    legacy.lock().map(|guard| guard.evidence())
                        .map_err(|_| "Original preview custody changed".to_string())
                }).transpose()?,
                "previewOnly": true,
            })),
        }
    }
}

impl ExecutionAdmission{
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn battlepass_run_complete_v8(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
        entry: Entry,
        step:Arc<crate::daily_complete::DailyStep>,
    ) -> Result<RunAdmission, String> {
        let saved=self.battlepass_complete_saved_v8(&step)?;
        let admission = if saved.options().preview() {
            let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
                .map_err(|error| error.to_string())?;
            let legacy = saved
                .source()
                .map(|_| {
                    PassGuard::acquire_settings(
                        &saved,
                        &identity,
                        role.rid,
                        &role.server_id,
                        Mode::Preview,
                        entry,
                    )
                    .map(|guard| Arc::new(Mutex::new(guard)))
                })
                .transpose()?;
            scope
                .selected_start(session, role)
                .map_err(|error| error.to_string())?;
            clock
                .server_time(session)
                .map_err(|error| error.to_string())?;
            RunAdmission::Preview(PreviewAdmission {
                original: self.clone(),
                saved:saved.into(),
                legacy,
                role: role.clone(),
                nonce: session.scope_nonce(),
                scope: scope.clone(),
                clock: clock.clone(),
                entry,daily:Some(step.clone()),
            })
        } else {
            // The existing exclusive legacy/native preflight precedes every execute query.
            RunAdmission::Execute(
                self.battlepass_complete_origin_v8(account,channel,role,session,scope,clock,entry,step)?,
            )
        };
        admission.recheck()?;
        admission.queries()?;
        Ok(admission)
    }
}

impl RunAdmission{
    pub(crate) fn daily_v8(&self)->Option<&Arc<crate::daily_complete::DailyStep>>{match self{Self::Execute(value)=>value.daily_v8(),Self::Preview(value)=>value.daily.as_ref()}}
    fn complete_daily_constraints_v8(&self)->Result<Constraints,String>{let value=Constraints::role_day();if let Some(step)=self.daily_v8(){value.hold_complete_daily(step.clone())?;}Ok(value)}
    pub(crate) fn require_daily_step_v8(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        match self{Self::Execute(value)=>value.require_daily_step_v8(step),Self::Preview(value)=>{
            if value.daily.as_ref().is_none_or(|held|!held.same(step))||value.nonce!=step.nonce()||value.role.rid!=step.rid()||value.role.server_id!=step.server()||value.role.name!=step.role_name(){return Err("Foreign original DAILY battlepass preview".into());}
            step.read_original(step.nonce())?;step.require_execution_origin(&value.original)?;value.original.daily_complete_original()?.original()
        }}
    }
}

impl PreviewAdmission{
    pub(super) fn composite(original:ExecutionAdmission,saved:PassSaved,legacy:PassGuard,role:Role,nonce:SessionNonce,scope:RunScope,clock:NativeTime)->Self{
        Self{original,saved,legacy:Some(Arc::new(Mutex::new(legacy))),role,nonce,scope,clock,entry:Entry::NativeHoliday,daily:None}
    }
}
