//! Same original shared lock and full caretaker file, scoped to one V8 step.
use super::*;
use crate::settings::daily_complete::{DailyFence,Original};
pub(crate) struct DailyGuard{guard:Guard,custody:DailyFence,key:Option<String>}
impl DailyGuard{
    pub(crate) fn capture(original:&Original,identity:&str,key:&str)->Result<Self,String>{
        if key!="$finalizer"&&!crate::daily_complete::profile::KEYS.contains(&key){return Err("Foreign DAILY legacy step".into());}
        Self::capture_for(original,identity,Some(key))
    }
    fn capture_for(original:&Original,identity:&str,key:Option<&str>)->Result<Self,String>{
        let folder=original.source().ok_or("Original DAILY source missing")?;
        crate::accounts::no_redirect(folder).map_err(|e|e.to_string())?;let lock=folder.join("unattended.lock");crate::accounts::no_redirect(&lock).map_err(|e|e.to_string())?;
        let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(lock).map_err(|_|"Original DAILY legacy lock unavailable")?;FileExt::try_lock_shared(&file).map_err(|_|"Original legacy caretaker still owns this source")?;
        let custody=DailyFence::capture(original,&file)?;let state=folder.join("unattended.json");let before=stamp(&state)?;
        let runtime=original.reward_journal_path().with_file_name("caretaker.protected");
        let (projection,applied)=read_reconciled(&state,identity,Some(&runtime))?;
        if before!=stamp(&state)?{return Err("Original DAILY caretaker changed during admission".into());}
        let value=Self{guard:Guard{_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before.with_applied(applied)},custody,key:key.map(str::to_owned)};value.current(identity)?;Ok(value)
    }
    pub(crate) fn capture_manual(original:&Original,identity:&str)->Result<Self,String>{
        Self::capture_for(original,identity,None)
    }
    pub(crate) fn manual_fences(&self,identity:&str)->Result<(std::collections::BTreeMap<String,String>,bool),String>{
        if self.key.is_some(){return Err("Expected original manual DAILY fence".into());}
        self.current(identity)?;
        let mut excluded=std::collections::BTreeMap::new();
        for &key in crate::daily_complete::profile::KEYS{
            if let Err(reason)=self.check_step(identity,key){excluded.insert(key.to_owned(),reason);}
        }
        let finalization_blocked=self.check_step(identity,"$finalizer").is_err();
        self.current(identity)?;
        Ok((excluded,finalization_blocked))
    }
    pub(crate) fn original(&self,identity:&str)->Result<(),String>{if self.guard.identity!=identity{return Err("Foreign DAILY legacy identity".into());}self.custody.original()}
    pub(crate) fn current(&self,identity:&str)->Result<(),String>{
        self.original(identity)?;self.custody.current()?;self.guard.stamp.recheck_applied()?;
        if let Some(key)=&self.key{self.check_step(identity,key)?;}
        self.custody.current()
    }
    pub(crate) fn check_tower_economic(&self, identity: &str) -> Result<(), String> {
        self.guard.check_economic(identity, EconomicTask::TowerFirstBuy)
    }
    fn check_step(&self,identity:&str,key:&str)->Result<(),String>{
        if let Some(original)=&self.guard.projection{
            let mut scope=original.clone();let task=if key=="$finalizer"{"actdaily"}else{key};
            if key!="$finalizer"{if let Some(row)=scope.get_mut("roles").and_then(|v|v.get_mut(identity)).and_then(Value::as_object_mut){
                if let Some(blocked)=row.get("daily_finalization_blocked"){if !blocked.is_boolean(){return Err("Original finalization fence malformed".into());}}
                // Python DAILY deliberately permits independent steps while the
                // historical finalizer remains blocked. Original bytes stay held.
                row.remove("daily_finalization_blocked");
            }}check(&scope,identity,task)?;
        }Ok(())
    }
}
