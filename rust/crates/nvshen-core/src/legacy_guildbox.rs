//! Child of original legacy_admission; guildbox-specific projection of original shared lock.
use super::*;
use crate::settings::recruit::LegacyCustody;
pub(crate) struct GuildboxGuard {guard:Guard,custody:LegacyCustody,root:crate::settings::guildbox::PaidRoot,paid:crate::settings::guildboss::PaidReceipt}
impl GuildboxGuard {
    pub(crate) fn capture(original:&crate::settings::guildbox::Original,identity:&str,rid:u32,server:&str)->Result<Self,String> {
        let folder=original.source().ok_or("Original guildbox source missing")?;
        original.current()?;
        crate::accounts::no_redirect(folder).map_err(|_|"Original guildbox legacy source changed")?;
        let path=folder.join("unattended.lock");
        crate::accounts::no_redirect(&path).map_err(|_|"Original guildbox legacy lock redirected")?;
        let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&path)
            .map_err(|_|"Original guildbox legacy lock unavailable")?;
        FileExt::try_lock_shared(&file).map_err(|_|"Original legacy caretaker owns guildbox source")?;
        let custody=LegacyCustody::capture(folder,&file)?;
        original.check_workspace_owner(&custody)?;
        let state=folder.join("unattended.json");let before=stamp(&state)?;
        let projection=read(&state,identity)?;
        if stamp(&state)?!=before {return Err("Original guildbox legacy state changed".into());}
        let root=crate::settings::guildbox::PaidRoot::capture(folder)?;let paid=crate::settings::guildboss::PaidReceipt::capture(folder,rid,server)?;
        let value=Self {root,paid,guard:Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody};
        value.current(identity)?;Ok(value)
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String> {
        self.custody.original()?;
        if self.guard.identity!=identity {return Err("Foreign original guildbox legacy owner".into());}Ok(())
    }
    pub(crate) fn current(&self,identity:&str)->Result<(),String> {
        self.original(identity)?;self.custody.current()?;
        if self.guard.stamp!=stamp(&self.guard.folder.join("unattended.json"))? {return Err("Original guildbox legacy state changed".into());}
        self.root.current()?;self.paid.current()?;if self.paid.pending() {return Err("原公会副本消费记录待核实，未继续".into());}
        if let Some(value)=&self.guard.projection {for task in ["guildbox","guildwar","dispatch","guildboss"] {check(value,identity,task)?;}}
        self.custody.current()
    }
}
