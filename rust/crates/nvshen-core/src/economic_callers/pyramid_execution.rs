//! Original settings for first-free Pyramid, with separate public and DAILY admission.
use super::*;
impl ExecutionAdmission {
    fn retained_pyramid(&self)->Result<crate::settings::pyramid::Original,String> {
        self.origin.pyramid.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn pyramid_original(&self)->Result<crate::settings::pyramid::Original,String> {
        let original=self.retained_pyramid()?;
        if original.is_local_workspace(){return Err("Original pyramid source/settings changed".into());}
        Ok(original)
    }
    pub(crate) fn pyramid_daily_original(&self,step:&crate::daily_complete::DailyStep)->Result<crate::settings::pyramid::Original,String>{
        step.require_execution_origin(self)?;
        let original=self.retained_pyramid()?;
        if step.key()!="actclaim"||!step.native_qualified()?
            ||step.original_parameters()?!=original.options()||crate::pyramid::daily_options(original.options())?!=*step.parameters()?{
            return Err("Original Pyramid DAILY step or settings differ".into());
        }
        Ok(original)
    }
    pub(crate) fn pyramid_options(&self)->Result<crate::pyramid::Options,String> {
        self.recheck_settings()?;let original=self.pyramid_original()?;original.current()?;
        let options=crate::pyramid::Options::parse(Some(original.options()))?;
        if options.writes()&&original.source().is_none(){return Err("请导入原始配置后执行首次免费祈願".into());}Ok(options)
    }
    pub(crate) fn pyramid_complete_options(&self)->Result<crate::pyramid::Options,String>{
        self.recheck_settings()?;let original=self.retained_pyramid()?;original.current()?;
        crate::pyramid::Options::parse(Some(&crate::pyramid::daily_options(original.options())?))
    }
    pub(crate) fn pyramid_daily_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        self.recheck_settings()?;let original=self.pyramid_daily_original(step)?;original.current()?;
        step.original_for(guard,account,channel,role)?;step.read_current(step.nonce())?;
        let options=crate::pyramid::Options::parse(Some(step.parameters()?))?;
        if options.writes()&&original.source().is_none(){return Err("Original Pyramid DAILY source missing".into());}
        guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;original.current()?;custody.check_current()
    }
    pub(crate) fn pyramid_public_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.pyramid_options()?;guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;
        self.pyramid_original()?.current()?;custody.check_current()
    }
}
