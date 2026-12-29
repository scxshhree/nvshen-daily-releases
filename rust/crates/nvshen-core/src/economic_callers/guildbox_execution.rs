//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn guildbox_original(&self)->Result<crate::settings::guildbox::Original,String> {
        self.origin.guildbox.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn guildbox_options(&self)->Result<crate::guildbox::Options,String> {
        self.recheck_settings()?;let original=self.guildbox_original()?;original.current()?;
        let mut options=crate::guildbox::Options::parse(Some(original.options()))?; if self.full_approval { options.add_buff = true; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用公會寶箱".into());}
        Ok(options)
    }
    pub(crate) fn guildbox_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.guildbox_options()?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.guildbox_original()?;original.current()?;
        custody.check_current()
    }
}
