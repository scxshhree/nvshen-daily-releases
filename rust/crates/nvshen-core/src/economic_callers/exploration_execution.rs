//! In-memory caretaker overrides retain the same original settings/account custody.
use super::*;
use crate::care::runtime_store::exploration::ExplorationRole;

impl ExecutionAdmission {
    pub(crate) fn exploration_source_lease_current(&self) -> Result<(), String> {
        if let Some(lease)=&self.source_initialization {lease.current()?;}
        Ok(())
    }
    pub(crate) fn exploration_preflight(&self, plan: &crate::care::planner::Plan, guard: &crate::accounts::AccountGuard,
        account: &str, channel: &str, role: &crate::login::gateway::Role) -> Result<(), String> {
        self.recheck_settings()?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id).map_err(|error| error.to_string())?;
        match plan.exploration_kind()? {
            "goldtouch"=>{let original=self.daily_complete_original()?;original.current()?;if original.source().is_none(){return Err("Scheduled point-gold needs original imported source".into());}},
            "gem" => {let original=self.gemrealm_original()?;original.current()?;let effective=plan.exploration_options(&identity,&original.options()["gemrealm"])?;crate::gemrealm::Options::parse(crate::gemrealm::Task::Gem,Some(&effective))?;if original.source().is_none(){return Err("请导入原始配置后使用宝石托管".into());}}
            "interstellar" => {
                let original = self.interstellar_original()?; original.current()?;
                let effective = plan.exploration_options(&identity, original.options())?;
                crate::interstellar::Options::parse(Some(&effective))?;
                if original.source().is_none() { return Err("请导入原始配置后使用星際開拓托管".into()); }
            }
            "labyrinth" => {
                let original = self.labyrinth_original()?; original.current()?;
                let effective = plan.exploration_options(&identity, &original.configured_options()?)?;
                crate::labyrinth::Options::parse(Some(&effective))?;
                if original.source().is_none() { return Err("请导入原始配置后使用隕落迷宮托管".into()); }
            }
            _ => return Err("未知探索托管模块".into()),
        }
        guard.require_original(account, channel, role).map_err(|error| error.to_string())?;
        let custody = guard.recruit_source_custody(account, channel, role).map_err(|error| error.to_string())?;
        custody.check_current()?; guard.recheck().map_err(|error| error.to_string())?; self.recheck_settings()?;
        custody.check_current()
    }
    pub(crate) fn with_exploration(&self, owner: Arc<ExplorationRole>) -> Result<Self, String> {
        if self.exploration_owner.is_some() { return Err("原探索准入已绑定".into()); }
        owner.require_execution(self)?; self.recheck_settings()?;
        let mut bound = self.clone(); bound.exploration_owner = Some(owner); Ok(bound)
    }
    pub(crate) fn caretaker_exploration(&self, kind: &str) -> Result<Option<&Arc<ExplorationRole>>, String> {
        if let Some(owner) = &self.exploration_owner {
            owner.require_execution(self)?;
            if owner.kind()? != kind { return Err("原探索准入属于其他模块".into()); }
        }
        Ok(self.exploration_owner.as_ref())
    }
    pub(crate) fn exploration_effective_options(&self, kind: &str, original: &serde_json::Value) -> Result<serde_json::Value, String> {
        match self.caretaker_exploration(kind)? { Some(owner) => owner.options(kind, original), None => Ok(original.clone()) }
    }
    pub(crate) fn exploration_same_origin(&self, other: &Self) -> Result<(), String> {
        if !Arc::ptr_eq(&self.origin, &other.origin) || self.revision != other.revision {
            return Err("探索设置不属于原托管调用".into());
        }
        Ok(())
    }
    pub(crate) fn exploration_profile(&self, profile: &serde_json::Value) -> Result<(), String> {
        self.recheck_settings()?;
        let current = self.origin.store.snapshot()?;
        if current.revision != self.revision || current.care != *profile { return Err("原探索托管设置已变化".into()); }
        Ok(())
    }
}
