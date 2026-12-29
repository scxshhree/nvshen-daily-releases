//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn elitematch_original(&self)->Result<crate::settings::elitematch::Original,String> {
        let original=self.origin.elitematch.as_ref().map(Clone::clone).map_err(Clone::clone)?;
        if self.pvp_mode==Some("elitematch"){original.with_pvp(self.festivalclaim_original()?)}else{Ok(original)}
    }
    pub(crate) fn elitematch_options(&self)->Result<crate::elitematch::Options,String> {
        self.recheck_settings()?;let original=self.elitematch_original()?;original.current()?;
        let options=crate::elitematch::Options::parse(Some(original.options()))?;
        if options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用序列段位".into());}
        Ok(options)
    }
    pub(crate) fn elitematch_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.elitematch_options()?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.elitematch_original()?;original.current()?;
        custody.check_current()
    }
}
