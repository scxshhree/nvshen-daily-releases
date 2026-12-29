//! Original manual/batch and DAILY calls share one retained native Actor owner.
use super::*;
use crate::{
    care::runtime_store::daily190::DailyRole190,
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, Observation, ObservationState, ResultSummary},
    run_scope::{Constraints, NativeClockUse, RunScope},
};
use std::sync::Arc;
pub(crate) struct GuildbossNativeFacts {
    execution: ExecutionAdmission,
    admission: super::guildboss::Admission,
    report: crate::transport::guildboss::Report,
    at: i64,
    options: crate::guildboss::Options,
}
impl GuildbossNativeFacts {
    pub(crate) fn check_original(
        &self,
        execution: &ExecutionAdmission,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<(), String> {
        self.execution.guildboss_same_origin(execution)?;
        if self.admission.account() != account
            || self.admission.channel() != channel
            || self.admission.role().rid != role.rid
            || self.admission.role().server_id != role.server_id
            || self.admission.role().name != role.name
        {
            return Err("Foreign original guildboss result".into());
        }
        self.admission.original()
    }
    pub(crate) fn require_daily_owner(&self, owner: &DailyRole190) -> Result<(), String> {
        self.admission
            .daily_owner()
            .filter(|original| original.same(owner))
            .ok_or("Guildboss facts belong to another DAILY reservation")?;
        self.admission.original()
    }
    pub(crate) fn pending(&self) -> bool {
        self.report.pending
    }
    pub(crate) fn recorded_at(&self) -> i64 {
        self.at
    }
    pub(crate) fn completed(&self) -> bool {
        !self.report.pending
            && self.report.stopped.is_none()
            && !self.options.dry
            && self.report.goal_reached
    }
    pub(crate) fn daily_complete(&self) -> bool {
        self.completed() && self.report.daily_complete
    }
    fn incomplete(&self) -> bool {
        self.pending()
            || self.report.stopped.is_some()
            || !self.options.dry && !self.report.goal_reached
    }
    pub(crate) fn summary(&self) -> ResultSummary {
        let r = &self.report;
        let done = r.fought + r.swept;
        let kind = if r.pending {
            Kind::Pending
        } else if r.stopped.is_some() {
            Kind::Failed
        } else if r.preview {
            Kind::Queried
        } else if r.goal_reached && done == 0 {
            Kind::Skipped
        } else if r.goal_reached {
            Kind::Completed
        } else {
            Kind::Deferred
        };
        let detail = if let Some(reason) = &r.stopped {
            format!(
                "公會Boss确认挑战{}次、扫荡{}次；{}",
                r.fought, r.swept, reason
            )
        } else if r.pending {
            format!("公會Boss确认{}次，原尝试待核实且未重发", done)
        } else if r.preview {
            "公會Boss日常与当前目标已查询，未挑战、扫荡或购买".into()
        } else {
            format!(
                "公會Boss确认挑战{}次、扫荡{}次；购买{}次，钻石支出{}；{}",
                r.fought,
                r.swept,
                r.bought,
                r.gold,
                if r.daily_complete {
                    "日常已达标"
                } else {
                    "日常仍有待办"
                }
            )
        };
        let state = if kind == Kind::Failed {
            ObservationState::Failed
        } else if matches!(kind, Kind::Pending | Kind::Deferred) {
            ObservationState::Pending
        } else {
            ObservationState::Info
        };
        ResultSummary {
            task: "guildboss",
            kind,
            done: done as usize,
            remaining_rewards: usize::from(self.incomplete()),
            detail: detail.clone(),
            evidence: vec![
                serde_json::json!({"fought":r.fought,"swept":r.swept,"bought":r.bought,"gold":r.gold,
                "pending":r.pending,"goalReached":r.goal_reached,"dailyComplete":r.daily_complete,"nativeFacts":r.facts,
                "source":self.admission.evidence().ok(),"recordedAt":self.at,"separateGuildRewardsClaimed":false,"grantsReplay":false}),
            ],
            observations: vec![Observation {
                label: "公會Boss".into(),
                state,
                detail,
            }],
        }
    }
}
pub(super) struct GuildTaskRun {
    pub(super) summary: ResultSummary,
    pub(super) halt: bool,
    pub(super) incomplete: bool,
    pub(crate) native: Option<GuildbossNativeFacts>,
}
impl GuildTaskRun {
    fn failed(detail: String) -> Self {
        Self {
            summary: ResultSummary::failure("guildboss", detail),
            halt: true,
            incomplete: true,
            native: None,
        }
    }
}
impl LoginService {
    #[inline(never)]
    pub(super) fn guildboss_task_boxed<'a>(
        &'a self,
        context: &'a Context,
        operation: &'a Operation,
        execution: &'a ExecutionAdmission,
        daily: Option<Arc<DailyRole190>>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = GuildTaskRun> + Send + 'a>> {
        Box::pin(self.run_guildboss_task_in_context(context, operation, execution, daily))
    }
    async fn run_guildboss_task_in_context(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        daily: Option<Arc<DailyRole190>>,
    ) -> GuildTaskRun {
        let work = async {
            self.active(operation)?;
            super::super::legacy_process::ensure_absent()?;
            let session = context
                .session
                .as_ref()
                .ok_or("Original guildboss Session missing")?;
            let role = context
                .selected
                .as_ref()
                .ok_or("Original guildboss role missing")?;
            let guard = context
                .account_guard
                .as_ref()
                .ok_or("公會Boss需要原始已保存账号")?;
            let options = if daily.is_some() {
                execution.guildboss_daily_preflight(
                    guard,
                    &context.account,
                    context.channel.id(),
                    role,
                )?;
                daily.as_ref().ok_or("Original daily owner missing")?.complete_guildboss_options_v8(execution)?.map_or_else(||execution.guildboss_daily_options(),Ok)?
            } else {
                execution.guildboss_preflight(
                    guard,
                    &context.account,
                    context.channel.id(),
                    role,
                )?;
                execution.guildboss_options()?
            };
            if options.want == 0 {
                return Ok(GuildTaskRun {
                    summary: ResultSummary {
                        task: "guildboss",
                        kind: Kind::Skipped,
                        done: 0,
                        remaining_rewards: 0,
                        detail: "公會Boss保存次数为零，未查询或操作".into(),
                        evidence: vec![],
                        observations: vec![],
                    },
                    halt: false,
                    incomplete: false,
                    native: None,
                });
            }
            let clock = session
                .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
                .await
                .map_err(|e| e.to_string())?;
            self.active(operation)?;
            let now = clock
                .server_time_for(session, NativeClockUse::MutationPreparation)
                .map_err(|e| e.to_string())?;
            let scope = RunScope::from_native(session, role, now, &clock)?;
            if let Some(owner) = &daily {
                owner.start_guildboss(
                    execution,
                    guard,
                    &context.account,
                    context.channel.id(),
                    role,
                    session.scope_nonce(),
                    now,
                )?;
            }
            let mut admission = self.bind_guildboss(
                context,
                operation,
                execution,
                &scope,
                &clock,
                &Constraints::role_day(),
            )?;
            if let Some(owner) = daily {
                admission = admission.bind_daily(owner, execution, guard)?;
            }
            let report = session
                .run_guildboss(admission.clone(), &operation.cancel)
                .await
                .map_err(|e| e.to_string())?;
            let at = report.recorded_at.unwrap_or(now);
            let facts = GuildbossNativeFacts {
                execution: execution.clone(),
                admission,
                report,
                at,
                options,
            };
            facts.check_original(execution, &context.account, context.channel.id(), role)?;
            let incomplete = facts.incomplete();
            Ok::<_, String>(GuildTaskRun {
                summary: facts.summary(),
                halt: incomplete,
                incomplete,
                native: Some(facts),
            })
        }
        .await;
        work.unwrap_or_else(GuildTaskRun::failed)
    }
    #[inline(never)]
    pub(crate) fn run_daily_guildboss(
        &self,
        generation: u64,
        execution: ExecutionAdmission,
        owner: Arc<DailyRole190>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<GuildbossNativeFacts, String>> + Send + '_>> {
        Box::pin(self.run_daily_guildboss_owned(generation, execution, owner))
    }

