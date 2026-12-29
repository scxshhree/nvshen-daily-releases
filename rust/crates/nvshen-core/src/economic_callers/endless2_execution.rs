//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub fn for_daily_dungeon_lobby(mut self) -> Self {
        self.daily_dungeon_lobby = true;
        self
    }

    pub(crate) fn endless2_is_lobby(&self) -> bool {
        self.daily_dungeon_lobby
    }

    pub(crate) fn endless2_original(&self)->Result<crate::settings::endless2::Original,String> {
        self.origin.endless2.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn endless2_options(&self)->Result<crate::endless2::Options,String> {
        if self.scheduler_dispatch.is_some() && self.endless2_is_lobby() {
            return Err("无尽试炼定时预约与副本大厅冲突".into());
        }
        self.recheck_settings()?;let original=self.endless2_original()?;original.current()?;
        let options=if self.scheduler_dispatch.is_some() || self.endless2_is_lobby() {crate::endless2::Options::complete_daily(original.options())?}
            else{crate::endless2::Options::parse(Some(original.options()))?};
        if options.writes()&&original.source().is_none() {return Err("请先创建本机工作区或接入旧设置，再使用無盡試煉".into());}
        Ok(options)
    }
    pub(crate) fn endless2_schedule_evidence(&self,guard:&crate::accounts::AccountGuard,role:&crate::login::gateway::Role)
        ->Result<Option<serde_json::Value>,String>{
        let Some(job)=&self.scheduler_dispatch else{return Ok(None);};
        let id=guard.saved_id().map_err(|e|e.to_string())?;
        if !job.targets.iter().any(|t|t.account_id==id&&t.rid==role.rid&&t.server_id==role.server_id){return Err("无尽试炼角色不在原定时预约内".into());}
        Ok(Some(serde_json::json!({"scheduleId":job.id,"attempt":job.attempt,"accountId":id,"rid":role.rid,"server":role.server_id})))
    }
    pub(crate) fn endless2_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.endless2_options()?;
        self.endless2_schedule_evidence(guard,role)?;
        self.endless2_account_source_preflight(guard,account,channel,role)
    }
    pub(crate) fn endless2_complete_options(&self)->Result<crate::endless2::Options,String>{
        self.recheck_settings()?;let original=self.endless2_original()?;original.current()?;crate::endless2::Options::complete_daily(original.options())
    }
    pub(crate) fn endless2_daily_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if self.endless2_is_lobby(){return Err("无尽试炼托管步骤与副本大厅冲突".into());}
        if !step.native_qualified()?{return Err("Original endless2 DAILY producer is not qualified".into());}let original=self.endless2_original()?;if step.key()!="endless2"||step.original_parameters()?!=original.options(){return Err("Original Endless DAILY preflight row differs".into());}
        step.original_for(guard,account,channel,role)?;step.read_current(step.nonce())?;let options=crate::endless2::Options::replay(original.options(),Some(step.parameters()?))?;
        if options.writes()&&original.source().is_none(){return Err("Original Endless DAILY source missing".into());}
        self.endless2_account_source_preflight(guard,account,channel,role)
    }
    fn endless2_account_source_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.endless2_original()?;original.current()?;
        custody.check_current()
    }
}
