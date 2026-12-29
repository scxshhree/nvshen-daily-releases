//! A concrete original PassPermit after its durable native close.
use super::*;
pub(crate) struct DailyPassTerminalV8{step:std::sync::Arc<crate::daily_complete::DailyStep>,permit:PassPermit}
impl PassPermit{
    pub(crate) fn confirmed_daily_prefix_v8(&self,step:&crate::daily_complete::DailyStep)->Result<usize,String>{
        self.target.admission().require_daily_step_v8(step)?;step.read_original(step.nonce())?;self.progress.validate(self.target.stored())?;
        self.journal.checked_paths().map_err(|e|e.to_string())?;let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e|e.to_string())?;db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e|e.to_string())?;
        let row=rows(&db,&self.journal.identity,Some(&role_key(self.target.stored()).map_err(|e|e.to_string())?)).map_err(|e|e.to_string())?.into_iter().find(|row|row.id==self.id).ok_or("Original DAILY battlepass committed prefix missing")?;
        if row.target_raw!=self.target_raw||row.progress_raw!=self.progress_raw{return Err("Original DAILY battlepass committed prefix bytes changed".into());}
        self.journal.checked_paths().map_err(|e|e.to_string())?;Ok(self.progress.confirmed_claims(self.target.stored()))
    }
    pub(crate) fn retain_daily_terminal_v8(self,step:std::sync::Arc<crate::daily_complete::DailyStep>)->Result<DailyPassTerminalV8,Error>{
        let value=DailyPassTerminalV8{step,permit:self};value.require_step(&value.step).map_err(|_|Error::Changed)?;Ok(value)
    }
}
impl DailyPassTerminalV8{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||!self.permit.clean||self.permit.progress.pending()||self.permit.progress.awaiting_native_close||self.permit.progress.native_close.is_none(){return Err("Original DAILY battlepass receipt has not durably closed".into());}
        self.permit.target.admission().require_daily_step_v8(step)?;step.read_original(step.nonce())?;
        self.permit.progress.validate(self.permit.target.stored())?;self.permit.journal.checked_paths().map_err(|e|e.to_string())?;
        let db=Connection::open_with_flags(&self.permit.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e|e.to_string())?;db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e|e.to_string())?;
        let row=rows(&db,&self.permit.journal.identity,Some(&role_key(self.permit.target.stored()).map_err(|e|e.to_string())?)).map_err(|e|e.to_string())?.into_iter().find(|row|row.id==self.permit.id).ok_or("Original DAILY battlepass receipt missing")?;
        if row.target_raw!=self.permit.target_raw||row.progress_raw!=self.permit.progress_raw{return Err("Original DAILY battlepass committed receipt bytes changed".into());}
        self.permit.journal.checked_paths().map_err(|e|e.to_string())
    }
    pub(crate) fn confirmed_claims(&self)->usize{self.permit.progress.confirmed_claims(self.permit.target.stored())}
}
