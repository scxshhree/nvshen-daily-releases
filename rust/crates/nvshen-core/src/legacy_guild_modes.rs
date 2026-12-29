//! Child of original legacy_admission; guild_modes-specific projection of original shared lock.
use super::*;
use crate::settings::recruit::LegacyCustody;
pub(crate) struct GuildModesGuard {
    guard: Guard,
    custody: LegacyCustody,
    task: crate::guild_modes::Task,
}
impl GuildModesGuard {
    pub(crate) fn capture(
        folder: &Path,
        identity: &str,
        task: crate::guild_modes::Task,
        create_lock: bool,
    ) -> Result<Self, String> {
        crate::accounts::no_redirect(folder)
            .map_err(|_| "Original guild_modes legacy source changed")?;
        let path = folder.join("unattended.lock");
        crate::accounts::no_redirect(&path)
            .map_err(|_| "Original guild_modes legacy lock redirected")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(create_lock)
            .truncate(false)
            .open(&path)
            .map_err(|_| "Original guild_modes legacy lock unavailable")?;
        FileExt::try_lock_shared(&file)
            .map_err(|_| "Original legacy caretaker owns guild_modes source")?;
        let custody = LegacyCustody::capture(folder, &file)?;
        let state = folder.join("unattended.json");
        let before = stamp(&state)?;
        let projection = read(&state, identity)?;
        if stamp(&state)? != before {
            return Err("Original guild_modes legacy state changed".into());
        }
        let value = Self {
            guard: Guard {
                _file: file,
                folder: folder.into(),
                identity: identity.into(),
                projection,
                stamp: before,
            },
            custody,
            task,
        };
        value.current(identity)?;
        Ok(value)
    }
    pub(crate) fn original(&self, identity: &str) -> Result<(), String> {
        self.custody.original()?;
        if self.guard.identity != identity {
            return Err("Foreign original guild_modes legacy owner".into());
        }
        Ok(())
    }
    pub(crate) fn current(&self, identity: &str) -> Result<(), String> {
        self.original(identity)?;
        self.custody.current()?;
        if self.guard.stamp != stamp(&self.guard.folder.join("unattended.json"))? {
            return Err("Original guild_modes legacy state changed".into());
        }
        if let Some(value) = &self.guard.projection {
            for task in match self.task {
                crate::guild_modes::Task::GuildRace => ["guildrace", "guildboss"],
                crate::guild_modes::Task::GuildWar => ["guildwar", "guildbox"],
            } {
                check(value, identity, task)?;
            }
        }
        self.custody.current()
    }
}
