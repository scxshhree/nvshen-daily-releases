//! Native full finalizer facts, constructed only after the original Engine exits.
use super::*;
use crate::{daily_complete::{DailyStep,StepDisposition},receipts::daily_complete::DailyReceiptFacts};
use std::sync::Arc;
struct ObservedFinalState{daily:Value,boxes:Value,remaining:u32}
pub(crate) struct DailyFinalizationFacts{step:Arc<DailyStep>,terminal:DailyReceiptFacts,observed:Option<ObservedFinalState>,tail_allowed:bool}
impl DailyFinalizationFacts{
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if step.key()!="$finalizer"||!self.step.same(step){return Err("Foreign original DAILY finalizer".into());}self.terminal.require_step(step)?;
        if let Some(state)=&self.observed{
            if final_remaining(&state.daily,&state.boxes)?!=state.remaining{return Err("Original finalizer native state changed".into());}
        }else if self.tail_allowed||!matches!(self.terminal.disposition(),StepDisposition::ReadFailed|StepDisposition::ExplicitRejection){return Err("Original finalizer has no complete native terminal state".into());}
        Ok(())
    }
    pub(crate) fn recorded_at(&self)->i64{self.terminal.recorded_at()}
    pub(crate) fn disposition(&self)->StepDisposition{if self.terminal.disposition()==StepDisposition::Confirmed||self.terminal.disposition()==StepDisposition::AlreadySatisfied{if self.remaining()>0{StepDisposition::Deferred}else{self.terminal.disposition()}}else{self.terminal.disposition()}}
    pub(crate) fn remaining(&self)->u32{self.observed.as_ref().map_or(0,|state|state.remaining)}
    pub(crate) fn tail_allowed(&self)->bool{self.tail_allowed}
}
fn final_remaining(daily:&Value,boxes:&Value)->Result<u32,String>{
    let overview=task_rewards::daily_overview(daily.clone())?;let claimed=chests::claimed(boxes.clone())?;
    let daily_pending=overview.observations.len();let chest_pending=[25u16,50,75,100].iter().filter(|tier|!claimed.contains(tier)).count();
    // An unmet quick-battle objective cannot be submitted. It is still shown
    // in the overview; the submission/chest producer has no outstanding write.
    if chest_pending==0 && overview.quick_battle_only{return Ok(0);}
    u32::try_from(daily_pending+chest_pending).map_err(|_|"Finalizer count overflow".into())
}
pub(crate) struct DailyFinalizerRun{pub(crate) summary:ResultSummary,pub(crate) native:Result<DailyFinalizationFacts,String>}
#[cfg(test)]
#[test]
fn daily_finalizer_unmet_quick_battle_does_not_hide_unclaimed_tasks_or_chests(){
    let rows=crate::tasks::daily_task_ids().into_iter().map(|id|if id==90007{
        json!({"id":id,"accept_time":0,"finish":0,"progress":[{"id":0,"finish":0,"target":0,"target_val":5,"value":1,"ext_data":[]}]})
    }else{json!({"id":id,"accept_time":0,"finish":2,"progress":[]})}).collect::<Vec<_>>();
    let daily=json!({"quest_list":rows});
    let mut boxes=json!({"activity_box":[{"activity":25},{"activity":50},{"activity":75},{"activity":100}]});
    assert_eq!(final_remaining(&daily,&boxes),Ok(0));
    let mut ready=daily.clone();
    ready["quest_list"].as_array_mut().unwrap().iter_mut().find(|v|v["id"]==90007).unwrap()["finish"]=json!(1);
    assert_eq!(final_remaining(&ready,&boxes),Ok(1));
    ready["quest_list"].as_array_mut().unwrap().pop();
    assert!(final_remaining(&ready,&boxes).unwrap()>0);
    boxes["activity_box"].as_array_mut().unwrap().pop();
    assert!(final_remaining(&daily,&boxes).unwrap()>0);
}
impl Engine<'_>{
    pub(crate) async fn run_daily_finalizer(&self,step:Arc<DailyStep>,role:&Role)->DailyFinalizerRun{
        let made=Engine::new(self.session,self.journal,self.identity,self.cancel).and_then(|engine|engine.with_daily(step.clone()));
        let engine=match made{Ok(value)=>value,Err(reason)=>return DailyFinalizerRun{summary:ResultSummary::failure("actdaily",reason.clone()),native:Err(reason)}};
        // Reuse the actual canonical submission/chest producer. No public
        // summary is read below when constructing the owning native facts.
        let mut summary=engine.daily_activity(false,true,role).await;
        if summary.kind==Kind::Pending && summary.remaining_rewards==0 {
            if let Some(track)=engine.daily.as_ref(){
                if let (Ok(daily),Ok(boxes))=(track.last_data(10400),track.last_data(20300)){
                    if final_remaining(&daily,&boxes)==Ok(0) && task_rewards::daily_overview(daily.clone()).is_ok_and(|v|v.quick_battle_only) {
                        summary.kind=Kind::Completed;
                        if let Some(row)=daily["quest_list"].as_array().and_then(|v|v.iter().find(|r|r["id"]==90007)) {
                            summary.detail.push_str(&format!("（快速作戰 {}/5，未达提交条件）",row["progress"][0]["value"]));
                        }
                    }
                }
            }
        }
        let facts=(||{
            let track=engine.daily.as_ref().ok_or("Original finalizer owner missing")?;
            let success=track.control_succeeded("$finalizer")?;
            let observed=(||{let daily=track.last_data(10400)?;let boxes=track.last_data(20300)?;
                let remaining=final_remaining(&daily,&boxes)?;Ok::<_,String>(ObservedFinalState{daily,boxes,remaining})})();
            // A verified before-wire read failure is a retryable reported
            // failure. Unknown writes still fail track.close and remain Started.
            let observed=match observed{Ok(state)=>Some(state),Err(reason)if success=>return Err(reason),Err(_)=>None};
            let remaining=observed.as_ref().map_or(0,|state|state.remaining);
            track.set_remaining("$finalizer",remaining as usize)?;let terminal=track.close("$finalizer",false,false)?;
            let tail_allowed=success&&observed.as_ref().is_some_and(|state|task_rewards::daily_overview(state.daily.clone()).is_ok_and(|daily|daily.missing==0));
            let value=DailyFinalizationFacts{step:step.clone(),terminal,observed,tail_allowed};value.require_step(&step)?;Ok::<_,String>(value)
        })();
        if let Ok(facts)=&facts {
            // A complete reread can show objectives that are not yet eligible.
            // Keep them in remaining without treating them as an unknown write.
            if facts.tail_allowed() && facts.disposition()==StepDisposition::Deferred
                && summary.kind==Kind::Pending && crate::history::Verification::from_summary(&summary).is_none()
            {
                summary.kind=Kind::Deferred;
                summary.remaining_rewards=summary.remaining_rewards.max(facts.remaining() as usize);
            }
        }
        if let Err(reason)=&facts{summary.kind=Kind::Pending;summary.remaining_rewards=summary.remaining_rewards.max(1);summary.detail.push_str(&format!("；完整收尾事实未结清：{reason}"));}
        DailyFinalizerRun{summary,native:facts}
    }
}
