//! Child of ExecutionAdmission: retained original arena source, no late capture.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn arena_completion_policy(&self,identity:&str)->Result<crate::spending::Policy,String> {
        self.recheck_settings()?;let snapshot=self.origin.store.snapshot()?;
        if snapshot.revision!=self.revision {return Err("Original arena budget revision changed".into());}
        let profile=crate::care::for_identity(&snapshot.care,identity)?;
        let policy:crate::spending::Policy=serde_json::from_value(profile["spending"].clone())
            .map_err(|_|"Original arena spending policy invalid")?;
        policy.validate().map_err(|error|error.to_string())?;self.recheck_settings()?;Ok(policy)
    }
    pub(crate) fn arena235_original(&self)->Result<crate::settings::arena235::Original,String> {
        let original=self.origin.arena235.as_ref().map(Clone::clone).map_err(Clone::clone)?;
        if self.pvp_mode==Some("arena"){original.with_pvp(self.festivalclaim_original()?)}else{Ok(original)}
    }
    pub(crate) fn arena315_options(&self)->Result<ArenaOptions315,String> {
        self.recheck_settings()?;
        let original=self.arena235_original()?;original.current()?;
        ArenaOptions315::parse(original.options())
    }
    pub(crate) fn arena315_daily_options(&self)->Result<ArenaOptions315,String> {
        self.recheck_settings()?;
        let original=self.arena235_original()?;original.current()?;
        let goals=crate::arena235_domain::execution::ExecutionGoals235::daily(original.options())?;
        ArenaOptions315::parse(goals.effective())
    }
    pub(crate) fn arena315_same_origin(&self,other:&Self)->Result<(),String> {
        if !self.arena235_original()?.same(&other.arena235_original()?)
            ||self.revision!=other.revision||self.reward.legacy_source!=other.reward.legacy_source {
            return Err("Arena result belongs to another original execution".into());
        }
        Ok(())
    }
    pub(crate) fn arena315_caretaker_profile(&self,profile:&serde_json::Value)->Result<(),String> {
        self.recheck_settings()?;
        let saved=self.origin.store.snapshot()?;
        if saved.revision!=self.revision||&saved.care!=profile {
            return Err("DAILY reservation profile differs from original protected settings".into());
        }
        Ok(())
    }
    pub(crate) fn arena315_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<(),String> {
        self.arena315_options()?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        self.arena235_original()?.current()?;custody.check_current()
    }
}

pub(crate) struct ArenaOptions315 {preview:bool,non_consuming:bool}
impl ArenaOptions315 {
    pub(crate) fn parse(value:&serde_json::Value)->Result<Self,String> {
        let object=value.as_object().ok_or("Original arena options must be an object")?;
        let flag=|key:&str,default:bool|object.get(key).map_or(Ok(default),|value|
            value.as_bool().ok_or("Original arena switch must be boolean"));
        let count=|key:&str,default:u64,maximum:u64|object.get(key).map_or(Ok(default),|value|
            value.as_u64().filter(|value|*value<=maximum).ok_or("Original arena limit is invalid"));
        let preview=flag("dry_run",false)?;
        for (key,default) in [("is_auto",true),("daily_only",true),("daily_five",false)] {flag(key,default)?;}
        let times=count("times",3,10)?;let maximum=count("max_fights",6,12)?;
        crate::arena235_domain::completion::buy_limit(value)?;
        let wins=if object.contains_key("target_wins")||flag("daily_five",false)? {
            Some(count("target_wins",5,12)?)
        }else{None};
        let fights=if wins.is_none() {count("target_fights",times,12)?}else{times};
        if object.get("pick").is_some_and(|value|!matches!(value.as_str(),Some("weakest"|"first"|"highest"))) {
            return Err("Original arena target strategy is invalid".into());
        }
        Ok(Self {preview,non_consuming:preview||maximum==0||wins==Some(0)||wins.is_none()&&fights==0})
    }
    pub(crate) fn preview(&self)->bool {self.preview}
    pub(crate) fn non_consuming(&self)->bool {self.non_consuming}
}
