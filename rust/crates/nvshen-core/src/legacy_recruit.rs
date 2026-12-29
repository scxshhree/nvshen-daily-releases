//! Child of original legacy_admission, reusing its bounded projection and OS lock.
use super::*;
use crate::settings::recruit::{LegacyCustody,Original};

pub(crate) struct RecruitGuard(Guard,LegacyCustody);
impl RecruitGuard {
    pub(crate) fn acquire_bound(original:&Original,identity:&str)->Result<Option<Self>,String> {
        original.recheck_current()?;
        original.source().map(|folder|Self::acquire_for(folder,identity,Some(original))).transpose()
    }
    #[cfg(all(test,windows))]
    fn acquire(folder:&Path,identity:&str)->Result<Self,String> {
        Self::acquire_for(folder,identity,None)
    }
    fn acquire_for(folder:&Path,identity:&str,original:Option<&Original>)->Result<Self,String> {
        crate::accounts::no_redirect(folder).map_err(|_|"Original recruit source path changed")?;
        if !folder.is_dir() {return Err("Original recruit source folder missing".into());}
        let lockpath=folder.join("unattended.lock");
        crate::accounts::no_redirect(&lockpath).map_err(|_|"Original caretaker lock path changed")?;
        let local=original.filter(|original|original.is_local_workspace());
        let file=OpenOptions::new().read(true).write(true).create(local.is_none()).truncate(false)
            .open(&lockpath).map_err(|_|"Original caretaker lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_|"Legacy caretaker still owns the original source")?;
        let custody=LegacyCustody::capture(folder,&file)?;
        if let Some(original)=local {original.check_workspace_owner(&custody)?;}
        let state=folder.join("unattended.json");let before=stamp(&state)?;
        let projection=read(&state,identity)?;
        if before!=stamp(&state)? {return Err("Original caretaker state changed".into());}
        let guard=Self(Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody);
        guard.current(identity)?;Ok(guard)
    }
    pub(crate) fn current(&self,identity:&str)->Result<(),String> {
        self.1.current()?;
        if self.0.identity!=identity || self.0.stamp!=stamp(&self.0.folder.join("unattended.json"))? {
            return Err("Original recruit caretaker fence changed".into());
        }
        if let Some(value)=&self.0.projection {check(value,identity,"recruit")?;}
        self.1.current()
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String> {
        self.1.original()?;
        if self.0.identity!=identity {return Err("Foreign original recruit caretaker owner".into());}
        Ok(())
    }
}

#[cfg(all(test,windows))]
#[path="legacy_recruit_tests.rs"]
mod tests;
