//! Child of original legacy_admission; heaven-specific projection of original shared lock.
use super::*;
use crate::settings::{heaven::Original,recruit::LegacyCustody};
pub(crate) struct HeavenGuard {guard:Guard,custody:LegacyCustody}
impl HeavenGuard {
    pub(crate) fn capture(original:&Original,identity:&str)->Result<Self,String> {
        let folder=original.source().ok_or("Original Heaven source missing")?;
        crate::accounts::no_redirect(folder).map_err(|_|"Original heaven legacy source changed")?;
        let path=folder.join("unattended.lock");
        crate::accounts::no_redirect(&path).map_err(|_|"Original heaven legacy lock redirected")?;
        let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&path)
            .map_err(|_|"Original heaven legacy lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_|"Original legacy caretaker owns heaven source")?;
        let custody=LegacyCustody::capture(folder,&file)?;
        let state=folder.join("unattended.json");let before=stamp(&state)?;
        let projection=read(&state,identity)?;
        if stamp(&state)?!=before {return Err("Original heaven legacy state changed".into());}
        let value=Self {guard:Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody};
        original.check_workspace_owner(&value.custody)?;
        value.current(identity)?;Ok(value)
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String> {
        self.custody.original()?;
        if self.guard.identity!=identity {return Err("Foreign original heaven legacy owner".into());}Ok(())
    }
    pub(crate) fn current(&self,identity:&str)->Result<(),String> {
        self.original(identity)?;self.custody.current()?;
        if self.guard.stamp!=stamp(&self.guard.folder.join("unattended.json"))? {return Err("Original heaven legacy state changed".into());}
        if let Some(value)=&self.guard.projection {check(value,identity,"heaven")?;check(value,identity,"heavenruins")?;}
        self.custody.current()
    }
}
