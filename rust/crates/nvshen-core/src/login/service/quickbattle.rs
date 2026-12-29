use super::{LoginService, Operation};
use crate::{
    codec::Codec,
    economic_resources::complete_native_packet,
    free_rewards::{Kind, Observation, ObservationState, ResultSummary},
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
    pub(super) account_guard: Option<&'a crate::accounts::AccountGuard>,
}

fn native_role(codec: &Codec, packet: &Packet, expected: &Role) -> Result<Role, String> {
    let value = complete_native_packet(codec, packet).map_err(|error| error.to_string())?;
    let role: Role =
        serde_json::from_value(value.clone()).map_err(|_| "Native quick-battle role is invalid")?;
    if packet.command != 10301
        || role.rid == 0
        || role.rid != expected.rid
        || role.server_id != expected.server_id
        || role.name != expected.name
        || role.name.trim().is_empty()
        || role.name.len() > 512
        || !crate::login::directory::valid_server_id(&role.server_id)
    {
        return Err("Original native quick-battle role changed".into());
    }
    Ok(role)
}

impl LoginService {
    fn quickbattle_context(
        &self,
        operation: &Operation,
        task: &TaskContext<'_>,
    ) -> Result<(), String> {
        self.active(operation)?;
        task.original.quickbattle_options()?;
        if let Some(account) = task.account_guard {
            account.require_original(task.account, task.channel, task.expected)
                .and_then(|_| account.recheck()).map_err(|error| error.to_string())?;
        }
        if !task.session.is_connected() {
            return Err("Original quick-battle session disconnected".into());
        }
        crate::login::legacy_process::ensure_absent()
    }

    pub(super) async fn run_quickbattle_task(
        &self,
        operation: &Operation,
        task: TaskContext<'_>,
    ) -> Result<ResultSummary, String> {
        self.active(operation)?;
        let options = task.original.quickbattle_options()?;
        if options.times == 0 {
            return Ok(ResultSummary {
                task: "fastcombat",
                kind: Kind::Skipped,
                done: 0,
                remaining_rewards: 0,
                detail: "快速作戰次数为零，未查询或操作".into(),
                evidence: vec![],
                observations: vec![Observation {
                    label: "快速作戰".into(),
                    state: ObservationState::Info,
                    detail: "本轮次数为零".into(),
                }],
            });
        }
        self.quickbattle_context(operation, &task)?;
        let codec = Codec::bundled().map_err(|_| "Native protocol is unavailable")?;
        let packet = task
            .session
            .latest_role()
            .await
            .ok_or("Native quick-battle role is unavailable")?;
        self.quickbattle_context(operation, &task)?;
        let role = native_role(codec, &packet, task.expected)?;
        let clock = task
            .session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|error| error.to_string())?;
        self.quickbattle_context(operation, &task)?;
        let at = clock
            .server_time_for(task.session, NativeClockUse::MutationPreparation)
            .map_err(|error| error.to_string())?;
        let scope = RunScope::from_native(task.session, &role, at, &clock)?;
        let admission = task.original.quickbattle_origin(
            task.account,
            task.channel,
            &role,
            task.session,
            &scope,
            &clock,
            task.account_guard,
        )?;
        if admission.options() != &options {
            return Err("Original quick-battle options changed before actor ownership".into());
        }
        self.quickbattle_context(operation, &task)?;
        task.session
            .run_quickbattle(admission, &operation.cancel)
            .await
    }
}

#[cfg(all(test, windows))]
#[path = "quickbattle_public39_fixture.rs"]
mod public_fixture;
