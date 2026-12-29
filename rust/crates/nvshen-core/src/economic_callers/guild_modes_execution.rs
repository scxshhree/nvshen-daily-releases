//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn guild_modes_original(
        &self,
    ) -> Result<crate::settings::guild_modes::Original, String> {
        let original=self.origin.guild_modes.as_ref().map(Clone::clone).map_err(Clone::clone)?;
        if self.pvp_mode==Some("guildwar"){original.with_pvp(self.festivalclaim_original()?)}else{Ok(original)}
    }
    pub(crate) fn guild_modes_options(
        &self,
        task: &str,
    ) -> Result<crate::guild_modes::Options, String> {
        self.recheck_settings()?;
        let original = self.guild_modes_original()?;
        original.current()?;
        let mut options = crate::guild_modes::Options::for_task(task, original.options().get(task))?;
        if self.full_approval && task == "guildwar" {
            options.fight = true;
        }
        if !self.full_approval && options.writes() && original.source().is_none() {
            return Err("请导入原始配置后使用公會副本或公會戰".into());
        }
        Ok(options)
    }
    pub(crate) fn guild_modes_public_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        task: &str,
    ) -> Result<(), String> {
        self.guild_modes_options(task)?;
        guard
            .require_original(account, channel, role)
            .map_err(|error| error.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|error| error.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        let original = self.guild_modes_original()?;
        original.current()?;
        custody.check_current()
    }
}
