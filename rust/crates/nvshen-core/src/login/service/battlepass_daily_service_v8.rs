//! Same original Context admission and private native/historical result types.
use super::*;
use std::sync::Arc;
use crate::daily_complete::{DailyStep,StepDisposition};
pub(crate) enum DailyBattlepassNativeV8{Executed(crate::transport::DailyBattlepassFactsV8),Historical(crate::legacy_admission::battlepass::HistoricalPassFenceV8)}
impl DailyBattlepassNativeV8{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{match self{Self::Executed(value)=>value.require_step(step),Self::Historical(value)=>value.require_step(step)}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match self{Self::Executed(value)=>value.recheck_original(),Self::Historical(value)=>value.recheck_original()}}
    pub(crate) fn recorded_at(&self)->i64{match self{Self::Executed(value)=>value.recorded_at(),Self::Historical(value)=>value.recorded_at()}}
    pub(crate) fn outcome(&self)->StepDisposition{match self{Self::Executed(value)=>value.outcome(),Self::Historical(_)=>StepDisposition::HistoricalFence}}
    pub(crate) fn remaining(&self)->u32{match self{Self::Executed(value)=>value.remaining(),Self::Historical(_)=>0}}
    pub(crate) fn tail_may_continue(&self)->bool{match self{Self::Executed(value)=>value.tail_may_continue(),Self::Historical(_)=>true}}
}
pub(crate) struct DailyBattlepassTaskV8{pub(crate) summary:ResultSummary,pub(crate) native:Result<DailyBattlepassNativeV8,String>}
impl LoginService{
    fn battlepass_complete_context_v8(&self,operation:&Operation,task:&TaskContext<'_>,step:&DailyStep)->Result<(),String>{
        self.active(operation)?;step.require_execution_origin(task.original)?;step.read_current(task.session.scope_nonce())?;
        if !task.session.is_connected(){return Err("Original DAILY battlepass Session ended".into());}crate::login::legacy_process::ensure_absent()
    }
    pub(in crate::login::service) async fn run_battlepass_complete_task_v8(&self,operation:&Operation,task:TaskContext<'_>,step:Arc<DailyStep>)->Result<DailyBattlepassTaskV8,String>{
        self.battlepass_complete_context_v8(operation,&task,&step)?;
        let original=task.original.daily_complete_original()?;original.current()?;
        let raw=step.original_parameters()?;let options=crate::battlepass::Options::complete_daily(if raw.is_null(){None}else{Some(raw)})?;
        if !options.preview()&&options.queries().iter().any(|query|matches!(*query,29331|29620)){
            if let Some(fence)=crate::legacy_admission::battlepass::HistoricalPassFenceV8::capture(step.clone(),original.source().ok_or("Original DAILY battlepass source missing")?)?{
                let summary=fence.summary();return Ok(DailyBattlepassTaskV8{summary,native:Ok(DailyBattlepassNativeV8::Historical(fence))});
            }
        }
        let codec=Codec::bundled().map_err(|e|e.to_string())?;let packet=task.session.latest_role().await.ok_or("Original DAILY battlepass native role missing")?;
        self.battlepass_complete_context_v8(operation,&task,&step)?;let role=native_role(codec,&packet,task.expected)?;
        let clock=task.session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
        self.battlepass_complete_context_v8(operation,&task,&step)?;let at=clock.server_time_for(task.session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
        let scope=RunScope::from_native(task.session,&role,at,&clock)?;
        let admitted=task.original.battlepass_run_complete_v8(task.account,task.channel,&role,task.session,&scope,&clock,Entry::Canonical,step.clone())?;
        self.battlepass_complete_context_v8(operation,&task,&step)?;
        let run=task.session.run_battlepass_complete_v8(admitted,&operation.cancel).await?;
        Ok(DailyBattlepassTaskV8{summary:run.summary,native:run.native.map(DailyBattlepassNativeV8::Executed)})
    }
}
