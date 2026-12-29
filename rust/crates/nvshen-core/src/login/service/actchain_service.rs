//! Original standalone run_daily_flow, same held Context/Operation and independent final state.
use super::*;use crate::{economic_callers::ExecutionAdmission,actchain as domain,free_rewards::{Kind,ResultSummary},transport::{Effect,RequestSpec,Packet},run_scope::NativeClockUse};use serde_json::json;use std::time::Duration;
pub(super) struct ActchainRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
 #[inline(never)]pub(super) fn actchain_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=ActchainRun>+Send+'a>>{Box::pin(self.actchain_context(context,operation,execution))}
 async fn actchain_read(&self,context:&Context,operation:&Operation,owner:&super::actchain_binding::Binding,command:u16)->Result<Packet,String>{self.active(operation)?;owner.current()?;let session=context.session.as_ref().ok_or_else(domain::bad)?;let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let time=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;if crate::spending::server_day(time).map_err(|e|e.to_string())?!=owner.day(){return Err("原一条龙已跨日".into());}let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;let role=session.request(codec,RequestSpec{command:10300,expected:10301,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;let value=crate::economic_resources::complete_native_packet(codec,&role).map_err(|e|e.to_string())?;if value["rid"]!=owner.role().rid||value["srv_id"]!=owner.role().server_id||value["name"]!=owner.role().name{return Err("原一条龙角色已变化".into());}let packet=session.request(codec,RequestSpec{command,expected:command,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;crate::economic_resources::complete_native_packet(codec,&packet).map_err(|e|e.to_string())?;owner.current()?;self.active(operation)?;Ok(packet)}
 async fn actchain_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->ActchainRun{
  let mut summary=ResultSummary{task:"actchain",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut owner=None;let mut active_scope=false;let mut pending=false;let mut halted_after_rejection=false;let mut failed=false;let mut deferred=false;let mut failures=vec![];let mut final_complete=false;
  let work=async{self.active(operation)?;let options=execution.actchain_options()?;let role=context.selected.as_ref().ok_or("原一条龙角色缺失")?;let account=context.account_guard.as_ref().ok_or("一条龙需要原已保存账号")?;execution.actchain_public_preflight(account,&context.account,context.channel.id(),role)?;let session=context.session.as_ref().ok_or("原一条龙连接缺失")?;let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let at=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;let binding=self.bind_actchain(context,operation,execution,at)?;let selected=execution.bind_actchain_parent(binding.clone())?;session.actchain_scope(Some(binding.clone())).await.map_err(|e|e.to_string())?;active_scope=true;owner=Some(binding.clone());let initial_packet=self.actchain_read(context,operation,&binding,10400).await?;let initial=domain::snapshot(&initial_packet)?;summary.evidence.push(json!({"initialDaily":initial_packet.data,"selection":options}));
   if options.dry{summary.kind=Kind::Queried;summary.detail="只读：已检查原日常进度，未执行玩法或领奖".into();return Ok::<(),String>(());}
   if !options.excluded.is_empty(){failed=true;failures.extend(options.excluded.clone());summary.evidence.push(json!({"historicalExcluded":options.excluded,"notStarted":true}));}
   let selected_keys=options.selected.clone();for key in &selected_keys{
    binding.current()?;let satisfied=domain::satisfied(key,&options.tasks,&initial);let restricted=satisfied&&key=="stonedun"&&options.tasks[key]["clear_free"]==true;
    if satisfied&&!restricted&&key!="dispatch"{summary.evidence.push(json!({"key":key,"alreadySatisfied":true,"done":0}));continue;}
    let economic_before=session.actchain_checkpoint()?;let run=self.actchain_child_boxed(context,operation,&selected,key,restricted).await;
    let unchanged=economic_before.unchanged(session);
    let row=match run{Ok(row)=>row,Err(reason)=>ResultSummary::failure(domain::FLOW.iter().copied().find(|v|*v==key).ok_or_else(domain::bad)?,reason)};
    let write_result_unknown=crate::history::Verification::from_summary(&row).is_some_and(|proof|proof.write_result_unknown);
     // The sign runner sets this evidence only after persisting the rejection.
     let rejected_sign=key=="sign"&&row.kind==Kind::Failed&&!write_result_unknown
         && row.evidence.iter().any(|fact|fact["command"]==14101&&fact["attempted"]==true&&fact["rejected"]==true);
     let unknown=row.kind==Kind::Pending||row.kind==Kind::Failed&&!unchanged&&!rejected_sign;
     summary.done=summary.done.checked_add(row.done).ok_or_else(domain::bad)?;
     summary.remaining_rewards+=row.remaining_rewards;
     if matches!(row.kind,Kind::Failed|Kind::Deferred|Kind::Pending){
      failures.push(key.clone());failed|=row.kind==Kind::Failed;deferred|=row.kind==Kind::Deferred;pending|=unknown;
     }
     summary.evidence.push(json!({"key":key,"nativeSummary":row,"readOnlyFailure":unchanged,"restrictedRewardsOnly":restricted,"unknownWrite":write_result_unknown}));
     if unknown{return Err("原步骤已进入请求但尚未结清，后续与收尾均停止".into());}
     if rejected_sign{
      halted_after_rejection=true;
      return Err(format!("{}；后续与收尾均停止",row.detail));
     }
   }
   if options.skip_finalization{return Err("日常收尾保留待核实记录，未重新提交或领取".into());}
   binding.current()?;let final_checkpoint=session.actchain_checkpoint()?;let finalized=self.actchain_child_boxed(context,operation,&selected,"$finalizer",false).await?;
   // A failed final read can follow settled writes. Only unsettled attempts go in history.
   let final_write_unknown=finalized.basic_write_unresolved();
   let stop_before_tail=final_write_unknown||(finalized.kind==Kind::Failed&&!final_checkpoint.unchanged(session));
   pending|=final_write_unknown;summary.done=summary.done.checked_add(finalized.done).ok_or_else(domain::bad)?;summary.remaining_rewards+=finalized.remaining_rewards;
   let final_error=matches!(finalized.kind,Kind::Failed|Kind::Deferred);
   summary.evidence.push(json!({"phase":"daily_finalization","summary":finalized,"unknownWrite":final_write_unknown}));
   if stop_before_tail{return Err(if final_write_unknown{format!("原活跃一条龙确认{}项；收尾请求结果待核实，未继续领奖",summary.done)}
       else{format!("原活跃一条龙确认{}项；收尾未完成，未继续领奖：{}",summary.done,finalized.detail)});}
   let daily=self.actchain_read(context,operation,&binding,10400).await?;let chests=self.actchain_read(context,operation,&binding,20300).await?;let final_state=domain::final_state(&daily,&chests)?;final_complete=final_state["complete"]==true;let missing=final_state["missing"].as_array().ok_or_else(domain::bad)?.len();summary.evidence.push(json!({"finalization":final_state}));if final_error||missing>0{deferred=true;if final_error{failed=true;}return Ok(());}
   let mut tail_failed=false;for key in &options.tail{
    binding.current()?;if tail_failed{summary.evidence.push(json!({"key":key,"notStarted":true,"reason":"前项收尾领奖未结清"}));continue;}
    if key=="battlepass"{if let Some(fence)=selected.actchain_historical_pass(account,&context.account,context.channel.id(),role)?{fence.check()?;failed=true;failures.push(key.clone());summary.evidence.push(json!({"key":"battlepass","historicalFence":fence.evidence(),"gameplayQueries":0}));continue;}}
    let checkpoint=session.actchain_checkpoint()?;let result=self.actchain_child_boxed(context,operation,&selected,key,false).await;let unchanged=checkpoint.unchanged(session);let row=result.unwrap_or_else(|reason|ResultSummary::failure(domain::TAIL.iter().copied().find(|v|*v==key).unwrap(),reason));
    let write_result_unknown=crate::history::Verification::from_summary(&row).is_some_and(|proof|proof.write_result_unknown);
    summary.done=summary.done.checked_add(row.done).ok_or_else(domain::bad)?;summary.remaining_rewards+=row.remaining_rewards;let issue=matches!(row.kind,Kind::Failed|Kind::Pending|Kind::Deferred)||row.remaining_rewards>0;if issue{failures.push(key.clone());failed|=row.kind==Kind::Failed;deferred|=row.kind==Kind::Deferred||row.remaining_rewards>0;tail_failed=matches!(row.kind,Kind::Pending)||row.kind==Kind::Failed&&!unchanged;pending|=tail_failed;}summary.evidence.push(json!({"key":key,"phase":"daily_rewards","summary":row,"readOnlyFailure":unchanged,"unknownWrite":write_result_unknown}));
   }
   binding.current()?;self.active(operation)?;Ok(())
  }.await;
  if active_scope{if let Some(session)=&context.session{if session.actchain_scope(None).await.is_err(){pending=true;}}}if let Some(binding)=&owner{if binding.current().is_err(){failed=true;}}
  if let Err(reason)=work{failed=true;summary.detail=reason;}if summary.kind!=Kind::Queried{summary.kind=if pending{Kind::Pending}else if failed{Kind::Failed}else if deferred||!final_complete{Kind::Deferred}else{Kind::Completed};if summary.detail.is_empty(){summary.detail=format!("原活跃一条龙确认{}项；{}；需检查{}项",summary.done,if final_complete{"13项日常及四档宝箱已独立确认"}else{"日常或宝箱仍未完成"},failures.len());}if summary.kind!=Kind::Completed{summary.remaining_rewards=summary.remaining_rewards.max(1);}}
   ActchainRun{halt:pending||halted_after_rejection,incomplete:!matches!(summary.kind,Kind::Completed|Kind::Queried),summary}
 }
}
