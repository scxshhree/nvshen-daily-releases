//! Original saved-account story task; no reward-only or DAILY entry.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn story_sweep_original(&self)->Result<crate::settings::story_sweep::Original,String> {
        self.origin.story_sweep.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn story_sweep_options(&self)->Result<crate::story_sweep::Options,String> {
        self.recheck_settings()?;let original=self.story_sweep_original()?;original.current()?;
        let mut options=crate::story_sweep::Options::parse(Some(original.options()))?; if self.full_approval { options.dry = false; }
        if !self.full_approval && options.writes()&&original.source().is_none(){return Err("请先创建本机工作区或接入旧设置，再执行副本掃蕩".into());}Ok(options)
    }
    pub(crate) fn story_sweep_public_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.story_sweep_options()?;guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;
        self.story_sweep_original()?.current()?;custody.check_current()
    }
}
