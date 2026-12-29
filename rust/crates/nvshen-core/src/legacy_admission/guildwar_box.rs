//! Read the original caretaker lock and both aliases in place.
use super::*;

impl Guard {
    pub(crate) fn guildwar_box(folder: &Path, identity: &str) -> Result<Self, String> {
        crate::accounts::no_redirect(folder).map_err(|_| "Original guild folder is redirected")?;
        if !folder.is_dir() {
            return Err("Original guild folder is unavailable".into());
        }
        let lock = folder.join("unattended.lock");
        crate::accounts::no_redirect(&lock).map_err(|_| "Original guild lock is redirected")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)
            .map_err(|_| "Original guild lock is unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_| "Original caretaker owns this guild task")?;
        let path = folder.join("unattended.json");
        let before = stamp(&path)?;
        let projection = read(&path, identity)?;
        if before != stamp(&path)? {
            return Err("Original guild caretaker changed".into());
        }
        let guard = Self {
            _file: file,
            folder: folder.into(),
            identity: identity.into(),
            projection,
            stamp: before,
        };
        guard.check_guildwar_box(identity)?;
        Ok(guard)
    }

    pub(crate) fn check_guildwar_box(&self, identity: &str) -> Result<(), String> {
        if self.identity != identity || self.stamp != stamp(&self.folder.join("unattended.json"))? {
            return Err("Original guild caretaker identity/state changed".into());
        }
        if let Some(value) = &self.projection {
            check(value, identity, "guildbox")?;
            check(value, identity, "guildwar")?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "guildwar_box_tests.rs"]
mod tests;
