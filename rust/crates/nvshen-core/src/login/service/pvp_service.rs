//! Original overview then one native challenge per selected category, same Context/Operation.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Engine,Kind,ResultSummary},receipts::Journal};
use serde_json::json;
pub(super) struct PvpRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService {
 #[inline(never)] pub(super) fn pvp_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=PvpRun>+Send+'a>>{Box::pin(self.pvp_task(context,operation,execution))}
 async fn pvp_task(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->PvpRun{
  let mut summary=ResultSummary{task:"pvp",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut halt=false;let mut incomplete=false;let mut pending=false;
  let result=async{
   self.active(operation)?;let options=execution.pvp_options()?;let role=context.selected.as_ref().ok_or("PVP原角色缺失")?;let session=context.session.as_ref().ok_or("PVP原连接缺失")?;
   let account=context.account_guard.as_ref().ok_or("PVP总览需要原保存账号")?;account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;account.recheck().map_err(|e|e.to_string())?;
   let aliases=account.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
   let journal=Journal::new(&execution.reward_admission().journal_path).with_role_aliases(aliases)?;let engine=Engine::new(session,&journal,&identity,&operation.cancel)?;
   for key in options.keys(){account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;account.recheck().map_err(|e|e.to_string())?;self.active(operation)?;execution.pvp_options()?;let read=engine.pvp_overview(options.read_mode(key)?,role).await;let failed=matches!(read.kind,Kind::Failed|Kind::Pending);summary.observations.extend(read.observations.clone());summary.evidence.push(json!({"mode":key,"query":read}));if failed{incomplete=true;halt=true;return Err("PVP分类当前查询未完成，已停止后续分类".into());}
    if options.writes(){let selected=execution.pvp_child(key)?;let child=match key{
     "arena"=>self.arena315_task_boxed(context,operation,&selected,None).await.summary,
     "elitematch"=>self.elitematch_task_boxed(context,operation,&selected).await.summary,
     "ladder"=>self.crossladder_task_boxed(context,operation,&selected).await.summary,
     "guildwar"=>self.guild_modes_task_boxed(context,operation,&selected,"guildwar").await.summary,
     _=>return Err("PVP分类未知".into())};summary.done+=child.done;let unknown=matches!(child.kind,Kind::Pending|Kind::Failed);pending|=child.kind==Kind::Pending;let child_detail=child.detail.clone();let unmet=matches!(child.kind,Kind::Deferred);summary.evidence.push(json!({"mode":key,"execution":child}));if unknown||unmet{halt=true;incomplete=true;return Err(format!("PVP分类 {key} 出战未完整确认，已停止后续分类；{child_detail}"));}
    }self.active(operation)?;execution.pvp_options()?;
   }
   summary.kind=if options.writes()&&summary.done>0{Kind::Completed}else{Kind::Queried};summary.detail=format!("PVP总览已按保存顺序核对{}类、独立确认{}场",options.keys().len(),summary.done);Ok::<_,String>(())
  }.await;
  if let Err(error)=result{halt=true;incomplete=true;summary.detail=error;summary.remaining_rewards=1;summary.kind=if pending{Kind::Pending}else{Kind::Failed};}PvpRun{summary,halt,incomplete}
 }
}
