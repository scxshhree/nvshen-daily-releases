//! A derived row belongs to one already-started complete DAILY step.
use super::*;
use serde_json::Value;
use crate::daily_complete::DailyStep;
impl ExecutionAdmission {
    pub(crate) fn bind_complete_four(&self,step:Arc<DailyStep>)->Result<Self,String>{
        if self.complete_four.is_some()||!crate::daily_four::KEYS.contains(&step.key()){return Err("Original DAILY native binding differs".into());}
        step.require_execution_origin(self)?;step.read_current(step.nonce())?;
        if !step.native_qualified()?{return Err("Original DAILY step has no native qualification".into());}
        let mut value=self.clone();value.complete_four=Some(step);value.complete_four_parameters(value.complete_four.as_ref().unwrap().key())?;Ok(value)
    }
    pub(crate) fn complete_four_step(&self)->Option<&Arc<DailyStep>>{self.complete_four.as_ref()}
    pub(crate) fn complete_four_parameters(&self,key:&str)->Result<Option<Value>,String>{
        let Some(step)=&self.complete_four else{return Ok(None);};
        if step.key()!=key{return Ok(None);}
        step.read_current(step.nonce())?;step.require_execution_origin(self)?;
        let original=self.daily_complete_original()?;original.current()?;
        if original.tasks().get(key).unwrap_or(&Value::Null)!=step.original_parameters()?{return Err("Original DAILY task row changed".into());}
        Ok(Some(step.parameters()?.clone()))
    }
}
