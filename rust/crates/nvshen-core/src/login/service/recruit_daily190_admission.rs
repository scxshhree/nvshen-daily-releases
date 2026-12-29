//! Bind the original DAILY runtime owner to the already-created read admission.
use super::*;
use crate::care::runtime_store::daily190::DailyRole190;
impl ReadAdmission {
    pub(crate) fn bind_daily190(mut self,owner:Arc<DailyRole190>)->Result<Self,String> {
        if !self.daily()||self.0.daily190.is_some() {return Err("Original DAILY admission already bound or wrong purpose".into());}
        owner.original_for(&self.0.execution,&self.0.account,self.account(),self.channel(),self.role())?;
        owner.read_current(self.0.nonce)?;
        let manual_options=owner.manual_recruit_options()?;
        let admission=Arc::get_mut(&mut self.0).ok_or("Original recruit admission already shared before DAILY binding")?;
        admission.manual_daily_options=manual_options;
        admission.daily190=Some(owner);
        self.recheck()?;Ok(self)
    }
    pub(crate) fn daily_owner190(&self)->Option<&Arc<DailyRole190>> {self.0.daily190.as_ref()}
    pub(crate) fn check_daily_clock190(&self,server_now:i64)->Result<(),Cause> {
        if let Some(owner)=&self.0.daily190 {owner.check_native_time190(server_now).map_err(|_|Cause::ScopeChanged)?;}
        Ok(())
    }
}
