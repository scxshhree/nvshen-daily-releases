//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn crossarena_original(&self)->Result<crate::settings::crossarena::Original,String> {
        self.origin.crossarena.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn crossarena_options(&self)->Result<crate::crossarena::Options,String> {
        self.recheck_settings()?;let original=self.crossarena_original()?;original.current()?;
        let options=crate::crossarena::Options::parse(Some(original.options()))?;
        if options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用跨服竞技".into());}
        Ok(options)
    }
    pub(crate) fn crossarena_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.crossarena_options()?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.crossarena_original()?;original.current()?;
        custody.check_current()
    }
}
