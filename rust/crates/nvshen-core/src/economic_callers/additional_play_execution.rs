//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn additional_play_original(
        &self,
    ) -> Result<crate::settings::additional_play::Original, String> {
        self.origin
            .additional_play
            .as_ref()
            .map(Clone::clone)
            .map_err(Clone::clone)
    }
    pub(crate) fn additional_play_options(
        &self,
        task: &str,
    ) -> Result<crate::additional_play::Options, String> {
        self.recheck_settings()?;
        let original = self.additional_play_original()?;
        original.current()?;
        let mut options = crate::additional_play::Options::parse(
            crate::additional_play::Task::parse(task)?,
            Some(&original.options()[task]),
        )?;
        if self.full_approval && task == "totem" {
            options.dry = false;
        }
        if !self.full_approval && options.writes() && original.source().is_none() {
            return Err("请导入原始配置后使用多玩法合集 / 假面舞會 / 萬靈圖譜".into());
        }
        Ok(options)
    }
    pub(crate) fn additional_play_public_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        task: &str,
    ) -> Result<(), String> {
        self.additional_play_options(task)?;
        guard
            .require_original(account, channel, role)
            .map_err(|error| error.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|error| error.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        let original = self.additional_play_original()?;
        original.current()?;
        custody.check_current()
    }
}
