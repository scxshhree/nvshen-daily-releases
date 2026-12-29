//! Original saved-account blackshop service. Public activation is separate.
use super::*;
use serde_json::json;
use crate::{economic_callers::ExecutionAdmission,run_scope::{Constraints,NativeClockUse,RunScope},free_rewards::{Kind,Observation,ObservationState,ResultSummary}};
pub(super) struct BlackshopTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl BlackshopTaskRun {fn failed(detail:String)->Self{Self {summary:ResultSummary::failure("blackshop",detail),halt:true,incomplete:true}}}
impl LoginService {
 #[inline(never)]
 pub(super) fn blackshop_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
 ->std::pin::Pin<Box<dyn std::future::Future<Output=BlackshopTaskRun>+Send+'a>> {Box::pin(self.run_blackshop_context(context,operation,execution))}
 async fn run_blackshop_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->BlackshopTaskRun {
  let result=async {
   self.active(operation)?;let options=execution.blackshop_options()?;
   let role=context.selected.as_ref().ok_or("黑市原角色缺失")?;let account=context.account_guard.as_ref().ok_or("黑市需要原保存账号")?;
   execution.blackshop_public_preflight(account,&context.account,context.channel.id(),role)?;
   if options.no_query(){return Ok::<_,String>(BlackshopTaskRun {summary:ResultSummary {task:"blackshop",kind:Kind::Skipped,done:0,remaining_rewards:0,
    detail:"黑市未配置购物清单且未开启金币自动购买，未查询或操作".into(),evidence:vec![options.options_evidence()],observations:vec![]},halt:false,incomplete:false});}
   super::super::legacy_process::ensure_absent()?;let session=context.session.as_ref().ok_or("黑市原连接缺失")?;
   let original=execution.blackshop_original()?;let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
   let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
   if !options.dry&&journal.blackshop_pending().map_err(|e|e.to_string())?{return Ok(BlackshopTaskRun {summary:ResultSummary {task:"blackshop",kind:Kind::Pending,done:0,remaining_rewards:1,
    detail:"黑市原尝试待核实，未重发".into(),evidence:vec![json!({"preexistingFence":true,"grantsReplay":false})],observations:vec![]},halt:true,incomplete:true});}
   session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec {command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
   let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
   self.active(operation)?;let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
   let scope=RunScope::from_native(session,role,now,&clock)?;let admission=self.bind_blackshop(context,operation,execution,&scope,&clock,&Constraints::role_day())?;
   let mut report=session.run_blackshop(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
   if let Err(reason)=admission.original(){report.stopped.get_or_insert(reason);}
   let pending_count=report.progress.as_ref().map_or(0,|progress|progress.pending.values().map(|n|*n as usize).sum::<usize>());
   let incomplete=report.pending||report.stopped.is_some()||!options.dry&&pending_count>0;
   let kind=if report.pending{Kind::Pending}else if report.stopped.is_some()||!options.dry&&pending_count>0{Kind::Failed}else if options.dry{Kind::Skipped}else if report.used>0{Kind::Completed}else{Kind::Ready};
   let detail=if options.dry{format!("黑市仅预览{}格，未购买或刷新",report.planned.len())}else{
    let progress=report.progress.as_ref();format!("黑市独立确认购买{}格、刷新{}次；消耗金币{}、钻石{}{}{}",report.used,progress.map_or(0,|p|p.refreshes),progress.map_or(0,|p|p.coin_spent),progress.map_or(0,|p|p.diamond_spent),
     if pending_count>0{format!("；清单尚缺{pending_count}份")}else{String::new()},if report.pending{"；原操作待核实，未重发".into()}else{report.stopped.as_ref().map_or(String::new(),|reason|format!("；{reason}"))})};
   let state=if report.pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info};
   Ok(BlackshopTaskRun {summary:ResultSummary {task:"blackshop",kind,done:report.used as usize,remaining_rewards:pending_count+usize::from(report.pending),detail:detail.clone(),
    evidence:vec![json!({"kind":"blackshop","options":options.options_evidence(),"progress":report.progress,"planned":report.planned,"nativeFacts":report.facts,"lastState":report.last,
     "pending":report.pending,"source":admission.evidence().ok(),"grantsReplay":false})],observations:vec![Observation {label:"黑市".into(),state,detail}]},halt:report.pending||report.stopped.is_some(),incomplete})
  }.await;result.unwrap_or_else(BlackshopTaskRun::failed)
 }
 #[cfg(all(test,windows))]
 pub(crate) async fn blackshop_original_service_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String> {
  let operation=self.begin()?;let work=async {self.active(&operation)?;self.check_policy(&operation).await?;
   let held=self.context.lock().await;let context=held.as_ref().ok_or("Original blackshop Context missing")?;let role=context.selected.as_ref().ok_or("Original blackshop role missing")?;
   self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;self.active(&operation)?;
   Ok(self.blackshop_task_boxed(context,&operation,&execution).await.summary)}.await;self.finish(&operation);work
 }
}
