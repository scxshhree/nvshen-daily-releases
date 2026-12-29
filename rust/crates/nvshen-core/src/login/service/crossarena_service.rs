//! Original saved account Context/Operation; public activation is independent.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{NativeClockUse,RunScope,Constraints},free_rewards::{ResultSummary,Kind}};
use serde_json::json;
pub(super) struct CrossarenaRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    #[inline(never)]pub(super) fn crossarena_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=CrossarenaRun>+Send+'a>>{Box::pin(self.crossarena_context(context,operation,execution))}
    async fn crossarena_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->CrossarenaRun{
        let work=async{self.active(operation)?;let options=execution.crossarena_options()?;let role=context.selected.as_ref().ok_or("跨服竞技原角色缺失")?;let account=context.account_guard.as_ref().ok_or("跨服竞技需要原已保存账号")?;
            execution.crossarena_public_preflight(account,&context.account,context.channel.id(),role)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("跨服竞技原Session缺失")?;
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&sampled)?;let admission=self.bind_crossarena(context,operation,execution,&scope,&sampled,&Constraints::role_day())?;
            let report=session.run_crossarena(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            let incomplete=report.pending||report.stopped.is_some()||!options.dry&&!report.satisfied;
            let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry{Kind::Queried}else if report.closed{Kind::Skipped}else if report.satisfied{Kind::Completed}else{Kind::Deferred};
            let done=report.fights as usize+report.resumed as usize+report.awards.len();
            let detail=format!("跨服竞技已确认新参与{}、续战{}、宝箱{:?}{}",report.fights,report.resumed,report.awards,report.stopped.as_ref().map_or(String::new(),|e|format!("；{e}；原不明操作保留且未重发")));
            Ok::<_,String>(CrossarenaRun{summary:ResultSummary{task:"crossarena",kind,done,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"last":report.last,"closed":report.closed,"satisfied":report.satisfied,"pending":report.pending,"resumed":report.resumed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
        }.await;
        work.unwrap_or_else(|detail|CrossarenaRun{summary:ResultSummary::failure("crossarena",detail),halt:true,incomplete:true})
    }
    #[cfg(all(test,windows))]pub(crate) async fn crossarena_original_service_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String>{
        let operation=self.begin()?;let work=async{self.active(&operation)?;self.check_policy(&operation).await?;let held=self.context.lock().await;let context=held.as_ref().ok_or("Original crossarena Context missing")?;let role=context.selected.as_ref().ok_or("Original crossarena role missing")?;
            self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;self.active(&operation)?;Ok(self.crossarena_task_boxed(context,&operation,&execution).await.summary)}.await;self.finish(&operation);work
    }
}
