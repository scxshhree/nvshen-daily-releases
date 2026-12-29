//! Original saved account Context/Operation; public activation is independent.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{NativeClockUse,RunScope,Constraints},free_rewards::{ResultSummary,Kind}};
use serde_json::json;
pub(super) struct PractisePrimusRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    #[inline(never)]pub(super) fn practise_primus_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,task:&'a str)->std::pin::Pin<Box<dyn std::future::Future<Output=PractisePrimusRun>+Send+'a>>{Box::pin(self.practise_primus_context(context,operation,execution,task))}
    async fn practise_primus_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,task:&str)->PractisePrimusRun{
        let work=async{self.active(operation)?;let options=execution.practise_primus_options(task)?;let role=context.selected.as_ref().ok_or("試煉之塔 / 名人堂原角色缺失")?;let account=context.account_guard.as_ref().ok_or("試煉之塔 / 名人堂需要原已保存账号")?;
            execution.practise_primus_public_preflight(account,&context.account,context.channel.id(),role,task)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("試煉之塔 / 名人堂原Session缺失")?;
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&sampled)?;let admission=self.bind_practise_primus(context,operation,execution,&scope,&sampled,&Constraints::role_day(),task)?;
            let report=session.run_practise_primus(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            let incomplete=report.pending||report.stopped.is_some()||!options.dry&&!report.satisfied;
            let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry{Kind::Queried}else if report.closed||report.idle&&report.fights+report.resumed+report.bought==0{Kind::Skipped}else if report.satisfied{Kind::Completed}else{Kind::Deferred};
            let done=(report.fights+report.resumed) as usize;
            let detail=format!("{}已确认挑战{}、续战{}、购买次数{}，胜{} / 未通关{}{}",if task=="practise"{"試煉之塔"}else{"名人堂"},report.fights,report.resumed,report.bought,report.wins,report.losses,report.stopped.as_ref().map_or_else(||report.reason.as_ref().map_or(String::new(),|s|format!("；{s}")),|e|format!("；{e}；原不明操作保留且未重发")));
            Ok::<_,String>(PractisePrimusRun{summary:ResultSummary{task:options.task.key(),kind,done,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"last":report.last,"closed":report.closed,"satisfied":report.satisfied,"pending":report.pending,"resumed":report.resumed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
        }.await;
        work.unwrap_or_else(|detail|PractisePrimusRun{summary:ResultSummary::failure(if task=="practise"{"practise"}else{"primus"},detail),halt:true,incomplete:true})
    }

    #[cfg(all(test,windows))]pub(crate) async fn practise_primus_original_service_fixture(&self,execution:ExecutionAdmission,task:&str)->Result<ResultSummary,String>{let operation=self.begin()?;let work=async{self.active(&operation)?;self.check_policy(&operation).await?;let held=self.context.lock().await;let context=held.as_ref().ok_or("Original practise/primus Context missing")?;let role=context.selected.as_ref().ok_or("Original practise/primus role missing")?;self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;self.active(&operation)?;Ok(self.practise_primus_task_boxed(context,&operation,&execution,task).await.summary)}.await;self.finish(&operation);work}

}
