//! Original saved account Context/Operation; public activation is independent.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{NativeClockUse,RunScope,Constraints},free_rewards::{ResultSummary,Kind}};
use serde_json::json;
pub(super) struct ElitematchRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    #[inline(never)]pub(super) fn elitematch_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=ElitematchRun>+Send+'a>>{Box::pin(self.elitematch_context(context,operation,execution))}
    async fn elitematch_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->ElitematchRun{
        let work=async{self.active(operation)?;let options=execution.elitematch_options()?;
            if options.times==0{return Ok(ElitematchRun{summary:ResultSummary{task:"elitematch",kind:Kind::Skipped,done:0,remaining_rewards:0,detail:"序列段位本轮上限为零，未挑战".into(),evidence:vec![],observations:vec![]},halt:false,incomplete:false});}
            let role=context.selected.as_ref().ok_or("序列段位原角色缺失")?;let account=context.account_guard.as_ref().ok_or("序列段位需要原已保存账号")?;
            execution.elitematch_public_preflight(account,&context.account,context.channel.id(),role)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("序列段位原Session缺失")?;
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&sampled)?;let admission=self.bind_elitematch(context,operation,execution,&scope,&sampled,&Constraints::role_day())?;
            let report=session.run_elitematch(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            let incomplete=report.pending||report.stopped.is_some()||!options.dry&&!report.satisfied;
            let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry{Kind::Queried}else if report.closed||report.idle&&report.fights+report.resumed==0{Kind::Skipped}else if report.satisfied{Kind::Completed}else{Kind::Deferred};
            let done=report.fights as usize+report.resumed as usize;
            let detail=format!("序列段位已确认新挑战{}、续战{}，胜{} / 负{}{}",report.fights,report.resumed,report.wins,report.losses,report.stopped.as_ref().map_or_else(||report.reason.as_ref().map_or(String::new(),|s|format!("；{s}")),|e|format!("；{e}；原不明操作保留且未重发")));
            Ok::<_,String>(ElitematchRun{summary:ResultSummary{task:"elitematch",kind,done,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"last":report.last,"matched":report.matched,"recovered":report.recovered,"closed":report.closed,"satisfied":report.satisfied,"pending":report.pending,"resumed":report.resumed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
        }.await;
        work.unwrap_or_else(|detail|ElitematchRun{summary:ResultSummary::failure("elitematch",detail),halt:true,incomplete:true})
    }
    #[cfg(all(test,windows))]pub(crate) async fn elitematch_original_service_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String>{
        let operation=self.begin()?;let work=async{self.active(&operation)?;self.check_policy(&operation).await?;let held=self.context.lock().await;let context=held.as_ref().ok_or("Original elitematch Context missing")?;let role=context.selected.as_ref().ok_or("Original elitematch role missing")?;
            self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;self.active(&operation)?;Ok(self.elitematch_task_boxed(context,&operation,&execution).await.summary)}.await;self.finish(&operation);work
    }
}
