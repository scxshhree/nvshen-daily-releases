//! Only the existing date producer can create this native terminal chain.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
use std::sync::Arc;
pub(crate) struct DailyDateFacts{step:Arc<DailyStep>,admission:DateAdmission,terminals:Vec<crate::receipts::hotel_date::DailyDateTerminal>,outcome:StepDisposition,at:i64,had_wire:bool}
impl DailyDateFacts{
    pub(super) fn capture(admission:&DateAdmission,terminals:Vec<crate::receipts::hotel_date::DailyDateTerminal>,ended:StepDisposition,failed:bool,at:i64,had_wire:bool,journal:&crate::receipts::Journal)->Result<Option<Self>,String>{
        let Some(step)=admission.daily_step().cloned()else{return Ok(None);};
        if !admission.plan().dry&&!admission.plan().tiers.is_empty(){journal.hotel_date_admitted_clear(admission)?;}
        let facts=Self{step,admission:admission.clone(),terminals,outcome:if failed{StepDisposition::ReadFailed}else{ended},at,had_wire};facts.require_step(&facts.step)?;Ok(Some(facts))
    }
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="date"||self.admission.daily_step().is_none_or(|held|!held.same(step)){return Err("Foreign original DAILY date facts".into());}
        step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        if self.admission.plan()!=&rules::Plan::parse(Some(step.parameters()?))?{return Err("Original DAILY date choices or limits changed".into());}
        for terminal in &self.terminals{terminal.require(&self.admission)?;}
        if self.outcome==StepDisposition::ConfiguredNoAction&&!self.admission.plan().tiers.is_empty()||self.outcome==StepDisposition::Preview&&!self.admission.plan().dry{return Err("Original date native end differs".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn tail_may_continue(&self)->bool{self.outcome!=StepDisposition::ReadFailed||!self.had_wire}
}
