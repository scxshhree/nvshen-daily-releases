//! Same reservation and Session, two independently executed real producers.
use super::*;
use crate::{daily_complete::{DailyStep,StepDisposition},care::runtime_store::daily190::DailyDispatchJoint,
    economic_callers::ExecutionAdmission,free_rewards::{Engine,Kind,ResultSummary},
    free_rewards::phase_facts::PhaseFacts,receipts::daily_complete::DailyReceiptFacts,run_scope::NativeTime};
use std::sync::Arc;
enum DispatchProof{Native(Arc<super::dispatch_composition::DispatchFacts>),BeforeActor(String)}
pub(crate) struct DailyDispatchFacts{joint:Arc<DailyDispatchJoint>,at:i64,proof:DispatchProof}
impl DailyDispatchFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.joint.dispatch().same(step){return Err("Foreign DAILY dispatch terminal".into());}self.joint.original()?;step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        match &self.proof{DispatchProof::Native(facts)=>{facts.require_original_terminals()?;let saved=facts.saved().ok_or("Missing original dispatch result")?;
            if saved.complete_daily_owner_v8().is_none_or(|joint|!joint.same(&self.joint))||facts.unresolved(){return Err("Original dispatch receipt is unresolved".into());}Ok(())},DispatchProof::BeforeActor(reason)=>if reason.is_empty(){Err("Missing original dispatch failure".into())}else{Ok(())}}
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(self.joint.dispatch())}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{match &self.proof{DispatchProof::Native(facts)if facts.dry()=>StepDisposition::Preview,DispatchProof::Native(facts)if facts.no_phases()=>StepDisposition::ConfiguredNoAction,
        DispatchProof::Native(facts)if facts.completed()=>StepDisposition::Confirmed,_=>StepDisposition::ReadFailed}}
    pub(crate) fn remaining(&self)->u32{u32::from(!matches!(self.outcome(),StepDisposition::Confirmed|StepDisposition::ConfiguredNoAction))}
}
enum HangjiProof{Native{receipt:DailyReceiptFacts,phase:PhaseFacts},BeforeActor{reason:String,at:i64}}
pub(crate) struct DailyHangjiFacts{joint:Arc<DailyDispatchJoint>,proof:HangjiProof}
impl DailyHangjiFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        let idle=self.joint.hangji().ok_or("Original joint has no independent hangji")?;
        if !idle.same(step){return Err("Foreign DAILY independent hangji terminal".into());}self.joint.original()?;
        match &self.proof{HangjiProof::Native{receipt,phase}=>{receipt.require_step(step)?;phase.require_original_terminal(13018,step.identity(),step.nonce())},
            HangjiProof::BeforeActor{reason,at}=>{if reason.is_empty(){return Err("Missing original hangji preflight failure".into());}step.read_original(step.nonce())?;step.check_native_time(*at)}}
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(self.joint.hangji().ok_or("Missing original hangji step")?)}
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{HangjiProof::Native{receipt,..}=>receipt.recorded_at(),HangjiProof::BeforeActor{at,..}=>*at}}
    pub(crate) fn outcome(&self)->StepDisposition{match &self.proof{HangjiProof::Native{receipt,..}=>receipt.disposition(),HangjiProof::BeforeActor{..}=>StepDisposition::ReadFailed}}
    pub(crate) fn remaining(&self)->u32{match &self.proof{HangjiProof::Native{receipt,..}=>receipt.remaining(),HangjiProof::BeforeActor{..}=>1}}
}
#[cfg(all(test,windows))]
thread_local!{static AFTER_DISPATCH:std::cell::RefCell<Option<Box<dyn FnOnce(&tokio_util::sync::CancellationToken)>>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_after_dispatch_fixture(hook:Box<dyn FnOnce(&tokio_util::sync::CancellationToken)>){AFTER_DISPATCH.with(|slot|assert!(slot.borrow_mut().replace(hook).is_none()));}
#[cfg(all(test,windows))]
fn after_dispatch_fixture(cancel:&tokio_util::sync::CancellationToken){let hook=AFTER_DISPATCH.with(|slot|slot.borrow_mut().take());if let Some(hook)=hook{hook(cancel);}}
pub(super) struct JointRun{pub(super) summary:ResultSummary,pub(super) pending:bool}
impl LoginService{
    pub(super) async fn run_daily_dispatch_joint_v8(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,step:Arc<DailyStep>,clock:&NativeTime)->Result<JointRun,String>{
        let session=context.session.as_ref().ok_or("Original DAILY dispatch Session missing")?;let role=context.selected.as_ref().ok_or("Original DAILY dispatch role missing")?;let guard=context.account_guard.as_ref().ok_or("Original DAILY dispatch AccountGuard missing")?;
        let joint=step.begin_dispatch_joint_v8(execution,guard,&context.account,context.channel.id(),role,session,clock)?;
        let prepared=execution.preflight_dispatch_complete_daily_v8(guard,&context.account,context.channel.id(),role,joint.clone());
        let mut dispatch=match prepared{
            Ok(prepared)=>{
                let entry = prepared.entry();
                self.run_dispatch_prepared_in_context(context,operation,execution,entry,Some(Box::new(prepared))).await
            },
            Err(reason)=>{let fact=DailyDispatchFacts{joint:joint.clone(),at:step.started_at(),proof:DispatchProof::BeforeActor(reason.clone())};fact.require_step(&step)?;step.report_dispatch_v8(fact)?;
                let mut summary=ResultSummary::failure("dispatch",reason);
                let pending=match self.run_independent_joint_hangji(context,operation,execution,joint).await{Ok(pending)=>pending,Err(reason)=>{summary.detail.push_str(&format!("；独立挂机步骤尚未报告：{reason}"));true}};
                return Ok(JointRun{summary,pending});},
        };
        if dispatch.facts.unresolved(){dispatch.summary.kind=Kind::Pending;return Ok(JointRun{summary:dispatch.summary,pending:true});}
        let fact=DailyDispatchFacts{joint:joint.clone(),at:dispatch.facts.recorded_at().unwrap_or(step.started_at()),proof:DispatchProof::Native(Arc::new(dispatch.facts))};
        if let Err(reason)=fact.require_step(&step){dispatch.summary.kind=Kind::Pending;dispatch.summary.remaining_rewards=dispatch.summary.remaining_rewards.max(1);dispatch.summary.detail.push_str(&format!("；原确认前缀保留，完整终态复核未通过：{reason}"));return Ok(JointRun{summary:dispatch.summary,pending:true});}
        if let Err(reason)=step.report_dispatch_v8(fact){dispatch.summary.kind=Kind::Pending;dispatch.summary.remaining_rewards=dispatch.summary.remaining_rewards.max(1);dispatch.summary.detail.push_str(&format!("；原确认前缀保留，步骤报告未完成：{reason}"));return Ok(JointRun{summary:dispatch.summary,pending:true});}
        // Maintenance's idle phase has already finished. This is the distinct
        // registered hangji task using its own saved row and receipt fact.
        #[cfg(all(test,windows))]after_dispatch_fixture(&operation.cancel);
        let pending=match self.run_independent_joint_hangji(context,operation,execution,joint).await{
            Ok(pending)=>pending,
            Err(reason)=>{dispatch.summary.detail.push_str(&format!("；独立挂机步骤尚未报告，派遣确认前缀保留：{reason}"));true},
        };
        Ok(JointRun{summary:dispatch.summary,pending})
    }
    async fn run_independent_joint_hangji(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,joint:Arc<DailyDispatchJoint>)->Result<bool,String>{
        let session=context.session.as_ref().ok_or("Original joint hangji Session missing")?;let role=context.selected.as_ref().ok_or("Original joint hangji role missing")?;
        let mut pending=false;
        if let Some(idle)=joint.hangji(){
            let prepared=(||->Result<(bool,u32),String>{joint.hangji_current(session.scope_nonce())?;let params=idle.parameters()?;
                let dry=params.get("dry_run").map_or(Ok(false),|value|value.as_bool().ok_or("Original hangji boolean changed".to_owned()))?;
                let headroom=params.get("idle_headroom").map_or(Ok(2000),|value|value.as_u64().and_then(|value|u32::try_from(value).ok()).filter(|value|*value<=100000).ok_or("Original hangji headroom changed".to_owned()))?;Ok((dry,headroom))})();
            let(dry,headroom)=match prepared{Ok(value)=>value,Err(reason)=>{let facts=DailyHangjiFacts{joint:joint.clone(),proof:HangjiProof::BeforeActor{reason:reason.clone(),at:idle.started_at()}};
                facts.require_step(idle)?;idle.report_hangji_v8(facts,ResultSummary::failure("hangji",reason))?;return Ok(false);}};let defer=true;
            idle.require_execution_origin(execution)?;
            let journal=joint.receipt_journal()?;
            let engine=Engine::new(session,&journal,idle.identity(),&operation.cancel)?.with_daily_original_custody(idle.clone(),joint.receipt_custody()?)?;
            let engine=if dry{engine}else{engine.with_joint_idle_lock(joint.independent_idle_lock()?,role)?};
            let(summary,phase)=engine.idle_observed(dry,defer,headroom,role).await;
            match engine.close_joint_idle_native(idle.clone(),&phase,dry){
                Ok(receipt)=>{let facts=DailyHangjiFacts{joint:joint.clone(),proof:HangjiProof::Native{receipt,phase}};facts.require_step(idle)?;idle.report_hangji_v8(facts,summary)?;},
                Err(_)=>{pending=true;},
            }
        }
        Ok(pending)
    }

}
