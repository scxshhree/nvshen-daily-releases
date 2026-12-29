//! Original caretaker namespace; the per-role version1 receipt is separately held.
use super::*;
use crate::settings::{recruit::LegacyCustody,story_sweep::Original};
pub(crate) struct StoryGuard {guard:Guard,custody:LegacyCustody}
impl StoryGuard {
    pub(crate) fn capture(original:&Original,identity:&str)->Result<Self,String> {
        let folder=original.source().ok_or("Original story source is unavailable")?;
        crate::accounts::no_redirect(folder).map_err(|_|"Original story source redirected")?;
        let path=folder.join("unattended.lock");crate::accounts::no_redirect(&path).map_err(|_|"Original story caretaker lock redirected")?;
        let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&path).map_err(|_|"Original story caretaker lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_|"Original caretaker owns story sweep source")?;
        let custody=LegacyCustody::capture(folder,&file)?;let state=folder.join("unattended.json");let before=stamp(&state)?;
        let projection=read(&state,identity)?;if stamp(&state)?!=before{return Err("Original story caretaker changed".into());}
        let guard=Self {guard:Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody};
        original.check_workspace_owner(&guard.custody)?;
        guard.current(identity)?;Ok(guard)
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String> {
        self.custody.original()?;if self.guard.identity!=identity{return Err("Foreign original story caretaker owner".into());}Ok(())
    }
    pub(crate) fn current(&self,identity:&str)->Result<(),String> {
        self.original(identity)?;self.custody.current()?;
        if self.guard.stamp!=stamp(&self.guard.folder.join("unattended.json"))?{return Err("Original story caretaker changed".into());}
        if let Some(value)=&self.guard.projection{check(value,identity,"sweep")?;}self.custody.current()
    }
}
