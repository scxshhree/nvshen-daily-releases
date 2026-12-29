//! Original saved settings/account route, shared by manual, batch and DAILY callers.
use super::*;
use crate::{
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, ResultSummary},
    run_scope::{Constraints, NativeClockUse, RunScope},
};
use serde_json::json;
pub(super) struct HomeProgressionRun {
    pub(super) summary: ResultSummary,
    pub(super) halt: bool,
    pub(super) incomplete: bool,
}
impl LoginService {
    #[inline(never)]
    pub(super) fn home_progression_task_boxed<'a>(
        &'a self,
        context: &'a Context,
        operation: &'a Operation,
        execution: &'a ExecutionAdmission,
        task: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = HomeProgressionRun> + Send + 'a>> {
        Box::pin(self.home_progression_context(context, operation, execution, task))
    }
    async fn home_progression_context(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        task: &str,
    ) -> HomeProgressionRun {
        let key = match task {
            "homeworld" => "homeworld",
            "halidom" => "halidom",
            _ => "yanfu",
        };
        let work=async{
   self.active(operation)?;let options=execution.home_progression_options(task)?;let role=context.selected.as_ref().ok_or("原角色成长角色缺失")?;let account=context.account_guard.as_ref().ok_or("需要原已保存账号")?;
   execution.home_progression_public_preflight(account,&context.account,context.channel.id(),role,task)?;super::super::legacy_process::ensure_absent()?;
   if options.no_query(){return Ok(HomeProgressionRun{summary:ResultSummary{task:key,kind:Kind::Skipped,done:0,remaining_rewards:0,detail:"原任务没有执行项".into(),evidence:vec![json!({"writes":0})],observations:vec![]},halt:false,incomplete:false});}
   let session=context.session.as_ref().ok_or("原角色成长Session缺失")?;
   session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
   let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;let scope=RunScope::from_native(session,role,now,&sampled)?;
   let admission=self.bind_home_progression(context,operation,execution,&scope,&sampled,&Constraints::role_day(),task)?;
   let report=Box::pin(session.run_home_progression(admission,&operation.cancel)).await.map_err(|e|e.to_string())?;let incomplete=report.pending||report.stopped.is_some()||!report.failed.is_empty();let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry||report.preview{Kind::Queried}else if !report.failed.is_empty(){Kind::Deferred}else if report.used==0{Kind::Skipped}else{Kind::Completed};
   let mut detail=format!("{}已独立确认{}项；未满足{}项{}",match task{"homeworld"=>"家園","halidom"=>"徽章",_=>"閻浮寶樹"},report.used,report.failed.len(),report.stopped.as_ref().map_or(String::new(),|s|format!("；{s}；不明尝试保留，未重发")));
   if task=="homeworld"&&report.last.as_ref().is_some_and(|last|last["pages"]["26004"]["is_finish"]==0){detail.push_str("；家園未开放，需在日常任務-進階歷練领取神秘奖励；套装已检查");}
   Ok::<_,String>(HomeProgressionRun{summary:ResultSummary{task:key,kind,done:report.used as usize,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"planned":report.planned,"last":report.last,"progress":report.progress,"pending":report.pending,"unmet":report.failed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
  }.await;
        work.unwrap_or_else(|detail| HomeProgressionRun {
            summary: ResultSummary::failure(key, detail),
            halt: true,
            incomplete: true,
        })
    }
}
