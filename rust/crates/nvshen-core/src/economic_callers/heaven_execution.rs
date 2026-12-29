//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn heaven_original(&self)->Result<crate::settings::heaven::Original,String> {
        self.origin.heaven.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn heaven_options(&self)->Result<crate::heaven::Options,String> {
        self.recheck_settings()?;let original=self.heaven_original()?;original.current()?;
        let mut options=crate::heaven::Options::parse(Some(original.options()))?; if self.full_approval { options.sweep = true; options.dry = false; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用天界副本".into());}
        Ok(options)
    }
    pub(crate) fn heaven_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.heaven_options()?;
        self.heaven_account_source_preflight(guard,account,channel,role)
    }
    pub(crate) fn heaven_complete_options(&self)->Result<crate::heaven::Options,String>{
        self.recheck_settings()?;let original=self.heaven_original()?;original.current()?;crate::heaven::Options::complete_daily(original.options())
    }
    pub(crate) fn heaven_daily_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        let original=self.heaven_original()?;if step.key()!="heaven"||step.original_parameters()?!=original.options(){return Err("Original Heaven DAILY preflight row differs".into());}
        step.original_for(guard,account,channel,role)?;step.read_current(step.nonce())?;let options=crate::heaven::Options::replay(original.options(),Some(step.parameters()?))?;
        if options.writes()&&original.source().is_none(){return Err("Original Heaven DAILY source missing".into());}
        self.heaven_account_source_preflight(guard,account,channel,role)
    }
    fn heaven_account_source_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.heaven_original()?;original.current()?;
        custody.check_current()
    }
}

impl ExecutionAdmission{
 pub(crate) fn heaven_original_for(&self,route:crate::heaven::Route)->Result<crate::settings::heaven::Original,String>{let original=match route{crate::heaven::Route::Heaven=>self.heaven_original()?,crate::heaven::Route::Ruins=>self.origin.heavenruins.as_ref().map(Clone::clone).map_err(Clone::clone)?};if original.route()!=route{return Err("Original Heaven route changed".into());}Ok(original)}
 pub(crate) fn heaven_options_for(&self,route:crate::heaven::Route)->Result<crate::heaven::Options,String>{self.recheck_settings()?;let original=self.heaven_original_for(route)?;original.current()?;let mut options=crate::heaven::Options::parse_for_route(Some(original.options()),route)?;if self.full_approval{options.sweep=true;options.dry=false;}if !self.full_approval&&options.writes()&&original.source().is_none(){return Err("Original ruins mutation source missing".into());}Ok(options)}
 pub(crate) fn heavenruins_options(&self)->Result<crate::heaven::Options,String>{self.heaven_options_for(crate::heaven::Route::Ruins)}
 pub(crate) fn heaven_route_preflight(&self,route:crate::heaven::Route,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{self.heaven_options_for(route)?;guard.require_original(account,channel,role).map_err(|e|e.to_string())?;let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;self.heaven_original_for(route)?.current()?;custody.check_current()}
 pub(crate) fn heavenruins_public_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{self.heaven_route_preflight(crate::heaven::Route::Ruins,guard,account,channel,role)}
}
