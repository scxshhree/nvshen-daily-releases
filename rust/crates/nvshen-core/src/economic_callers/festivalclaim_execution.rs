//! Original complete rows belong to one saved-account composite invocation.
use super::*;
impl ExecutionAdmission{
    pub(crate) fn festivalclaim_aggregate_original(&self)->Result<crate::settings::festivalclaim::Original,String>{
        self.origin.festivalclaim.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn festivalclaim_original(&self)->Result<crate::settings::festivalclaim::Original,String>{
        let original=self.festivalclaim_aggregate_original()?;
        if original.is_local_workspace(){return Err("Original festivalclaim source/account settings changed".into());}
        Ok(original)
    }
    pub(crate) fn festivalclaim_options(&self)->Result<crate::festivalclaim::Options,String>{
        self.recheck_settings()?;let original=self.festivalclaim_aggregate_original()?;original.current()?;
        let options=crate::festivalclaim::Options::from_source(&original.evidence())?;
        if options.saved()!=original.options()||options.original_tasks()!=original.tasks(){return Err("原活动总领奖完整参数行变化".into());}
        if options.writes()&&original.source().is_none(){return Err("活動總領獎需要原始导入来源".into());}Ok(options)
    }
    pub(crate) fn festivalclaim_public_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        self.festivalclaim_options()?;guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;self.festivalclaim_aggregate_original()?.current()?;custody.check_current()
    }
}
