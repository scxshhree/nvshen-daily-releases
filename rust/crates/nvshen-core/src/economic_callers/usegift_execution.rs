//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn usegift_original(&self)->Result<crate::settings::usegift::Original,String> {
        self.origin.usegift.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn usegift_options(&self)->Result<crate::usegift::Options,String> {
        self.recheck_settings()?;let original=self.usegift_original()?;original.current()?;
        let mut options=crate::usegift::Options::parse(Some(original.options()))?; if self.full_approval { options.dry = false; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请先建立本机工作区或接入旧版资料，再使用自選禮包".into());}
        Ok(options)
    }
    pub(crate) fn usegift_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.usegift_options()?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.usegift_original()?;original.current()?;
        custody.check_current()
    }
}
