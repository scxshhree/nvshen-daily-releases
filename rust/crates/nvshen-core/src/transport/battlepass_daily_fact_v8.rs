//! Only the actual complete Actor producer can construct these terminal facts.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
use std::collections::BTreeMap;
pub(super) struct DailyPassProgressV8{step:Arc<DailyStep>,admission:RunAdmission,reads:Vec<super::super::battlepass_observation::DailyPassReadFactV8>,terminals:Vec<crate::economic::battlepass::DailyPassTerminalV8>,ends:BTreeMap<u16,u32>}
pub(crate) struct DailyBattlepassFactsV8{progress:DailyPassProgressV8,outcome:StepDisposition,remaining:u32,at:i64,tail_may_continue:bool}
impl DailyBattlepassFactsV8{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.progress.step.same(step)||step.key()!="battlepass"{return Err("Foreign actual DAILY battlepass facts".into());}self.progress.admission.require_daily_step_v8(step)?;step.check_native_time(self.at)?;
        for read in &self.progress.reads{read.require_step(step)?;}for terminal in &self.progress.terminals{terminal.require_step(step)?;}
        if matches!(self.outcome,StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction|StepDisposition::Preview|StepDisposition::Deferred){
            for query in self.progress.admission.queries()?{
                let count=*self.progress.ends.get(query).ok_or("Original DAILY battlepass family did not reach its actual terminal observation")?;
                let actual=self.progress.reads.iter().rev().find(|read|read.query()==*query).ok_or("Original DAILY battlepass terminal native observation missing")?;
                // Preview may include a concrete hypothetical unlock recipe;
                // executable completion always keeps the exact ready list.
                if !self.progress.admission.options().preview()&&usize::try_from(count).ok()!=Some(actual.ready_count()?){return Err("Original DAILY battlepass remaining differs from actual native list".into());}
            }
            if self.progress.ends.values().try_fold(0u32,|n,count|n.checked_add(*count)).ok_or("Original DAILY battlepass remaining overflow")?!=self.remaining{return Err("Original DAILY battlepass remaining sum changed".into());}
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.progress.step)}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn remaining(&self)->u32{self.remaining}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn tail_may_continue(&self)->bool{self.tail_may_continue}
}
impl Counts{
    pub(super) fn bind_daily_v8(&mut self,admission:&RunAdmission)->Result<(),String>{
        if let Some(step)=admission.daily_v8(){admission.require_daily_step_v8(step)?;step.read_current(step.nonce())?;
            self.daily=Some(DailyPassProgressV8{step:step.clone(),admission:admission.clone(),reads:vec![],terminals:vec![],ends:BTreeMap::new()});}Ok(())
    }
    pub(super) fn observe_daily_v8(&mut self,observed:&PassObservation,query:u16)->Result<(),String>{
        if let Some(daily)=&mut self.daily{daily.reads.push(observed.retain_daily_v8(daily.step.clone(),query)?);}Ok(())
    }
    pub(super) fn end_daily_query_v8(&mut self,query:u16,remaining:usize)->Result<(),String>{
        if let Some(daily)=&mut self.daily{let value=u32::try_from(remaining).map_err(|_|"Original DAILY battlepass remaining overflow")?;
            if daily.ends.insert(query,value).is_some(){return Err("Original DAILY battlepass family terminal repeated".into());}}Ok(())
    }
    pub(super) fn retain_daily_terminal_v8(&mut self,permit:PassPermit)->Result<(),String>{
        if let Some(daily)=&mut self.daily{daily.terminals.push(permit.retain_daily_terminal_v8(daily.step.clone()).map_err(|e|e.to_string())?);}Ok(())
    }
    pub(super) fn close_daily_v8(&mut self,failed:bool)->Result<Option<DailyBattlepassFactsV8>,String>{
        let Some(daily)=self.daily.take()else{return Ok(None);};
        if self.pending{return Err("Original DAILY battlepass writer/receipt remains unresolved".into());}
        let remaining=daily.ends.values().try_fold(0u32,|n,value|n.checked_add(*value)).ok_or("Original DAILY battlepass remaining overflow")?;
        let confirmed=daily.terminals.iter().map(|terminal|terminal.confirmed_claims()).sum::<usize>();let options=daily.admission.options();
        let outcome=if failed{StepDisposition::ReadFailed}else if options.preview(){StepDisposition::Preview}else if remaining>0{StepDisposition::Deferred}else if confirmed>0{StepDisposition::Confirmed}else{StepDisposition::AlreadySatisfied};
        let at=daily.reads.iter().map(|read|read.recorded_at()).max().unwrap_or(daily.step.started_at());
        let value=DailyBattlepassFactsV8{progress:daily,outcome,remaining,at,tail_may_continue:!failed||self.handed==0};value.recheck_original()?;Ok(Some(value))
    }
}
