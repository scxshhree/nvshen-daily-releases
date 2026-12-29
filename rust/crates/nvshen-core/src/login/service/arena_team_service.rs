//! Original saved account Context/Operation; public activation is independent.
use super::*;
use crate::{
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, ResultSummary},
    run_scope::{Constraints, NativeClockUse, RunScope},
};
use serde_json::json;
pub(super) struct ArenaTeamRun {
    pub(super) summary: ResultSummary,
    pub(super) halt: bool,
    pub(super) incomplete: bool,
}
impl LoginService {
    #[inline(never)]
    pub(super) fn arena_team_task_boxed<'a>(
        &'a self,
        context: &'a Context,
        operation: &'a Operation,
        execution: &'a ExecutionAdmission,
        task: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ArenaTeamRun> + Send + 'a>> {
        Box::pin(self.arena_team_context(context, operation, execution, task))
    }
    async fn arena_team_context(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        task: &str,
    ) -> ArenaTeamRun {
        let work=async{self.active(operation)?;let options=execution.arena_team_options(task)?;let role=context.selected.as_ref().ok_or("合縱連橫 / 多人擂臺原角色缺失")?;let account=context.account_guard.as_ref().ok_or("合縱連橫 / 多人擂臺需要原已保存账号")?;
            execution.arena_team_public_preflight(account,&context.account,context.channel.id(),role,task)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("合縱連橫 / 多人擂臺原Session缺失")?;
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&sampled)?;let admission=self.bind_arena_team(context,operation,execution,&scope,&sampled,&Constraints::role_day(),task)?;
            let report=session.run_arena_team(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            let incomplete=report.pending||report.stopped.is_some()||!options.dry&&!report.satisfied;
            let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry{Kind::Queried}else if report.closed||report.idle&&report.fights+report.resumed+report.claimed+report.signed==0{Kind::Skipped}else if report.satisfied{Kind::Completed}else{Kind::Deferred};
            let done=(report.fights+report.resumed+report.claimed+report.signed) as usize;
            let detail=format!("{}已确认挑战{}、续战{}、领奖{}，胜{} / 未通关{}{}",options.task.name(),report.fights,report.resumed,report.claimed,report.wins,report.losses,report.stopped.as_ref().map_or_else(||report.reason.as_ref().map_or(String::new(),|s|format!("；{s}")),|e|format!("；{e}；原不明操作保留且未重发")));
            Ok::<_,String>(ArenaTeamRun{summary:ResultSummary{task:options.task.key(),kind,done,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"last":report.last,"closed":report.closed,"satisfied":report.satisfied,"pending":report.pending,"resumed":report.resumed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
        }.await;
        work.unwrap_or_else(|detail| ArenaTeamRun {
            summary: ResultSummary::failure(
                if task == "arenateam" {
                    "arenateam"
                } else {
                    "arenamany"
                },
                detail,
            ),
            halt: true,
            incomplete: true,
        })
    }
}
