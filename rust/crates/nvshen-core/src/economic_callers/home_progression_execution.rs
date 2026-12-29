//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn home_progression_original(
        &self,
    ) -> Result<crate::settings::home_progression::Original, String> {
        self.origin
            .home_progression
            .as_ref()
            .map(Clone::clone)
            .map_err(Clone::clone)
    }
    pub(crate) fn home_progression_options(
        &self,
        task: &str,
    ) -> Result<crate::home_progression::Options, String> {
        self.recheck_settings()?;
        let original = self.home_progression_original()?;
        original.current()?;
        let mut options =
            crate::home_progression::Options::for_task(task, original.options().get(task))?;
        if self.full_approval {
            match task {
                "homeworld" => options.visit = true,
                "halidom" => options.dry = false,
                _ => {}
            }
        }
        if !self.full_approval && options.writes() && original.source().is_none() {
            return Err("请导入原始配置后使用家園、徽章或閻浮寶樹".into());
        }
        Ok(options)
    }
    pub(crate) fn home_progression_public_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        task: &str,
    ) -> Result<(), String> {
        self.home_progression_options(task)?;
        guard
            .require_original(account, channel, role)
            .map_err(|error| error.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|error| error.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        let original = self.home_progression_original()?;
        original.current()?;
        custody.check_current()
    }
}
