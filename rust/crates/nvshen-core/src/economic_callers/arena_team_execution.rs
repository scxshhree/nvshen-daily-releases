//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn arena_team_original(
        &self,
    ) -> Result<crate::settings::arena_team::Original, String> {
        self.origin
            .arena_team
            .as_ref()
            .map(Clone::clone)
            .map_err(Clone::clone)
    }
    pub(crate) fn arena_team_options(
        &self,
        task: &str,
    ) -> Result<crate::arena_team::Options, String> {
        self.recheck_settings()?;
        let original = self.arena_team_original()?;
        original.current()?;
        let mut options = crate::arena_team::Options::parse(
            crate::arena_team::Task::parse(task)?,
            Some(&original.options()[task]),
        )?;
        if self.full_approval && matches!(task, "arenateam" | "arenamany") {
            options.dry = false;
        }
        if !self.full_approval && options.writes() && original.source().is_none() {
            return Err("请导入原始配置后使用合縱連橫 / 多人擂臺".into());
        }
        Ok(options)
    }
    pub(crate) fn arena_team_public_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        task: &str,
    ) -> Result<(), String> {
        self.arena_team_options(task)?;
        guard
            .require_original(account, channel, role)
            .map_err(|error| error.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|error| error.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        let original = self.arena_team_original()?;
        original.current()?;
        custody.check_current()
    }
}
