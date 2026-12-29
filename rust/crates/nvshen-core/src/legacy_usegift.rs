//! Child of original legacy_admission; usegift-specific projection of original shared lock.
use super::*;
use crate::settings::{recruit::LegacyCustody,usegift::Original};
pub(crate) struct UseGiftGuard {guard:Guard,custody:LegacyCustody}
impl UseGiftGuard {
    pub(crate) fn capture(original:&Original,identity:&str)->Result<Self,String> {
        let folder=original.source().ok_or("Original usegift source is unavailable")?;
        crate::accounts::no_redirect(folder).map_err(|_|"Original usegift legacy source changed")?;
        let path=folder.join("unattended.lock");
        crate::accounts::no_redirect(&path).map_err(|_|"Original usegift legacy lock redirected")?;
        let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&path)
            .map_err(|_|"Original usegift legacy lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_|"Original legacy caretaker owns usegift source")?;
        let custody=LegacyCustody::capture(folder,&file)?;
        let state=folder.join("unattended.json");let before=stamp(&state)?;
        let projection=read(&state,identity)?;
        if stamp(&state)?!=before {return Err("Original usegift legacy state changed".into());}
        let value=Self {guard:Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody};
        original.check_workspace_owner(&value.custody)?;
        value.current(identity)?;Ok(value)
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String> {
        self.custody.original()?;
        if self.guard.identity!=identity {return Err("Foreign original usegift legacy owner".into());}Ok(())
    }
    pub(crate) fn current(&self,identity:&str)->Result<(),String> {
        self.original(identity)?;self.custody.current()?;
        if self.guard.stamp!=stamp(&self.guard.folder.join("unattended.json"))? {return Err("Original usegift legacy state changed".into());}
        if let Some(value)=&self.guard.projection {check(value,identity,"usegift")?;}
        self.custody.current()
    }
}
