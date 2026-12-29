//! Actual Tower native decisions and committed tokens, not a display summary.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
use std::sync::Arc;
pub(crate) struct DailyTowerFacts{step:Arc<DailyStep>,options:TowerOptions,tokens:Vec<CommittedTowerStep>,run:Option<uuid::Uuid>,outcome:StepDisposition,at:i64,tail:bool}
impl DailyTowerFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="tower"{return Err("Foreign complete DAILY Tower facts".into());}
        step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        if self.options.saved_values()!=crate::daily_four::tower_options(step.parameters()?)?.saved_values(){return Err("Original DAILY Tower derivation changed".into());}
        for token in &self.tokens{token.require_daily(self.run.ok_or("Original Tower run absent")?,step)?;}
        if self.outcome==StepDisposition::ConfiguredNoAction&&self.options.requires_native_queries(){return Err("Original Tower native no-action differs".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn tail_may_continue(&self)->bool{self.tail}
}
impl TowerEngine<'_>{
    pub(crate) async fn run_daily(mut self,step:Arc<DailyStep>)->(ResultSummary,Result<DailyTowerFacts,String>){
        let checkpoint=self.context.session.actchain_checkpoint();
        let mut result=ResultSummary{task:"tower",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};
        let work=self.run_loop(&mut result).await;let unchanged=checkpoint.as_ref().is_ok_and(|p|p.unchanged(self.context.session));
        let native=async{
            if work.is_err()&&!unchanged{return Err("Original DAILY Tower entered native requests without a complete result".into());}
            let at=self.clock.server_time(self.context.session).unwrap_or(step.started_at());
            let facts=DailyTowerFacts{step:step.clone(),options:self.options.clone(),tokens:std::mem::take(&mut self.daily_tokens),run:self.held.as_ref().map(|h|h.stamp()),outcome:if work.is_err(){StepDisposition::ReadFailed}else{self.daily_end.ok_or("Original Tower native end missing")?},at,tail:work.is_ok()||unchanged};
            facts.require_step(&step)?;Ok::<_,String>(facts)
        }.await;
        if let Err(reason)=work{result.kind=Kind::Failed;result.detail=format!("Tower native execution stopped: {reason}; confirmed {}",result.done);}
        (result,native)
    }
}
