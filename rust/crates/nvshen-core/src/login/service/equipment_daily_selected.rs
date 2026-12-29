//! Private original-settings dispatch. Public plan/ENABLED remains unchanged.
use super::{LoginService, Operation};
use crate::{
    codec::Codec,
    economic_callers::{EconomicSelection, ExecutionAdmission},
    free_rewards::{Kind, ResultSummary},
    login::gateway::Role,
    run_scope::{NativeClockUse, RunScope},
    transport::{Outcome, Packet, Session},
};

pub(super) struct TaskContext<'a> {
    pub(super) session: &'a Session,
    pub(super) expected: &'a Role,
    pub(super) original: &'a ExecutionAdmission,
    pub(super) selected: &'a EconomicSelection,
    pub(super) account: &'a str,
    pub(super) channel: &'a str,
}
fn summary(kind: Kind, detail: String, evidence: Vec<serde_json::Value>) -> ResultSummary {
    let done = usize::from(
        evidence
            .iter()
            .any(|value| value["confirmedCompositions"] == 1),
    );
    ResultSummary {
        task: "equipmake",
        kind,
        done,
        remaining_rewards: 0,
        detail,
        evidence,
        observations: vec![],
    }
}
fn native_role(codec: &Codec, packet: &Packet, expected: &Role) -> Result<Role, String> {
    let data = crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| "Original native equipment role is incomplete")?;
    let actual: Role = serde_json::from_value(data.clone())
        .map_err(|_| "Original native equipment role fields are invalid")?;
    if packet.command != 10301
        || actual.rid == 0
        || actual.rid != expected.rid
        || actual.server_id != expected.server_id
        || actual.name != expected.name
        || actual.name.trim().is_empty()
        || actual.name.len() > 512
        || actual.level < 30
        || !crate::login::directory::valid_server_id(&actual.server_id)
    {
        return Err("Original native equipment role changed or is below level30".into());
    }
    Ok(actual)
}
impl LoginService {
    fn selected_equipment_context(
        &self,
        operation: &Operation,
        task: &TaskContext<'_>,
    ) -> Result<(), String> {
        self.active(operation)?;
        task.original
            .server_selected_equipment_daily_options(task.selected)?;
        if !task.session.is_connected() {
            return Err("Original equipment session disconnected".into());
        }
        crate::login::legacy_process::ensure_absent()
    }
    pub(super) async fn run_selected_equipment_daily_task(
        &self,
        operation: &Operation,
        task: TaskContext<'_>,
    ) -> Result<ResultSummary, String> {
        self.active(operation)?;
        let options = task
            .original
            .server_selected_equipment_daily_options(task.selected)?;
        if options.disabled() {
            return Ok(summary(
                Kind::Skipped,
                "Equipment daily bound is zero".into(),
                vec![],
            ));
        }
        self.selected_equipment_context(operation, &task)?;
        let codec = Codec::new(crate::PROTOCOL).map_err(|_| "Protocol unavailable")?;
        let packet = task
            .session
            .latest_role()
            .await
            .ok_or("Native equipment role unavailable")?;
        self.selected_equipment_context(operation, &task)?;
        let role = native_role(&codec, &packet, task.expected)?;
        let clock = task
            .session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|error| error.to_string())?;
        self.selected_equipment_context(operation, &task)?;
        let started = clock
            .server_time_for(task.session, NativeClockUse::MutationPreparation)
            .map_err(|error| error.to_string())?;
        let scope = RunScope::from_native(task.session, &role, started, &clock)?;
        let original = task.original.server_selected_equipment_daily(
            task.selected,
            task.session,
            &role,
            &scope,
            &clock,
        )?;
        let admitted = if options.dry_run() {
            original
        } else {
            let account = task.account.to_owned();
            let channel = task.channel.to_owned();
            tokio::task::spawn_blocking(move || original.acquire_write(&account, &channel))
                .await
                .map_err(|_| "Original equipment lease check did not finish")??
        };
        self.selected_equipment_context(operation, &task)?;
        match task
            .session
            .run_selected_equipment_daily(admitted, &operation.cancel)
            .await
        {
            Ok(evidence) => {
                let kind = if evidence["confirmedCompositions"] == 1 {
                    Kind::Completed
                } else if evidence["readOnly"] == true && evidence["selectedRoot"].is_u64() {
                    Kind::Ready
                } else {
                    Kind::Skipped
                };
                Ok(summary(
                    kind,
                    "Equipment daily native result retained".into(),
                    vec![evidence],
                ))
            }
            Err(error) => Ok(summary(
                Kind::Failed,
                error.to_string(),
                vec![serde_json::json!({
                    "confirmedCompositions":0,"confirmedItems":0,
                    "cause":format!("{:?}",error.cause),"outcome":format!("{:?}",error.outcome),
                    "unknownWrite":error.outcome == Outcome::UnknownWrite,
                    "anotherAttemptAuthorized":false,
                })],
            )),
        }
    }
}

#[cfg(test)]
#[path = "equipment_daily_selected_service_tests.rs"]
mod tests;

impl LoginService{
    pub(super) async fn run_daily_equipment_task_v8(
        &self,
        operation: &Operation,
        task: TaskContext<'_>,
    ) -> Result<(ResultSummary,crate::transport::equipment_daily_selected::daily_complete::DailyEquipmentFacts),String> {
        self.active(operation)?;
        let options = task
            .original
            .server_selected_equipment_daily_options(task.selected)?;
        self.selected_equipment_context(operation, &task)?;
        let codec = Codec::new(crate::PROTOCOL).map_err(|_| "Protocol unavailable")?;
        let packet = task
            .session
            .latest_role()
            .await
            .ok_or("Native equipment role unavailable")?;
        self.selected_equipment_context(operation, &task)?;
        let role = native_role(&codec, &packet, task.expected)?;
        let clock = task
            .session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|error| error.to_string())?;
        self.selected_equipment_context(operation, &task)?;
        let started = clock
            .server_time_for(task.session, NativeClockUse::MutationPreparation)
            .map_err(|error| error.to_string())?;
        let scope = RunScope::from_native(task.session, &role, started, &clock)?;
        let original = task.original.server_selected_equipment_daily(
            task.selected,
            task.session,
            &role,
            &scope,
            &clock,
        )?;
        let admitted = if options.dry_run() {
            original
        } else {
            let account = task.account.to_owned();
            let channel = task.channel.to_owned();
            tokio::task::spawn_blocking(move || original.acquire_write(&account, &channel))
                .await
                .map_err(|_| "Original equipment lease check did not finish")??
        };
        self.selected_equipment_context(operation, &task)?;
        let(evidence,facts)=task.session.run_daily_equipment_v8(admitted,&operation.cancel).await.map_err(|e|e.to_string())?;
        let kind=match facts.outcome(){crate::daily_complete::StepDisposition::Confirmed=>Kind::Completed,crate::daily_complete::StepDisposition::Deferred=>Kind::Deferred,
            crate::daily_complete::StepDisposition::ReadFailed|crate::daily_complete::StepDisposition::ExplicitRejection=>Kind::Failed,_=>Kind::Ready};
        let mut summary=summary(kind,"Original minimum DAILY equipment native result retained".into(),vec![evidence]);summary.done=facts.confirmed_prefix() as usize;summary.remaining_rewards=facts.remaining() as usize;Ok((summary,facts))
    }

}
