//! Dedicated original labyrinth reader; generic legacy Projection omits it.
//! This preserves original bytes and can never mark an old exploration done.
use super::*;
use super::source_files::{Directory,SourceFile};
use fs2::FileExt;
use std::collections::BTreeSet;

fn failed()->String{"旧隕落迷宮记录待核实或来源已变化，未查询或重发".into()}
fn checked<T>(result:std::result::Result<T,impl std::fmt::Display>)->Result<T>{result.map_err(|_|failed())}
pub(crate) struct LegacyOrigin{
    directory:Directory,record:Option<SourceFile>,aliases:BTreeSet<String>,
    lock:File,custody:crate::settings::recruit::LegacyCustody,
}
fn validate(value:&Value,aliases:&BTreeSet<String>)->Result<()>{
    if value["schema"]!=1||!value["enabled"].is_boolean(){return Err(failed());}
    let roles=value["roles"].as_object().ok_or_else(failed)?;
    for(identity,row)in roles{
        if identity.len()!=64||!identity.bytes().all(|byte|byte.is_ascii_hexdigit())||!row.is_object(){return Err(failed());}
        for field in["daily_state","labyrinth_state"]{
            if let Some(state)=row.get(field){
                let state=state.as_str().filter(|state|["","reserved","done","blocked"].contains(state)).ok_or_else(failed)?;
                if aliases.contains(identity)&&["reserved","blocked"].contains(&state){return Err(failed());}
            }
        }
        if aliases.contains(identity){
            if let Some(blocked)=row.get("daily_blocked"){
                let blocked=blocked.as_object().ok_or_else(failed)?;
                if blocked.values().any(|value|!value.is_string())||blocked.contains_key("labyrinth"){return Err(failed());}
            }
            if row.get("daily_finalization_blocked").is_some_and(|value|!value.is_boolean()||value==true){return Err(failed());}
        }
    }Ok(())
}
pub(crate) fn replacement_record(value:&Value)->Result<()>{
    let aliases=value["roles"].as_object().ok_or_else(failed)?.keys().cloned().collect();
    validate(value,&aliases)
}
impl LegacyOrigin{
    pub(crate) fn capture(original:&labyrinth::Original,aliases:BTreeSet<String>)->Result<Self>{
        if aliases.is_empty()||aliases.iter().any(|identity|identity.len()!=64||!identity.bytes().all(|byte|byte.is_ascii_hexdigit())){return Err(failed());}
        let folder=original.source().ok_or_else(failed)?;
        let directory=checked(Directory::capture(folder))?;let lock_path=folder.join("unattended.lock");
        checked(crate::accounts::no_redirect(&lock_path))?;
        let lock=checked(OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&lock_path))?;
        checked(FileExt::try_lock_shared(&lock))?;
        let custody=checked(crate::settings::recruit::LegacyCustody::capture(folder,&lock))?;
        original.check_workspace_owner(&custody)?;
        let record=checked(SourceFile::capture(&folder.join("unattended.json"),512*1024*1024))?;
        if let Some(record)=&record{validate(&checked(source_files::object(record.raw()))?,&aliases)?;}
        let value=Self{directory,record,aliases,lock,custody};value.current()?;Ok(value)
    }
    pub(crate) fn original(&self)->Result<()>{
        checked(self.custody.original())?;
        if self.aliases.is_empty()||!checked(self.lock.metadata())?.is_file(){return Err(failed());}
        // capture() already validated these immutable bytes against this exact
        // alias set. current() still checks the live file and its custody.
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()>{
        self.original()?;checked(self.custody.current())?;checked(self.directory.recheck())?;
        checked(source_files::recheck_file(&self.directory.path().join("unattended.json"),self.record.as_ref()))?;
        checked(self.directory.recheck())?;checked(self.custody.current())
    }
    pub(crate) fn require_aliases(&self,aliases:&BTreeSet<String>)->Result<()>{
        if aliases!=&self.aliases{return Err(failed());}self.current()
    }
}
