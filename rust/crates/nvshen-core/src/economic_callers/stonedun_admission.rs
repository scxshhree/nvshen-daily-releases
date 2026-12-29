//! Reuse the initial ExecutionAdmission owner; do not recapture settings at task selection.
use super::*;
use crate::{
    accounts::AccountGuard,
    login::gateway::Role,
    settings::stonedun::Admission as StonedunAdmission,
};

impl ExecutionAdmission {
    pub(crate) fn stonedun_admission(
        &self,
        guard: &AccountGuard,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<StonedunAdmission, String> {
        self.stonedun_admission_inner(guard,account,channel,role,None)
    }

    pub(crate) fn stonedun_readback_admission(
        &self,guard:&AccountGuard,account:&str,channel:&str,role:&Role,day:i64,
    )->Result<StonedunAdmission,String>{
        if day<=0 || !self.full_approval() || self.complete_four_step().is_some() {
            return Err("副本复核缺少当前日常授权或服务日".into());
        }
        self.stonedun_admission_inner(guard,account,channel,role,Some(day))
    }

    fn stonedun_admission_inner(
        &self,guard:&AccountGuard,account:&str,channel:&str,role:&Role,readback_day:Option<i64>,
    )->Result<StonedunAdmission,String>{
        self.recheck_settings()?;
        let original = self.origin.stonedun.as_ref().map_err(|error| error.clone())?;
        if !original.matches_context(self.revision.as_deref(), self.reward.legacy_source.as_deref()) {
            return Err("Stonedun settings belong to another original execution owner".into());
        }
        let day=self.complete_four_step().filter(|step|step.key()=="stonedun" && self.full_approval()).map(|step|step.day()).transpose()?;
        let admission = original.bind_for_day(guard, account, channel, role, day.or(readback_day))?;let admission=if self.actchain_rewards_only(){admission.narrow_actchain_rewards(self.actchain_parent().ok_or_else(crate::actchain::bad)?.clone())?}else{admission};
        let admission=if let Some(step)=self.complete_four_step().filter(|step|step.key()=="stonedun"){admission.complete_daily(step.clone())?}else{admission};
        self.recheck_stonedun_admission(&admission, guard)?;
        Ok(admission)
    }

    pub(crate) fn recheck_stonedun_admission(
        &self,
        admission: &StonedunAdmission,
        guard: &AccountGuard,
    ) -> Result<(), String> {
        let original = self.origin.stonedun.as_ref().map_err(|error| error.clone())?;
        if !admission.original_is(original) || !admission.account_is(guard)
            || !original.matches_context(self.revision.as_deref(), self.reward.legacy_source.as_deref())
        {
            return Err("Stonedun account/settings admission was replaced".into());
        }
        // The same typed owner checks the exact protected file and all source fences.
        admission.recheck_current()
    }

    /// Original known-result custody only; never reload current source after an accepted write.
    pub(crate) fn check_stonedun_result_owner(
        &self,
        admission: &StonedunAdmission,
        guard: &AccountGuard,
    ) -> Result<(), String> {
        let original = self.origin.stonedun.as_ref().map_err(|error| error.clone())?;
        if !admission.original_is(original) || !admission.account_is(guard)
            || !original.matches_context(self.revision.as_deref(), self.reward.legacy_source.as_deref())
        {
            return Err("Known stonedun result belongs to another original owner".into());
        }
        admission.check_result_custody()
    }
}
