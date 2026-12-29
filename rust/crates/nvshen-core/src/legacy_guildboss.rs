//! Share the original caretaker lock and retain the exact old paid receipt.
use super::*;
use crate::settings::{
    guildboss::{Original, PaidReceipt},
    recruit::LegacyCustody,
};
pub(crate) struct GuildGuard {
    guard: Guard,
    custody: LegacyCustody,
    paid: PaidReceipt,
}
impl GuildGuard {
    pub(crate) fn capture(
        original: &Original,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<Self, String> {
        let folder = original.source().ok_or("Original guildboss source missing")?;
        crate::accounts::no_redirect(folder).map_err(|_| "Original guildboss source redirected")?;
        let path = folder.join("unattended.lock");
        crate::accounts::no_redirect(&path).map_err(|_| "Original guildboss lock redirected")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(!original.is_local_workspace())
            .truncate(false)
            .open(&path)
            .map_err(|_| "Original guildboss shared lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_| "Original caretaker owns guildboss source")?;
        let custody = LegacyCustody::capture(folder, &file)?;
        original.check_workspace_owner(&custody)?;
        let state = folder.join("unattended.json");
        let before = stamp(&state)?;
        let projection = read(&state, identity)?;
        if stamp(&state)? != before {
            return Err("Original guildboss caretaker state changed".into());
        }
        let paid = PaidReceipt::capture(folder, rid, server)?;
        let value = Self {
            guard: Guard {
                _file: file,
                folder: folder.into(),
                identity: identity.into(),
                projection,
                stamp: before,
            },
            custody,
            paid,
        };
        value.current(identity)?;
        Ok(value)
    }
    pub(crate) fn blocks_day(&self,day:i64) -> bool {
        self.paid.blocks_day(day)
    }
    pub(crate) fn original(&self, identity: &str) -> Result<(), String> {
        self.custody.original()?;
        if self.guard.identity != identity {
            return Err("Foreign original guildboss legacy owner".into());
        }
        Ok(())
    }
    pub(crate) fn current(&self, identity: &str) -> Result<(), String> {
        self.original(identity)?;
        self.custody.current()?;
        self.paid.current()?;
        if self.guard.stamp != stamp(&self.guard.folder.join("unattended.json"))? {
            return Err("Original guildboss caretaker state changed".into());
        }
        if let Some(v) = &self.guard.projection {
            check(v, identity, "guildboss")?;
        }
        self.custody.current()
    }
}
