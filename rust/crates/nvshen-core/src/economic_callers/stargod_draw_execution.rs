//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn stargod_draw_original(&self)->Result<crate::settings::stargod_draw::Original,String> {
        self.origin.stargod_draw.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn stargod_draw_options(&self,task:&str)->Result<crate::stargod_draw::Options,String> {
        self.recheck_settings()?;let original=self.stargod_draw_original()?;original.current()?;
        let mut options=crate::stargod_draw::Options::parse(task,original.options().get(task))?; if self.full_approval && matches!(task, "stargodup" | "wish") { options.dry = false; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用星神殿 / 模因祈願".into());}
        Ok(options)
    }
    pub(crate) fn stargod_draw_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role,task:&str)->Result<(),String> {
        self.stargod_draw_options(task)?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.stargod_draw_original()?;original.current()?;
        custody.check_current()
    }
}

impl ExecutionAdmission {pub(crate) fn stargod_draw_policy(&self,identity:&str)->Result<crate::spending::Policy,String>{self.guildboss_policy(identity)}}
