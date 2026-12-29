//! Facts are created by the real quick Actor after native settlement commits.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
pub(crate) struct DailyQuickFacts{step:Arc<DailyStep>,admission:QuickAdmission,terminals:Vec<crate::economic::quickbattle::DailyQuickTerminal>,outcome:StepDisposition,at:i64,had_wire:bool}
impl DailyQuickFacts{
    pub(super) fn capture(admission:&QuickAdmission,terminals:Vec<crate::economic::quickbattle::DailyQuickTerminal>,ended:Option<StepDisposition>,failure:Option<&Error>,at:i64,had_wire:bool)->Result<Option<Self>,String>{
        let Some(step)=admission.daily_step().cloned()else{return Ok(None);};
        let free_day = if admission.options().buy_50 { None } else {
            step.check_native_time(at)?;
            Some(crate::spending::server_day(at).map_err(|e|e.to_string())?)
        };
        if failure.is_some_and(|failure|failure.outcome!=Outcome::NotSent)||admission.options().writes()&&admission.journal()?.quickbattle_pending_for_daily(free_day).map_err(|e|e.to_string())?{return Err("Original quick-battle DAILY result unresolved".into());}
        let outcome=if failure.is_some(){StepDisposition::ReadFailed}else{ended.ok_or("Original quick-battle native end missing")?};
        let facts=Self{step,admission:admission.clone(),terminals,outcome,at,had_wire};facts.require_step(&facts.step)?;Ok(Some(facts))
    }
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="fastcombat"||self.admission.daily_step().is_none_or(|held|!held.same(step)){return Err("Foreign DAILY quick-battle terminal".into());}
        step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        if self.admission.options()!=&crate::quickbattle::Options::parse(Some(step.parameters()?))?{return Err("Original DAILY quick-battle derivation changed".into());}
        for(index,terminal)in self.terminals.iter().enumerate(){terminal.require(&self.admission,index)?;}
        if self.outcome==StepDisposition::ConfiguredNoAction&&self.admission.options().times!=0||self.outcome==StepDisposition::Preview&&!self.admission.options().dry{return Err("Original quick-battle native end differs".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn tail_may_continue(&self)->bool{self.outcome!=StepDisposition::ReadFailed||!self.had_wire}
}
pub(super) struct DailyQuickProgress{pub(super) terminals:Vec<crate::economic::quickbattle::DailyQuickTerminal>,pub(super) ended:Option<StepDisposition>,pub(super) had_wire:bool}
impl Default for DailyQuickProgress{fn default()->Self{Self{terminals:Vec::new(),ended:None,had_wire:false}}}
