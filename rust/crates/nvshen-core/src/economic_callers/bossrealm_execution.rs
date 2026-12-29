//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub fn saved_bossrealm_start_blocked(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:crate::login::Channel,binding:&crate::accounts::Binding)->Result<bool,String>{
        let role=crate::login::gateway::Role{rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
        self.bossrealm_public_preflight(guard,account,channel.id(),&role)?;
        let identity=crate::spending::identity(account,channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
        let original=self.bossrealm_original()?;
        let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
        let blocked=journal.bossrealm_start_blocked_with_approval(self.full_approval).map_err(|e|e.to_string())?;
        guard.recheck().map_err(|e|e.to_string())?;original.current()?;
        Ok(blocked)
    }
    pub(crate) fn bossrealm_original(&self)->Result<crate::settings::bossrealm::Original,String> {
        self.origin.bossrealm.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn bossrealm_options(&self)->Result<crate::bossrealm::Options,String> {
        self.recheck_settings()?;let original=self.bossrealm_original()?;original.current()?;
        let options=crate::bossrealm::Options::parse(original.options())?;
        if options.writes()&&original.source().is_none() {return Err("请先创建本机工作区或接入旧设置，再使用BOSS秘境".into());}
        Ok(options)
    }
    pub(crate) fn bossrealm_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.bossrealm_options()?;
        self.bossrealm_account_preflight(guard,account,channel,role)
    }
    pub(crate) fn bossrealm_complete_options(&self)->Result<crate::bossrealm::Options,String>{self.recheck_settings()?;let original=self.bossrealm_original()?;original.current()?;crate::bossrealm::Options::complete_daily(original.options())}
    pub(crate) fn bossrealm_daily_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,step:&crate::daily_complete::DailyStep)->Result<(),String>{self.recheck_settings()?;let original=self.bossrealm_original()?;original.current()?;if !step.native_qualified()?||step.key()!="bossrealm"||step.original_parameters()?!=original.options(){return Err("Original Bossrealm DAILY row differs".into());}step.original_for(guard,account,channel,role)?;step.read_current(step.nonce())?;let options=crate::bossrealm::Options::replay(original.options(),Some(step.parameters()?))?;if options.writes()&&original.source().is_none(){return Err("Original Bossrealm DAILY source missing".into());}self.bossrealm_account_preflight(guard,account,channel,role)}
    fn bossrealm_account_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.bossrealm_original()?;original.current()?;
        custody.check_current()
    }
}
