//! Dedicated original ReadAdmission for a real already-started DAILY Step range.
use super::*;
use crate::care::runtime_store::daily190::DailyDispatchJoint;
impl ExecutionAdmission{
    pub(crate) fn preflight_dispatch_complete_daily_v8(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&Role,joint:Arc<DailyDispatchJoint>)->Result<PreparedRead,String>{
        let saved=self.saved_dispatch_complete_daily_v8(guard,account,channel,role,joint)?;
        let entry = saved.entry;
        let prepared=PreparedRead{owner:Arc::new(()),execution:self.clone(),account:account.into(),channel:channel.into(),
            role:role.clone(),entry,preflight_saved:saved,read_check:None,account_guard:Some(guard.clone())};
        prepared.check_new_work()?;Ok(prepared)
    }
}
impl PreparedRead{
    pub(crate) fn start_complete_daily_v8(&self)->Result<(),String>{
        self.check_new_work()?;
        if !matches!(self.entry, Entry::ManualDaily | Entry::CompleteDailyV8)||self.read_check.is_some()||self.preflight_saved.caretaker.is_some(){
            return Err("Complete DAILY dispatcher requires its original business selection".into());
        }
        let joint=self.preflight_saved.complete_daily_owner_v8().ok_or("Missing original complete DAILY dispatch Step range")?;
        joint.start_native_once()
    }
}
