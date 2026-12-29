//! The original workflow freezes its first actual 10400 snapshot. This read
//! observation can skip already-satisfied objectives; it grants no sender.
use super::*;
use crate::{assets::SessionNonce,codec::Codec,transport::{Packet,Session}};
use std::{collections::BTreeMap,sync::{Arc,Weak}};
use tokio_util::sync::CancellationToken;
#[derive(Clone,Debug,PartialEq,Eq)]
struct Objective{finish:u8,progress:Vec<(u32,u32)>}
fn snapshot(codec:&Codec,packet:&Packet)->Result<BTreeMap<u32,Objective>>{
    if packet.command!=10400{return Err(bad());}
    let value=crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
    let known=crate::tasks::daily_task_ids();let mut rows=BTreeMap::new();
    for row in value["quest_list"].as_array().ok_or_else(bad)?{
        let id=row["id"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)?;
        if !known.contains(&id){continue;}
        let finish=row["finish"].as_u64().filter(|n|*n<=2).ok_or_else(bad)? as u8;
        let mut progress=Vec::new();for part in row["progress"].as_array().ok_or_else(bad)?{
            let value=part["value"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)?;
            let target=part["target_val"].as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or_else(bad)?;
            progress.push((value,target));
        }
        if rows.insert(id,Objective{finish,progress}).is_some(){return Err(bad());}
    }if rows.is_empty(){return Err(bad());}Ok(rows)
}
fn can_skip(key:&str,params:&Value,rows:&BTreeMap<u32,Objective>)->Result<bool>{
    if key=="$finalizer"||key=="date"{return Ok(false);}
    if key=="arena"&&params.get("daily_five")==Some(&Value::Bool(true))||key=="dispatch"&&params.get("maintenance")==Some(&Value::Bool(true))||key=="stonedun"&&params.get("clear_free")==Some(&Value::Bool(true)){return Ok(false);}
    let rules:Value=serde_json::from_str(include_str!("../../../data/daily-native-rules.json")).map_err(|_|bad())?;
    let Some(id)=rules["objectiveIds"].get(key)else{return Ok(false);};let id=id.as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)?;
    Ok(rows.get(&id).is_some_and(|row|matches!(row.finish,1|2)))
}
fn same_role(codec:&Codec,packet:&Packet,step:&DailyStep)->Result<()>{
    if packet.command!=10301{return Err(bad());}let role=crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
    if role["rid"].as_u64()!=Some(u64::from(step.rid()))||role["srv_id"].as_str()!=Some(step.server())||role["name"].as_str()!=Some(step.role_name()){return Err(bad());}Ok(())
}
pub(crate) struct InitialProgress{anchor:Weak<DailyStep>,nonce:SessionNonce,packet:Packet,role_before:Packet,role_after:Packet,rows:BTreeMap<u32,Objective>}
pub(crate) enum InitialRead{Observed(Arc<InitialProgress>),Failed(DailyReadFailureFacts)}
pub(crate) struct DailyReadFailureFacts{step:Arc<DailyStep>,reason:String,at:i64}
impl DailyReadFailureFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<()>{
        if !self.step.same(step)||self.reason.is_empty()||self.reason.len()>32768{return Err(bad());}step.read_original(step.nonce())?;step.check_native_time(self.at)
    }
    pub(crate) fn recheck_original(&self)->Result<()>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn summary(&self)->crate::free_rewards::ResultSummary{crate::free_rewards::ResultSummary::failure("actchain",format!("原始日常进度读取失败，玩法与收尾均未开始：{}",self.reason))}
}
impl InitialProgress{
    pub(crate) async fn capture(step:Arc<DailyStep>,session:&Session,cancel:&CancellationToken)->Result<InitialRead>{
        let work=async{
        step.read_current(session.scope_nonce())?;
        let codec=Codec::bundled().map_err(|e|e.to_string())?;
        let role_before=session.latest_role().await.ok_or_else(bad)?;same_role(codec,&role_before,&step)?;
        let packet=session.read_complete_daily_initial(step.clone(),cancel).await.map_err(|e|e.to_string())?;
        step.read_current(session.scope_nonce())?;let role_after=session.latest_role().await.ok_or_else(bad)?;same_role(codec,&role_after,&step)?;
        if role_after.sequence<role_before.sequence||packet.sequence<=role_before.sequence{return Err(bad());}let rows=snapshot(codec,&packet)?;
        Ok::<_,String>(Arc::new(Self{nonce:session.scope_nonce(),anchor:Arc::downgrade(&step),packet,role_before,role_after,rows}))
        }.await;
        match work{Ok(initial)=>Ok(InitialRead::Observed(initial)),Err(reason)=>{
            // This producer issued only the fixed read-only 10400 request.
            let failure=DailyReadFailureFacts{at:step.started_at(),step,reason};failure.require_step(&failure.step)?;Ok(InitialRead::Failed(failure))
        }}
    }
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<()>{
        let anchor=self.anchor.upgrade().ok_or_else(bad)?;anchor.read_original(self.nonce)?;step.read_original(self.nonce)?;let codec=Codec::bundled().map_err(|e|e.to_string())?;
        same_role(codec,&self.role_before,step)?;same_role(codec,&self.role_after,step)?;
        if !anchor.same_role_step(step)||self.nonce!=step.nonce()||anchor.day()?!=step.day()?||snapshot(codec,&self.packet)?!=self.rows{return Err(bad());}Ok(())
    }
    fn satisfied(&self,step:&DailyStep)->Result<bool>{
        self.require_step(step)?;if step.key()=="$finalizer"{return Ok(false);}can_skip(step.key(),step.parameters()?,&self.rows)
    }
}
#[cfg(test)]
#[path="daily_progress_tests.rs"]
mod tests;
pub(crate) struct DailyProgressFacts{step:Arc<DailyStep>,initial:Arc<InitialProgress>,outcome:StepDisposition,at:i64}
impl DailyProgressFacts{
    pub(crate) fn choose(step:Arc<DailyStep>,initial:Arc<InitialProgress>)->Result<Option<Self>>{
        initial.require_step(&step)?;let outcome=if initial.satisfied(&step)?{StepDisposition::AlreadySatisfied}else if !step.native_qualified()?{StepDisposition::Deferred}else{return Ok(None);};
        let at=step.started_at();let result=Self{step,initial,outcome,at};result.require_step(&result.step)?;Ok(Some(result))
    }
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<()>{
        if !self.step.same(step){return Err(bad());}self.initial.require_step(step)?;step.check_native_time(self.at)?;
        match self.outcome{StepDisposition::AlreadySatisfied if self.initial.satisfied(step)?=>Ok(()),StepDisposition::Deferred if !step.native_qualified()?&&!self.initial.satisfied(step)?=>Ok(()),_=>Err(bad())}
    }
    pub(crate) fn recheck_original(&self)->Result<()>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn remaining(&self)->u32{u32::from(self.outcome==StepDisposition::Deferred)}
    pub(crate) fn summary(&self)->crate::free_rewards::ResultSummary{
        let key=profile::KEYS.iter().copied().find(|key|*key==self.step.key()).unwrap_or("actchain");
        let title=if self.outcome==StepDisposition::AlreadySatisfied{"原始日常进度已达标，未重复消耗"}else{"该日常生产者尚未取得完整公开资格，保留待完成"};
        crate::free_rewards::ResultSummary{task:key,kind:if self.outcome==StepDisposition::AlreadySatisfied{crate::free_rewards::Kind::Skipped}else{crate::free_rewards::Kind::Deferred},done:0,remaining_rewards:self.remaining() as usize,detail:format!("{}：{}",self.step.key(),title),evidence:vec![],observations:vec![]}
    }
}
