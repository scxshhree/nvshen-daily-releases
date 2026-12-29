//! Public callers still select the original protected source and account owner.
use super::*;
use crate::{accounts::AccountGuard, login::gateway::Role, stonedun::StonedunOptions};

impl ExecutionAdmission {
    pub(crate) fn stonedun_options(&self) -> Result<StonedunOptions, String> {
        self.recheck_settings()?;
        let original = self.origin.stonedun.as_ref().map_err(Clone::clone)?;
        if !original.matches_context(self.revision.as_deref(), self.reward.legacy_source.as_deref()) {
            return Err("Original daily-dungeon settings owner changed".into());
        }
        original.recheck_current()?;
        if let Some(value)=self.complete_four_parameters("stonedun")?{return original.derived_options(&value);}
        Ok(original.options().clone())
    }

    pub(crate) fn stonedun_public_preflight(
        &self, guard: &AccountGuard, account: &str, channel: &str, role: &Role,
    ) -> Result<(), String> {
        let saved = self.stonedun_admission(guard, account, channel, role)?;
        let source = self.stonedun_source_context(&saved, guard)?;
        let journal = Journal::for_role(
            &source.journal_path(),
            source.identity(), role.rid, &role.server_id,
        ).map_err(|error| error.to_string())?;
        journal.preflight_original_stonedun(&source).map_err(|error| error.to_string())?;
        self.recheck_stonedun_admission(&saved, guard)
    }
}
