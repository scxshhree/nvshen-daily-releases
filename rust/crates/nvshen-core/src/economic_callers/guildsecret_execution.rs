//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn guildsecret_original(&self)->Result<crate::settings::guildsecret::Original,String> {
        self.origin.guildsecret.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn guildsecret_options(&self)->Result<crate::guildsecret::Options,String> {
        self.recheck_settings()?;let original=self.guildsecret_original()?;original.current()?;
        let mut options=crate::guildsecret::Options::parse(original.options())?;
        if let Some(confirmed)=self.guildsecret_manual_open {
            if !self.guildsecret_single_run() || guildsecret_open_quote(&original,&options)?!=Some(confirmed) {
                return Err("公会秘境共享活跃确认已失效，未执行开启".into());
            }
        } else {
            options=original.without_workspace_open(options);
            if self.daily_dungeon_lobby {
                options.start=false;
            }
        }
        if self.full_approval { options.start = true; options.challenge = true; }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请先创建本机工作区或接入旧设置，再使用公會秘境".into());}
        Ok(options)
    }
    pub(crate) fn guildsecret_open_confirmation(&self)->Option<(u32,u32)> { self.guildsecret_manual_open }
    fn guildsecret_single_run(&self)->bool {
        !self.daily_dungeon_lobby && self.scheduler_dispatch.is_none() && self.complete_four.is_none()
            && self.manual_daily_batch_journals.is_none()
    }
    pub(crate) fn guildsecret_foreground_quote(&self)->Result<Option<(u32,u32)>,String> {
        self.recheck_settings()?;
        let original=self.guildsecret_original()?;
        original.current()?;
        guildsecret_open_quote(&original,&crate::guildsecret::Options::parse(original.options())?)
    }
    /// The host calls this only after consuming its scoped, one-use confirmation.
    pub fn for_confirmed_guildsecret_open(mut self,boss:u32,vitality:u32)->Result<Self,String> {
        if self.guildsecret_manual_open.is_some() || !self.guildsecret_single_run()
            || self.guildsecret_foreground_quote()?!=Some((boss,vitality)) {
            return Err("公会秘境共享活跃确认已失效，未执行开启".into());
        }
        self.guildsecret_manual_open=Some((boss,vitality));
        Ok(self)
    }
    pub(crate) fn guildsecret_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.guildsecret_options()?;
        self.guildsecret_account_preflight(guard,account,channel,role)
    }
    pub(crate) fn guildsecret_complete_options(&self)->Result<crate::guildsecret::Options,String>{
        self.recheck_settings()?;let original=self.guildsecret_original()?;original.current()?;
        let options=crate::guildsecret::Options::complete_daily(original.options())?;
        Ok(original.without_workspace_open(options))
    }
    pub(crate) fn guildsecret_daily_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,step:&crate::daily_complete::DailyStep)->Result<(),String>{self.recheck_settings()?;let original=self.guildsecret_original()?;original.current()?;if !step.native_qualified()?||step.key()!="guildsecret"||step.original_parameters()?!=original.options(){return Err("Original Guildsecret DAILY row differs".into());}step.original_for(guard,account,channel,role)?;step.read_current(step.nonce())?;let options=original.without_workspace_open(crate::guildsecret::Options::replay(original.options(),Some(step.parameters()?))?);if options.writes()&&original.source().is_none(){return Err("Original Guildsecret DAILY source missing".into());}self.guildsecret_account_preflight(guard,account,channel,role)}
    fn guildsecret_account_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.guildsecret_original()?;original.current()?;
        custody.check_current()
    }
}

fn guildsecret_open_quote(original:&crate::settings::guildsecret::Original,options:&crate::guildsecret::Options)->Result<Option<(u32,u32)>,String> {
    if !original.is_local_workspace() || !options.start || options.dry { return Ok(None); }
    if !options.allow_guild_spend || options.boss==0 {
        return Err("请先保存公会秘境的领主和共享活跃消费授权".into());
    }
    let boss=crate::guildsecret::Rules::bundled()?.bosses.get(&options.boss.to_string()).ok_or("公会秘境领主无效")?;
    Ok(Some((options.boss,boss.active_cost)))
}
