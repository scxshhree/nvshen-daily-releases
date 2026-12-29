use super::{LoginService, Operation};
use crate::{
    codec::Codec,
    free_rewards::{Engine, Kind, Observation, ObservationState, ResultSummary},
    login::gateway::Role,
    receipts::Journal,
    run_scope::{NativeClockUse, RunScope},
    tasks::ExecutionAdmission,
    transport::{Packet, Session},
};

pub(super) struct Context<'a> {
    pub(super) session: &'a Session,
    pub(super) journal: &'a Journal,
    pub(super) original: &'a ExecutionAdmission,
    pub(super) account: &'a str,
    pub(super) channel: &'a str,
    pub(super) role: &'a Role,
}

fn native_role(codec: &Codec, packet: &Packet, expected: &Role) -> Result<Role, String> {
    let value = crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|error| error.to_string())?;
    let role: Role =
        serde_json::from_value(value.clone()).map_err(|_| "Invalid native date role")?;
    if packet.command != 10301
        || role.rid == 0
        || role.rid != expected.rid
        || role.server_id != expected.server_id
        || role.name != expected.name
        || role.name.trim().is_empty()
        || role.name.len() > 512
        || !crate::login::directory::valid_server_id(&role.server_id)
    {
        return Err("Original native hotel-date role changed".into());
    }
    Ok(role)
}

fn publish(mut summary: ResultSummary) -> ResultSummary {
    let nodes: u64 = summary
        .evidence
        .iter()
        .filter_map(|value| value["knownNodeActions"].as_u64())
        .sum();
    summary.observations.push(Observation {
        label: "Hotel date receipts".into(),
        state: if summary.kind == Kind::Failed { ObservationState::Failed } else { ObservationState::Info },
        detail: format!(
            "Independently settled runs: {}; natively confirmed node actions: {}; wallet income is not inferred",
            summary.done, nodes,
        ),
    });
    for value in &summary.evidence {
        if value["nodeActionConfirmed"].as_bool().is_some() {
            summary.observations.push(Observation {
                label: "Hotel date confirmed prefix".into(),
                state: ObservationState::Info,
                detail: serde_json::json!({
                    "index":value["index"],"command":value["command"],
                    "request":value["request"],"ackSequence":value["ackSequence"],
                    "nodeActionConfirmed":value["nodeActionConfirmed"],
                    "nativeCode":value["nativeReply"]["code"],
                    "nativeSkip":value["nativeReply"]["skip"],
                    "nativeRewards":value["nativeReply"]["rewards"],
                    "nativeAddPoint":value["nativeReply"]["add_point"],
                    "nativeTotalPoint":value["nativeReply"]["total_point"],
                    "actualIncomeProven":false,
                })
                .to_string(),
            });
        } else if value["runSettled"] == true {
            summary.observations.push(Observation {
                label: "Hotel date settled run".into(),
                state: ObservationState::Info,
                detail: serde_json::json!({
                    "runSettled":true,"tierIndex":value["target"]["tierIndex"],
                    "repeatIndex":value["target"]["repeatIndex"],
                    "quotaDecrement":value["quotaDecrement"],"actualIncomeProven":false,
                })
                .to_string(),
            });
        }
    }
    summary
}

impl LoginService {
    fn hotel_date_public_context(
        &self,
        operation: &Operation,
        task: &Context<'_>,
    ) -> Result<(), String> {
        self.active(operation)?;
        task.original.hotel_date_options()?;
        if !task.session.is_connected() {
            return Err("Original hotel-date session disconnected".into());
        }
        crate::login::legacy_process::ensure_absent()
    }

    pub(super) async fn run_hotel_date_public_task(
        &self,
        operation: &Operation,
        task: Context<'_>,
    ) -> Result<ResultSummary, String> {
        self.active(operation)?;
        let plan = task.original.hotel_date_options()?;
        if plan.tiers.is_empty() {
            return Ok(publish(ResultSummary {
                task: "date",
                kind: Kind::Skipped,
                done: 0,
                remaining_rewards: 0,
                detail: "No original hotel-date tier selected".into(),
                evidence: vec![],
                observations: vec![],
            }));
        }
        self.hotel_date_public_context(operation, &task)?;
        let codec = Codec::bundled().map_err(|_| "Protocol unavailable")?;
        let packet = task
            .session
            .latest_role()
            .await
            .ok_or("Native hotel-date role unavailable")?;
        self.hotel_date_public_context(operation, &task)?;
        let role = native_role(codec, &packet, task.role)?;
        let clock = task
            .session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|error| error.to_string())?;
        self.hotel_date_public_context(operation, &task)?;
        let at = clock
            .server_time_for(task.session, NativeClockUse::MutationPreparation)
            .map_err(|error| error.to_string())?;
        let scope = RunScope::from_native(task.session, &role, at, &clock)?;
        let admission = task.original.hotel_date_origin(
            task.account,
            task.channel,
            &role,
            task.session,
            &scope,
            &clock,
        )?;
        if admission.plan() != &plan {
            return Err("Original hotel-date plan changed before its owning actor".into());
        }
        self.hotel_date_public_context(operation, &task)?;
        let identity = admission.identity().to_owned();
        let engine = Engine::new(task.session, task.journal, &identity, &operation.cancel)?;
        Ok(publish(engine.hotel_date(admission).await))
    }
}

#[cfg(all(test, windows))]
#[path = "hotel_date_public38_tests.rs"]
mod tests;
