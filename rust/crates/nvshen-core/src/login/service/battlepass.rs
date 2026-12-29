use super::{LoginService, Operation};
use crate::{
    codec::Codec,
    economic_resources::complete_native_packet,
    free_rewards::ResultSummary,
    legacy_admission::battlepass::Entry,
    login::gateway::Role,
    run_scope::{NativeClockUse, RunScope},
    tasks::ExecutionAdmission,
    transport::{Packet, Session},
};

pub(super) struct TaskContext<'a> {
    pub(super) session: &'a Session,
    pub(super) expected: &'a Role,
    pub(super) original: &'a ExecutionAdmission,
    pub(super) account: &'a str,
    pub(super) channel: &'a str,
}

#[cfg(all(test, windows))]
#[path = "battlepass_public40_fixture.rs"]
mod public_fixture;

fn native_role(codec: &Codec, packet: &Packet, expected: &Role) -> Result<Role, String> {
    let value = complete_native_packet(codec, packet).map_err(|error| error.to_string())?;
    let role: Role =
        serde_json::from_value(value.clone()).map_err(|_| "Native battlepass role is invalid")?;
    if packet.command != 10301
        || role.rid == 0
        || role.rid != expected.rid
        || role.server_id != expected.server_id
        || role.name != expected.name
        || role.name.trim().is_empty()
        || role.name.len() > 512
        || !crate::login::directory::valid_server_id(&role.server_id)
    {
        return Err("Original native battlepass role changed".into());
    }
    Ok(role)
}

impl LoginService {
    fn battlepass_context(
        &self,
        operation: &Operation,
        task: &TaskContext<'_>,
    ) -> Result<(), String> {
        self.active(operation)?;
        task.original.battlepass_options()?;
        if !task.session.is_connected() {
            return Err("Original battlepass session disconnected".into());
        }
        crate::login::legacy_process::ensure_absent()
    }

    pub(super) async fn run_battlepass_task(
        &self,
        operation: &Operation,
        task: TaskContext<'_>,
    ) -> Result<ResultSummary, String> {
        self.battlepass_context(operation, &task)?;
        let options = task.original.battlepass_options()?;
        let codec = Codec::bundled().map_err(|_| "Native protocol is unavailable")?;
        let packet = task
            .session
            .latest_role()
            .await
            .ok_or("Native battlepass role is unavailable")?;
        self.battlepass_context(operation, &task)?;
        let role = native_role(codec, &packet, task.expected)?;
        let clock = task
            .session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|error| error.to_string())?;
        self.battlepass_context(operation, &task)?;
        let at = clock
            .server_time_for(task.session, NativeClockUse::MutationPreparation)
            .map_err(|error| error.to_string())?;
        let scope = RunScope::from_native(task.session, &role, at, &clock)?;
        let admission = task.original.battlepass_run_origin(
            task.account,
            task.channel,
            &role,
            task.session,
            &scope,
            &clock,
            Entry::Canonical,
        )?;
        if admission.options() != &options {
            return Err("Original battlepass options changed before actor ownership".into());
        }
        self.battlepass_context(operation, &task)?;
        task.session
            .run_battlepass(admission, &operation.cancel)
            .await
    }
}

#[path="battlepass_daily_service_v8.rs"]
mod complete_v8;
pub(crate) use complete_v8::DailyBattlepassNativeV8;
