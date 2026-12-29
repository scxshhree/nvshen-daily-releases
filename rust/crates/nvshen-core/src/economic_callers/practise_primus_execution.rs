//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn practise_primus_original(&self)->Result<crate::settings::practise_primus::Original,String> {
        self.origin.practise_primus.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn practise_primus_options(&self,task:&str)->Result<crate::practise_primus::Options,String> {
        self.recheck_settings()?;let original=self.practise_primus_original()?;original.current()?;
        let mut options=crate::practise_primus::Options::parse(crate::practise_primus::Task::parse(task)?,Some(&original.options()[task]))?; if self.full_approval && task == "practise" { options.fight = true; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用試煉之塔 / 名人堂".into());}
        Ok(options)
    }
    pub(crate) fn practise_primus_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role,task:&str)->Result<(),String> {
        self.practise_primus_options(task)?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.practise_primus_original()?;original.current()?;
        custody.check_current()
    }
}
