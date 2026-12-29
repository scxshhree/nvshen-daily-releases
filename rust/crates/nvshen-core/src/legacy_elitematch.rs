//! Child of original legacy_admission; elite-specific projection of original shared lock.
use super::*;
use crate::settings::recruit::LegacyCustody;
pub(crate) struct ElitematchLegacy {
    guard: Guard,
    custody: LegacyCustody,
    
}
impl ElitematchLegacy {
    pub(crate) fn capture(
        folder: &Path,
        identity: &str,
        
    ) -> Result<Self, String> {
        crate::accounts::no_redirect(folder).map_err(|_| "Original elite legacy source changed")?;
        let path = folder.join("unattended.lock");
        crate::accounts::no_redirect(&path).map_err(|_| "Original elite legacy lock redirected")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|_| "Original elite legacy lock unavailable")?;
        FileExt::try_lock_shared(&file)
            .map_err(|_| "Original legacy caretaker owns elite source")?;
        let custody = LegacyCustody::capture(folder, &file)?;
        let state = folder.join("unattended.json");
        let before = stamp(&state)?;
        let projection = read(&state, identity)?;
        if stamp(&state)? != before {
            return Err("Original elite legacy state changed".into());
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
                    };
        value.current(identity)?;
        Ok(value)
    }
    pub(crate) fn original(&self, identity: &str) -> Result<(), String> {
        self.custody.original()?;
        if self.guard.identity != identity {
            return Err("Foreign original elite legacy owner".into());
        }
        Ok(())
    }
    pub(crate) fn current(&self, identity: &str) -> Result<(), String> {
        self.original(identity)?;
        self.custody.current()?;
        if self.guard.stamp != stamp(&self.guard.folder.join("unattended.json"))? {
            return Err("Original elite legacy state changed".into());
        }
        if let Some(value) = &self.guard.projection {
            check(value, identity, "elitematch")?;
        }
        self.custody.current()
    }
}
