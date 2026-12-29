//! Keep the original ExecutionAdmission Arc and trusted legacy folder.
use super::*;
use crate::{
    assets::SessionNonce,
    codec::Codec,
    economic_resources::complete_native_packet,
    login::gateway::Role,
    run_scope::{Constraints, NativeClock, NativeTime, RunScope, SendGuard},
    settings::guildwar_box::{Original, Route},
    transport::{Packet, Session},
};
use serde_json::Value;

#[derive(Clone)]
pub(crate) struct GuildBoxAdmission {
    owner: Arc<()>,
    original: ExecutionAdmission,
    row: Original,
    legacy: Option<Arc<crate::legacy_admission::Guard>>,
    identity: String,
    role: Role,
    scope: RunScope,
    clock: NativeTime,
    nonce: SessionNonce,
}

impl ExecutionAdmission {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn guildwar_box_origin(
        &self,
        route: Route,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Result<GuildBoxAdmission, String> {
        self.recheck_settings()?;
        let row = Original::capture(
            &self.origin.store,
            self.revision.as_deref(),
            self.reward.legacy_source.as_deref(),
            route,
        )?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let legacy = if row.options().enabled && !row.options().dry {
            let folder = row
                .source()
                .ok_or("Import original settings before a guild claim")?;
            Some(Arc::new(crate::legacy_admission::Guard::guildwar_box(
                folder, &identity,
            )?))
        } else {
            None
        };
        scope
            .selected_start(session, role)
            .map_err(|error| error.to_string())?;
        clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        let admission = GuildBoxAdmission {
            owner: Arc::new(()),
            original: self.clone(),
            row,
            legacy,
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

impl GuildBoxAdmission {
    pub(crate) fn enabled(&self) -> bool {
        self.row.options().enabled
    }
    pub(crate) fn dry(&self) -> bool {
        self.row.options().dry
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn journal_path(&self) -> &Path {
        &self.original.reward.journal_path
    }
    pub(crate) fn role(&self) -> &Role {
        &self.role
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
        if let Some(legacy) = &self.legacy {
            legacy.check_guildwar_box(&self.identity)?;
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
        constraints: &Constraints,
    ) -> Result<(SendGuard, (u32, String)), String> {
        self.recheck()?;
        if nonce != self.nonce {
            return Err("Guild claim belongs to another actor".into());
        }
        let packet = role.ok_or("Native guild role is unavailable")?;
        let value = complete_native_packet(codec, packet).map_err(|error| error.to_string())?;
        let native: Role =
            serde_json::from_value(value.clone()).map_err(|_| "Native guild role is invalid")?;
        if native.rid != self.role.rid
            || native.server_id != self.role.server_id
            || native.name != self.role.name
        {
            return Err("Native guild role changed".into());
        }
        let guild = value["gid"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
            .ok_or("Native guild identity is missing")?;
        let server = value["gsrv_id"]
            .as_str()
            .filter(|value| {
                !value.trim().is_empty()
                    && value.len() <= 256
                    && !value.chars().any(char::is_control)
            })
            .ok_or("Native guild server is missing")?
            .to_string();
        clock
            .ok_or("Native guild clock is missing")?
            .observation(nonce)
            .and_then(|clock| clock.continue_from(&self.clock))
            .map_err(|error| error.to_string())?;
        let guard = self
            .scope
            .check(codec, nonce, role, clock, epoch, constraints)
            .map_err(|error| error.to_string())?;
        Ok((guard, (guild, server)))
    }
}