    async fn run_daily_guildboss_owned(
        &self,
        generation: u64,
        execution: ExecutionAdmission,
        owner: Arc<DailyRole190>,
    ) -> Result<GuildbossNativeFacts, String> {
        let operation = self.begin()?;
        let result = async {
            let mut held = self.context.lock().await;
            let context = held
                .as_mut()
                .filter(|c| c.generation == generation)
                .ok_or("Original DAILY guildboss Context changed")?;
            let role = context
                .selected
                .clone()
                .ok_or("Original DAILY guildboss role missing")?;
            let guard = context
                .account_guard
                .clone()
                .ok_or("Original DAILY guildboss account missing")?;
            owner.current_for_guildboss(
                &execution,
                &guard,
                &context.account,
                context.channel.id(),
                &role,
            )?;
            self.active(&operation)?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, &role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.active(&operation)?;
            context.assets = None;
            context.activities = None;
            context.activity_details.clear();
            // DAILY uses an actual new clock reply after the coordinator's
            // original plan, rather than rebinding a cached sample to that plan.
            let session = context
                .session
                .as_ref()
                .ok_or("Original DAILY guildboss Session missing")?;
            session
                .request(
                    crate::codec::Codec::bundled().map_err(|e| e.to_string())?,
                    crate::transport::RequestSpec {
                        command: 1199,
                        expected: 1199,
                        effect: crate::transport::Effect::ReadOnly,
                        timeout: std::time::Duration::from_secs(6),
                    },
                    &serde_json::json!({}),
                    &operation.cancel,
                )
                .await
                .map_err(|e| e.to_string())?;
            self.active(&operation)?;
            owner.current_for_guildboss(
                &execution,
                &guard,
                &context.account,
                context.channel.id(),
                &role,
            )?;
            let run = self
                .guildboss_task_boxed(context, &operation, &execution, Some(owner.clone()))
                .await;
            let facts = run.native.ok_or(run.summary.detail)?;
            facts.check_original(&execution, &context.account, context.channel.id(), &role)?;
            facts.require_daily_owner(&owner)?;
            Ok(facts)
        }
        .await;
        self.finish(&operation);
        result
    }
}

