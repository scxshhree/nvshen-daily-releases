//! Child of ExecutionAdmission; preferences captured before any invocation.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn guildboss_same_origin(&self, other: &Self) -> Result<(), String> {
        if !self
            .guildboss_original()?
            .same(&other.guildboss_original()?)
            || self.revision != other.revision
            || self.reward.legacy_source != other.reward.legacy_source
        {
            return Err("Foreign original guildboss execution".into());
        }
        Ok(())
    }
    pub(crate) fn guildboss_caretaker_profile(
        &self,
        profile: &serde_json::Value,
    ) -> Result<(), String> {
        self.recheck_settings()?;
        let saved = self.origin.store.snapshot()?;
        if saved.revision != self.revision || &saved.care != profile {
            return Err("Guildboss DAILY profile differs from original protected settings".into());
        }
        Ok(())
    }
    pub(crate) fn guildboss_daily_options(&self) -> Result<crate::guildboss::Options, String> {
        self.recheck_settings()?;
        let original = self.guildboss_original()?;
        original.current()?;
        crate::guildboss::Options::daily(original.options())
    }
    pub(crate) fn guildboss_daily_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
    ) -> Result<(), String> {
        self.guildboss_daily_options()?;
        guard
            .require_original(account, channel, role)
            .map_err(|e| e.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|e| e.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|e| e.to_string())?;
        self.guildboss_original()?.current()?;
        custody.check_current()
    }
    pub(crate) fn guildboss_original(
        &self,
    ) -> Result<crate::settings::guildboss::Original, String> {
        self.origin
            .guildboss
            .as_ref()
            .map(Clone::clone)
            .map_err(Clone::clone)
    }
    pub(crate) fn guildboss_options(&self) -> Result<crate::guildboss::Options, String> {
        self.recheck_settings()?;
        let original = self.guildboss_original()?;
        original.current()?;
        crate::guildboss::Options::parse(original.options())
    }
    pub(crate) fn guildboss_policy(
        &self,
        identity: &str,
    ) -> Result<crate::spending::Policy, String> {
        self.recheck_settings()?;
        let saved = self.origin.store.snapshot()?;
        if saved.revision != self.revision {
            return Err("Original guildboss budget revision changed".into());
        }
        let profile = crate::care::for_identity(&saved.care, identity)?;
        let policy: crate::spending::Policy =
            serde_json::from_value(profile["spending"].clone())
                .map_err(|_| "Original guildboss spending policy invalid")?;
        policy.validate().map_err(|e| e.to_string())?;
        self.recheck_settings()?;
        Ok(policy)
    }
    pub(crate) fn guildboss_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
    ) -> Result<(), String> {
        self.guildboss_options()?;
        guard
            .require_original(account, channel, role)
            .map_err(|e| e.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|e| e.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|e| e.to_string())?;
        self.guildboss_original()?.current()?;
        custody.check_current()
    }
}
