//! Same server-selected native owner and durable terminal, never public Value.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
fn original_daily_objective(packet:&Packet)->Result<native::Objective,String>{
    if packet.command!=10400||packet.sequence==0{return Err("Original DAILY equipment initial packet missing".into());}
    let codec=Codec::bundled().map_err(|e|e.to_string())?;
    let data=crate::economic_resources::complete_native_packet(codec,packet).map_err(|e|e.to_string())?;
    native::Objective::from_data(&data).map_err(|e|e.to_string())
}
pub(crate) struct DailyEquipmentFacts{step:Arc<DailyStep>,admission:ServerSelectedDailyAdmission,daily:Packet,objective:native::Objective,terminal:Option<crate::economic::equipment_daily_selected::SelectedPermit>,outcome:StepDisposition,at:i64,prefix:u32}
impl DailyEquipmentFacts{
    pub(super) fn capture(admission:&ServerSelectedDailyAdmission,daily:&Packet,outcome:StepDisposition,terminal:Option<crate::economic::equipment_daily_selected::SelectedPermit>,at:i64)->Result<Option<Self>,String>{
        let Some(step)=admission.daily_v8().cloned()else{return Ok(None);};step.read_original(step.nonce())?;
        let objective=original_daily_objective(daily)?;
        let prefix=u32::from(terminal.is_some());let value=Self{step,admission:admission.clone(),daily:daily.clone(),objective,terminal,outcome,at,prefix};value.require_step(&value.step)?;Ok(Some(value))
    }
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="equipmake"||self.prefix>1{return Err("Foreign original DAILY equipment facts".into());}self.admission.require_daily_step(step)?;step.read_original(step.nonce())?;step.check_native_time(self.at)?;
        if original_daily_objective(&self.daily)?!=self.objective{return Err("Original DAILY equipment initial native objective changed".into());}
        if let Some(terminal)=&self.terminal{
            if self.prefix!=1||!self.objective.pending()||!matches!(self.outcome,StepDisposition::Confirmed|StepDisposition::ReadFailed){return Err("Original DAILY equipment terminal does not match its private producer path".into());}
            terminal.require_daily_step(step)?;
            let receipt=terminal.confirmed_daily_evidence(step)?;
            if receipt["confirmedItems"]!=1||receipt["productIncrement"]!=1||receipt["materialDebit"]!=3||receipt["materialQuantityDecreaseConfirmed"]!=true||receipt["outputItemIncrementConfirmed"]!=true{return Err("Original DAILY equipment item settlement is not independently confirmed".into());}
        }else{
            if self.prefix!=0{return Err("Original DAILY equipment prefix has no terminal".into());}
            let valid=match self.outcome{StepDisposition::AlreadySatisfied=>self.objective.already_ready(),StepDisposition::Deferred|StepDisposition::Preview=>self.objective.pending(),StepDisposition::ReadFailed=>self.objective.pending()||self.objective.already_ready(),_=>false};
            if !valid{return Err("Original DAILY equipment readonly result has no matching native objective".into());}
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn outcome(&self)->StepDisposition{self.outcome}
    pub(crate) fn remaining(&self)->u32{u32::from(matches!(self.outcome,StepDisposition::Deferred|StepDisposition::ReadFailed|StepDisposition::ExplicitRejection))}
    pub(crate) fn confirmed_prefix(&self)->u32{self.prefix}
    pub(super) fn preserve_known_failure(&mut self){self.outcome=StepDisposition::ReadFailed;}
}
impl Session{
    pub(crate) async fn run_daily_equipment_v8(&self,admission:ServerSelectedDailyAdmission,cancel:&CancellationToken)->Result<(Value,DailyEquipmentFacts),Error>{
        // Acquiring the write lease can span a heartbeat. Keep the original
        // scope and clock lineage, but validate against the current sequence.
        let current=self.observe_daily_preparation_clock(cancel).await?
            .continue_from(admission.initial()).map_err(Error::before)?;
        admission.check_session(self,&current).map_err(Error::before)?;
        let step=admission.daily_v8().cloned().ok_or_else(||Error::before(Cause::ScopeChanged))?;step.read_current(self.scope_nonce()).inspect_err(|e|eprintln!("装备日常检查 {e}")).map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled(){return Err(Error::before(Cause::Cancelled));}
        let(reply,receive)=oneshot::channel();tokio::select!{biased;_=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            sent=self.messages.send(Message::SelectedEquipmentDaily{admission:Box::new(admission),cancel:cancel.clone(),reply})=>sent.map_err(|_|Error::before(Cause::Disconnected))?,}
        let mut result=receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation))).inspect_err(|e|eprintln!("装备执行 {e:?}"))?;
        let mut native=result.daily.take().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        native.require_step(&step).map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        // A known durable prefix remains an original result even if the
        // service was stopped immediately after the Actor published it.
        if cancel.is_cancelled()||!self.is_connected(){native.outcome=StepDisposition::ReadFailed;}
        Ok((result.evidence,native))
    }
}
#[cfg(test)]
#[path="equipment_v8_observation_tests.rs"]
mod tests;