/// Constructed in the original owning producer module from its concrete native
/// result. No Summary, Value, done count, or caller supplied bool is accepted.
pub(crate) struct DailyGuildbossFactsV8{step:Arc<crate::daily_complete::DailyStep>,native:GuildbossNativeFacts}
impl GuildbossNativeFacts{
    pub(super) fn into_complete_v8(self,step:Arc<crate::daily_complete::DailyStep>)->Result<DailyGuildbossFactsV8,String>{
        let value=DailyGuildbossFactsV8{step,native:self};value.require_step(&value.step)?;
        if value.native.pending(){return Err("Original native DAILY result remains unknown".into());}Ok(value)
    }
}
impl DailyGuildbossFactsV8{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="guildboss"||self.native.admission.nonce()!=step.nonce(){return Err("Foreign complete DAILY guildboss native fact".into());}
        let owner=self.native.admission.daily_owner().ok_or("Native guildboss has no original DAILY owner")?;step.require_role_owner(owner)?;self.native.require_daily_owner(owner)?;
        step.check_native_time(self.native.recorded_at())?;if self.native.pending(){return Err("Original native DAILY guildboss result remains unknown".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.native.recorded_at()}
    pub(crate) fn remaining(&self)->u32{u32::from(!(self.native.daily_complete()))}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{use crate::daily_complete::StepDisposition;if self.native.report.preview{StepDisposition::Preview}else if self.native.report.stopped.is_some(){StepDisposition::ReadFailed}
            else if self.native.completed(){if self.native.report.fought+self.native.report.swept==0{StepDisposition::AlreadySatisfied}else{StepDisposition::Confirmed}}else{StepDisposition::Deferred}}
    pub(crate) fn report_original_owner(&self,owner:&crate::care::runtime_store::daily190::DailyRole190)->Result<(),String>{
        self.step.require_role_owner(owner)?;self.require_step(&self.step)?;owner.report_guildboss(&self.native)
    }
}
