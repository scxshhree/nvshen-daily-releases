//! Native invocation reports retain the exact committed original prefix.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition as DailyDisposition};
pub(crate) struct DailyStoneFacts{step:Arc<DailyStep>,report:Arc<InvocationReport>,at:i64}
impl InvocationReport{
    pub(crate) fn into_daily(self:Arc<Self>,step:Arc<DailyStep>)->Result<DailyStoneFacts,String>{
        if self.unresolved(){return Err("Original DAILY dungeon invocation unresolved".into());}
        let at=self.native_at;
        let value=DailyStoneFacts{step,report:self,at};value.require_step(&value.step)?;Ok(value)
    }
}
impl DailyStoneFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="stonedun"||self.report.admission.complete_daily_step().is_none_or(|held|!held.same(step)){return Err("Foreign DAILY dungeon invocation".into());}
        step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        if !self.report.admission.matches_derived_options(step.parameters()?)?{return Err("Original DAILY dungeon derivation differs".into());}
        if self.report.unresolved{return Err("Unresolved dungeon prefix cannot complete DAILY".into());}
        let actual=self.report.steps.iter().filter(|action|action.confirmed).collect::<Vec<_>>();
        if actual.len()!=self.report.confirmed as usize||actual.iter().any(|action|action.receipt_pending||!action.wire_started||action.completed_state.is_none()||action.outcome.is_none()||action.attempt.as_ref().is_none_or(|attempt|attempt.run_owner!=self.report.run)){return Err("Original dungeon committed native prefix changed".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->DailyDisposition{match self.report.end(){
        InvocationEnd::Preview=>DailyDisposition::Preview,
        InvocationEnd::NoWork if self.report.daily_quota_satisfied()=>DailyDisposition::AlreadySatisfied,
        InvocationEnd::NoWork=>DailyDisposition::ConfiguredNoAction,
        InvocationEnd::ConfiguredLimit|InvocationEnd::NativeQuotaUsed if !self.report.has_remaining()=>DailyDisposition::Confirmed,
        InvocationEnd::Refused|InvocationEnd::Loss0|InvocationEnd::Loss2=>DailyDisposition::ExplicitRejection,
        InvocationEnd::Blocked|InvocationEnd::ReservationBlocked=>DailyDisposition::Deferred,
        _=>DailyDisposition::ReadFailed,
    }}
    pub(crate) fn tail_may_continue(&self)->bool{self.outcome()!=DailyDisposition::ReadFailed||!self.report.steps.iter().any(|action|action.wire_started)}
}
