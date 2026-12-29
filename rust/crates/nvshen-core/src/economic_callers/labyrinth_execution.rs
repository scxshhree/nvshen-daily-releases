//! Saved original settings/account selection; no native gameplay authority.
use super::*;
impl ExecutionAdmission{
    pub(crate) fn labyrinth_original(&self)->Result<crate::settings::labyrinth::Original,String>{
        self.origin.labyrinth.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn labyrinth_options(&self)->Result<crate::labyrinth::Options,String>{
        self.recheck_settings()?;let original=self.labyrinth_original()?;original.current()?;
        let effective=self.exploration_effective_options("labyrinth",&original.configured_options()?)?;
        let options=crate::labyrinth::Options::parse(Some(&effective))?;
        if options.writes()&&original.source().is_none(){return Err("请导入原始配置后使用隕落迷宮".into());}Ok(options)
    }
    pub(crate) fn labyrinth_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        self.labyrinth_options()?;self.labyrinth_account_preflight(guard,account,channel,role)
    }
    pub(crate) fn labyrinth_account_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        self.recheck_settings()?;guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        self.labyrinth_original()?.current()?;custody.check_current()
    }
}
