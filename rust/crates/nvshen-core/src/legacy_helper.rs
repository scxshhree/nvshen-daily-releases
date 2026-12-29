//! Child of original legacy_admission; helper-specific projection of original shared lock.
use super::*;
use crate::settings::{helper::Original,recruit::LegacyCustody};
pub(crate) struct HelperGuard {guard:Guard,custody:LegacyCustody,options:crate::helper::Options}
impl HelperGuard {
    pub(crate) fn capture(original:&Original,identity:&str,options:&crate::helper::Options)->Result<Self,String> {
        let folder=original.source().ok_or("Original helper source is unavailable")?;
        crate::accounts::no_redirect(folder).map_err(|_|"Original helper legacy source changed")?;
        let path=folder.join("unattended.lock");
        crate::accounts::no_redirect(&path).map_err(|_|"Original helper legacy lock redirected")?;
        let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&path)
            .map_err(|_|"Original helper legacy lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_|"Original legacy caretaker owns helper source")?;
        let custody=LegacyCustody::capture(folder,&file)?;
        let state=folder.join("unattended.json");let before=stamp(&state)?;
        let projection=read(&state,identity)?;
        if stamp(&state)?!=before {return Err("Original helper legacy state changed".into());}
        let value=Self {guard:Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody,options:options.clone()};
        original.check_workspace_owner(&value.custody)?;
        value.current(identity)?;Ok(value)
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String> {
        self.custody.original()?;
        if self.guard.identity!=identity {return Err("Foreign original helper legacy owner".into());}Ok(())
    }
    pub(crate) fn current(&self,identity:&str)->Result<(),String> {
        self.original(identity)?;self.custody.current()?;
        if self.guard.stamp!=stamp(&self.guard.folder.join("unattended.json"))? {return Err("Original helper legacy state changed".into());}
        if let Some(value)=&self.guard.projection {
            check(value,identity,"helper")?;
            for (task,keys) in [
                ("friendenergy",&["fp_switch"][..]),("goldtouch",&["dj_1","dj_2","dj_3"][..]),
                ("tower",&["tower_sweep"][..]),("guildboss",&["guild_dun_sweep"][..]),("donate",&["guild_donate"][..]),
                ("stonedun",&["dungeon_sweep_1","dungeon_sweep_2","dungeon_sweep_3","dungeon_sweep_4","dungeon_sweep_5"][..]),
            ] {
                if keys.iter().any(|key|self.options.value(key).is_some_and(|value|value>0)) {check(value,identity,task)?;}
            }
        }
        self.custody.current()
    }
}
