//! Saved original settings/account selection; no native gameplay authority.
use super::*;
impl ExecutionAdmission{
    pub(crate) fn interstellar_original(&self)->Result<crate::settings::interstellar::Original,String>{
        self.origin.interstellar.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn interstellar_options(&self)->Result<crate::interstellar::Options,String>{
        self.recheck_settings()?;let original=self.interstellar_original()?;original.current()?;
        let effective=self.exploration_effective_options("interstellar",original.options())?;
        let options=crate::interstellar::Options::parse(Some(&effective))?;
        if options.writes()&&original.source().is_none(){return Err("请导入原始配置后使用星際開拓".into());}Ok(options)
    }
    pub(crate) fn interstellar_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        self.interstellar_options()?;guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        self.interstellar_original()?.current()?;custody.check_current()
    }
}
