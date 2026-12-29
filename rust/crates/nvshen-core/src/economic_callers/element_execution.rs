//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn element_original(&self)->Result<crate::settings::element::Original,String> {
        self.origin.element.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn element_options(&self)->Result<crate::element::Options,String> {
        self.recheck_settings()?;let original=self.element_original()?;original.current()?;
        let mut options=crate::element::Options::parse(Some(original.options()))?; if self.full_approval { options.sweep = true; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用陣營秘境".into());}
        Ok(options)
    }
    pub(crate) fn element_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.element_options()?;
        self.element_account_source_preflight(guard,account,channel,role)
    }
    pub(crate) fn element_complete_options(&self)->Result<crate::element::Options,String>{
        self.recheck_settings()?;let original=self.element_original()?;original.current()?;crate::element::Options::complete_daily(original.options())
    }
    pub(crate) fn element_daily_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        let original=self.element_original()?;if step.key()!="element"||step.original_parameters()?!=original.options(){return Err("Original Element DAILY preflight row differs".into());}
        step.original_for(guard,account,channel,role)?;step.read_current(step.nonce())?;let options=crate::element::Options::replay(original.options(),Some(step.parameters()?))?;
        if options.writes()&&original.source().is_none(){return Err("Original Element DAILY source missing".into());}
        self.element_account_source_preflight(guard,account,channel,role)
    }
    fn element_account_source_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.element_original()?;original.current()?;
        custody.check_current()
    }
}
