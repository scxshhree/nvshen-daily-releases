use super::*;
impl Guard {
    pub(crate) fn hotel_date(folder: &Path, identity: &str) -> Result<Self, String> {
        crate::accounts::no_redirect(folder).map_err(|_| "Original date folder is redirected")?;
        if !folder.is_dir() {
            return Err("Original date folder is unavailable".into());
        }
        let lock = folder.join("unattended.lock");
        crate::accounts::no_redirect(&lock).map_err(|_| "Original date lock is redirected")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)
            .map_err(|_| "Original date lock is unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_| "Original caretaker owns the date flow")?;
        let path = folder.join("unattended.json");
        let before = stamp(&path)?;
        let projection = read(&path, identity)?;
        if before != stamp(&path)? {
            return Err("Original date caretaker changed".into());
        }
        let guard = Self {
            _file: file,
            folder: folder.into(),
            identity: identity.into(),
            projection,
            stamp: before,
        };
        guard.check_hotel_date(identity)?;
        Ok(guard)
    }
    pub(crate) fn check_hotel_date(&self, identity: &str) -> Result<(), String> {
        if self.identity != identity || self.stamp != stamp(&self.folder.join("unattended.json"))? {
            return Err("Original date caretaker identity/state changed".into());
        }
        if let Some(value) = &self.projection {
            check(value, identity, "date")?;
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "hotel_date_tests.rs"]
mod tests;
