//! Public authority derives only from the original saved rows and selected account.
use super::*;
use crate::login::service::activity_entries_binding::{Binding, Scope};
impl ExecutionAdmission {
    pub(crate) fn activity_entry_original(&self) -> Result<crate::settings::festivalclaim::Original, String> {
        self.recheck_settings()?;
        if let Some(local) = self.origin.cycle_groups.as_ref().ok().map(|group| group.base())
            .filter(|original| original.is_local_workspace())
        {
            local.current()?;
            return Ok(local.clone());
        }
        self.festivalclaim_original()
    }

    pub(crate) fn activity_entry_binding(&self,key:&str)->Result<Binding,String>{
        self.recheck_settings()?;
        let scope = self.activity_claim_selection.as_ref()
            .map_or(Scope::Saved, |selection| match selection.manual_tier() {
                Some((tier, level)) => Scope::ConfirmedTier(tier, level),
                None => Scope::Confirmed(selection.bids()),
            });
        let mut binding = Binding::capture(self.activity_entry_original()?, key, scope)?;
        if self.full_approval && key == "actclaim" && self.activity_claim_selection.is_none() {
            binding.clear_dry_for_full_approval();
        }
        Ok(binding)
    }
    pub(crate) fn activity_claim_preview_binding(&self, bids: Option<Vec<u32>>, tier: Option<crate::festivalclaim::ManualActivityTier>) -> Result<Binding,String> {
        self.recheck_settings()?;
        let scope = match tier {
            Some(tier) if bids.as_deref() == Some(&[tier.bid]) => Scope::PreviewTier(tier),
            Some(_) => return Err("只允许单独预览本活动的选中档位".into()),
            None => Scope::Preview(bids),
        };
        Binding::capture(self.activity_entry_original()?, "actclaim", scope)
    }
    pub(crate) fn activity_entry_public_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,key:&str)->Result<(),String>{
        let entry=self.activity_entry_binding(key)?;
        self.activity_entry_preflight_bound(guard,account,channel,role,&entry)
    }
    pub(crate) fn activity_entry_preflight_bound(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,entry:&Binding)->Result<(),String>{
        self.recheck_settings()?;
        let original = self.activity_entry_original()?;
        if !entry.original_is(&original) || (!self.full_approval && entry.options().writes() && original.source().is_none()) {
            return Err("独立活动的原任务来源缺失或已变化".into());
        }
        guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;entry.current()?;custody.check_current()
    }
    pub(crate) fn for_activity_claim_selection(mut self, selection:crate::login::service::activity_claim_preview::Selection)->Result<Self,String>{
        self.activity_claim_selection=Some(selection);
        self.activity_entry_binding("actclaim")?;
        Ok(self)
    }
    pub(crate) fn activity_claim_selection(&self)->Option<&crate::login::service::activity_claim_preview::Selection> {
        self.activity_claim_selection.as_ref()
    }
}
