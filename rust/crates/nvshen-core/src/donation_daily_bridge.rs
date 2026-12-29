//! Direct finite donation producer facts, retaining its native observation and
//! original committed Permits. Summary fields do not create this object.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
use std::sync::Arc;
pub(super) struct DailyProgress{pub(super) step:Arc<DailyStep>,pub(super) terminals:Vec<crate::economic::DailyEconomicTerminal>,pub(super) last:Option<DonationObservation>,pub(super) outcome:Option<StepDisposition>,pub(super) remaining:u32}
pub(crate) struct DailyDonationFacts{step:Arc<DailyStep>,terminals:Vec<crate::economic::DailyEconomicTerminal>,last:Option<DonationObservation>,original:ExecutionAdmission,selected:EconomicSelection,at:i64,outcome:StepDisposition,remaining:u32}
pub(crate) struct DailyDonationRun{pub(crate) summary:ResultSummary,pub(crate) native:Result<DailyDonationFacts,String>}
impl DailyDonationFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="donate"{return Err("Foreign original DAILY donation facts".into());}step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        self.original.daily_complete_original()?.original()?;
        if let Some(last)=&self.last{
            let inspection=last.donation().retained_inspection(&Codec::new(crate::PROTOCOL).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            if inspection.selected.rid!=step.rid()||inspection.selected.server!=step.server()||inspection.selected.name!=step.role_name(){return Err("Original DAILY donation native role changed".into());}
        }else if !matches!(self.outcome,StepDisposition::ReadFailed|StepDisposition::ExplicitRejection){return Err("Original DAILY donation native terminal missing".into());}
        for terminal in &self.terminals{terminal.require_step(step)?;}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn remaining(&self)->u32{self.remaining}
}
impl Engine<'_>{
    pub(super) fn daily_context(&self)->Result<(),String>{if let Some(daily)=&self.daily{daily.step.read_current(self.session.scope_nonce())?;}Ok(())}
    pub(super) fn daily_constraints(&self)->Result<Constraints,String>{let constraints=Constraints::role_day();if let Some(daily)=&self.daily{constraints.hold_complete_daily(daily.step.clone())?;}Ok(constraints)}
    pub(super) fn daily_end(&mut self,outcome:StepDisposition,remaining:usize)->Result<(),String>{
        if let Some(daily)=&mut self.daily{daily.outcome=Some(outcome);daily.remaining=u32::try_from(remaining).map_err(|_|"Original DAILY donation remaining overflow")?;}Ok(())
    }
    pub(crate) async fn run_daily(mut self,step:Arc<DailyStep>)->DailyDonationRun{
        let bound=(||{if step.key()!="donate"||self.daily.is_some()||step.identity()!=self.identity{return Err("Foreign DAILY donation producer".to_owned());}
            step.read_current(self.session.scope_nonce())?;self.daily=Some(DailyProgress{step:step.clone(),terminals:vec![],last:None,outcome:None,remaining:0});self.context(AdmissionPhase::Clear)})();
        if let Err(reason)=bound{return DailyDonationRun{summary:ResultSummary::failure("donate",reason.clone()),native:Err(reason)};}
        let mut summary=ResultSummary{task:"donate",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};
        let work=self.run_loop(&mut summary).await;if let Err(reason)=&work{summary.kind=Kind::Failed;summary.detail=reason.clone();}
        let native=(||{
            // The original Clear check scans the original single DB. Any
            // reserved/attempted/unknown action prevents a reported terminal.
            self.admission.daily_complete_original()?.original()?;
            if self.writes(){self.write()?.journal().check_admission(crate::economic::Domain::Donation).map_err(|e|e.to_string())?;}
            let progress=self.daily.take().ok_or("Original DAILY donation progress missing")?;
            let outcome=if work.is_err(){if progress.terminals.iter().any(|terminal|terminal.rejected()){StepDisposition::ExplicitRejection}else{StepDisposition::ReadFailed}}else{progress.outcome.ok_or("Original DAILY donation terminal was not reached")?};
            let value=DailyDonationFacts{step,terminals:progress.terminals,last:progress.last,original:self.admission.clone(),selected:self.selected.clone(),at:self.started,outcome,remaining:progress.remaining};value.require_step(&value.step)?;Ok(value)
        })();
        if let Err(reason)=&native{summary.kind=Kind::Pending;summary.remaining_rewards=summary.remaining_rewards.max(1);summary.detail.push_str(&format!("；原DAILY捐献事实未结清：{reason}"));}
        DailyDonationRun{summary,native}
    }
}
