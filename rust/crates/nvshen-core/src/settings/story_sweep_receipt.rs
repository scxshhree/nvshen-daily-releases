//! Actual legacy version1 receipt, held by its original per-role create-new lock.
//! This child of source_files uses the same native physical ID reader.
use super::*;
use crate::transport::story_sweep_native::SweepOwner;
use crate::economic::story_sweep::SweepTerminal;
use std::sync::{Arc,Mutex};
const LIMIT:u64=65536;
fn bad()->String {"副本掃蕩原收据、锁或来源变化，原记录保留".into()}
fn checked<T>(result:std::result::Result<T,impl std::fmt::Display>)->Result<T>{result.map_err(|_|bad())}
fn pending(value:&Value)->Result<()> {
    if value.is_null(){return Ok(());}
    let object=value.as_object().ok_or_else(bad)?;
    if object.len()!=7||!["day","dun_id","num","auto_num","stage_auto_num","origin","evidence"].iter().all(|key|object.contains_key(*key))
        ||["day","dun_id","num","auto_num","stage_auto_num"].iter().any(|key|value[*key].as_u64().is_none())
        ||value["dun_id"]==0||value["num"]!=1 {return Err(bad());}
    let evidence=value["evidence"].as_object().ok_or_else(bad)?;
    if evidence.iter().any(|(_,digest)|digest.as_str().is_none_or(|raw|raw.len()!=64||!raw.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))))
        ||!matches!(value["origin"].as_str(),Some("reservedBeforeSend"|"importedUnknown"))
        ||(value["origin"]=="importedUnknown")!=!evidence.is_empty() {return Err(bad());}Ok(())
}
fn document(raw:Option<&SourceFile>,rid:u32,server:&str)->Result<Value> {
    let value=if let Some(file)=raw {object(file.raw())?}else{json!({"version":1,"role":[rid,server],"pending":null})};
    let fields=value.as_object().ok_or_else(bad)?;
    if fields.len()!=3||value["version"]!=1||value["role"]!=json!([rid,server])||!fields.contains_key("pending") {return Err(bad());}
    pending(&value["pending"])?;Ok(value)
}
pub(crate) fn validate_story_receipt_evidence(value:&Value,rid:u32,server:&str,source:&Path)->Result<()> {
    let object=value.as_object().ok_or_else(bad)?;
    let leaf=format!("{}.json",crate::legacy_giftcode::role_digest(rid,server)?);
    let path=crate::migration_lineage::historical_join(source,&["story_sweep_receipts",&leaf]).ok_or_else(bad)?;
    if object.len()!=7||!["path","role","version","originalPending","receipt","mark","grantsWire"].iter().all(|key|object.contains_key(*key))
        ||value["path"]!=json!(path)||value["role"]!=json!([rid,server])||value["version"]!=1
        ||value["originalPending"]!=false||value["grantsWire"]!=false {return Err(bad());}
    let receipt=value["receipt"].as_object().ok_or_else(bad)?;
    if receipt.len()!=3||value["receipt"]["version"]!=1||value["receipt"]["role"]!=json!([rid,server])
        ||!receipt.contains_key("pending")||!value["receipt"]["pending"].is_null(){return Err(bad());}
    if !value["mark"].is_null() {
        let mark:FileMark=serde_json::from_value(value["mark"].clone()).map_err(|_|bad())?;
        if !mark.bounded(LIMIT){return Err(bad());}
    }
    Ok(())
}
// Publication of receipt bytes only; the caller retains the original lock,
// owner and full checks. This helper never constructs a gameplay sender.
fn publish_receipt_file(temp:tempfile::TempPath,path:&Path,replacing:bool,staged:SourceFile)->Result<()> {
    staged.recheck()?;
    if !replacing {drop(staged);checked(temp.persist_noclobber(path))?;return Ok(());}
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW,SetFileAttributesW,FILE_ATTRIBUTE_NORMAL};
        // Retain the stage after any native error, including a partial replace.
        // The original durable role lock remains present in the same case.
        let stage=temp;
        let wide=|value:&Path|->Result<Vec<u16>> {
            let mut value=value.as_os_str().encode_wide().collect::<Vec<_>>();
            if value.contains(&0){return Err(bad());}value.push(0);Ok(value)
        };
        let from=wide(&stage)?;let to=wide(path)?;
        if unsafe{SetFileAttributesW(from.as_ptr(),FILE_ATTRIBUTE_NORMAL)}==0 {return Err(bad());}
        staged.recheck()?;
        // ReplaceFileW opens the replacement exclusively. Release only this
        // newly created stage read handle, after its final full identity check.
        // Original target/source/directory/lock handles remain held. The caller
        // binds the resulting leaf back to this exact created FileID and bytes.
        drop(staged);
        if unsafe{ReplaceFileW(to.as_ptr(),from.as_ptr(),std::ptr::null(),0,std::ptr::null(),std::ptr::null())}==0 {return Err(bad());}
        Ok(())
    }
    #[cfg(not(windows))]
    {drop(staged);checked(temp.persist(path))?;Ok(())}
}
struct State {file:Option<SourceFile>,value:Value,published:Option<uuid::Uuid>,publication_pending:bool}
pub(crate) struct LegacyStoryReceipt {
    source:Directory,folder:PathBuf,directory:Option<Directory>,path:PathBuf,lock_path:PathBuf,
    lock:Option<File>,lock_mark:Option<SourceFile>,preview:bool,original_pending:bool,
    rid:u32,server:String,initial_file:Option<SourceFile>,initial_value:Value,state:Mutex<State>,
}
impl LegacyStoryReceipt {
    pub(crate) fn capture(source:&Path,rid:u32,server:&str,preview:bool)->Result<Arc<Self>> {
        if rid==0||server.is_empty(){return Err(bad());}
        let source=Directory::capture(source)?;let folder=source.path().join("story_sweep_receipts");
        path_check(&folder)?;
        if !preview {
            source.recheck()?;
            match fs::create_dir(&folder) {Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(_)=>return Err(bad())}
            source.recheck()?;path_check(&folder)?;
        }
        let directory=Directory::optional(&folder)?;
        let name=crate::legacy_giftcode::role_digest(rid,server)?;
        let path=folder.join(format!("{name}.json"));let lock_path=path.with_extension("lock");
        path_check(&lock_path)?;
        let lock=if preview {None}else{Some(checked(OpenOptions::new().write(true).read(true).create_new(true).open(&lock_path))?)};
        // If any capture/check fails, remove only the lock we positively own.
        let mut observed_lock=None;
        let captured=(|| {
            let lock_mark=SourceFile::capture(&lock_path,4096)?;
            observed_lock=lock_mark.clone();
            if let Some(held)=&lock {if lock_mark.as_ref().is_none_or(|f|!f.raw().is_empty()||file_id(held).ok()!=Some(f.mark().id.clone())){return Err(bad());}}
            let file=SourceFile::capture(&path,LIMIT)?;let value=document(file.as_ref(),rid,server)?;
            Ok((lock_mark,file,value))
        })();
        let (lock_mark,file,value)=match captured {Ok(v)=>v,Err(error)=>{
            if let Some(owned)=&lock {
                if observed_lock.as_ref().is_some_and(|f|f.raw().is_empty()&&f.recheck().is_ok()) {
                    if let Ok(current)=File::open(&lock_path) {if matches!((file_id(&current),file_id(owned)),(Ok(a),Ok(b)) if a==b){let _=fs::remove_file(&lock_path);}}
                }
            }return Err(error);
        }};
        let original_pending=!value["pending"].is_null();
        let initial_file=file.clone();let initial_value=value.clone();
        let captured=Arc::new(Self {source,folder,directory,path,lock_path,lock,lock_mark,preview,original_pending,initial_file,initial_value,
            rid,server:server.into(),state:Mutex::new(State {file,value,published:None,publication_pending:false})});
        captured.current()?;Ok(captured)
    }
    pub(crate) fn pending(&self)->bool {self.original_pending}
    pub(crate) fn published_for(&self,owner:&SweepOwner)->Result<bool> {
        let state=self.state()?;self.current_locked(&state)?;
        if state.published.is_some_and(|id|id!=owner.attempt()){return Err(bad());}Ok(state.published.is_some())
    }
    fn state(&self)->Result<std::sync::MutexGuard<'_,State>>{self.state.lock().map_err(|_|bad())}
    pub(crate) fn original(&self)->Result<()> {
        if self.rid==0||self.server.is_empty()||self.path.parent()!=Some(self.folder.as_path()) {return Err(bad());}
        if let Some(lock)=&self.lock {
            if self.preview||self.lock_mark.as_ref().is_none_or(|f|file_id(lock).ok()!=Some(f.mark().id.clone())){return Err(bad());}
        }
        Ok(())
    }
    fn current_locked(&self,state:&State)->Result<()> {
        if state.publication_pending {return Err(bad());}
        self.current_files_locked(state)
    }
    fn current_files_locked(&self,state:&State)->Result<()> {
        self.original()?;self.source.recheck()?;
        match &self.directory {Some(dir)=>dir.recheck()?,None=>absent(&self.folder)?,}
        recheck_file(&self.path,state.file.as_ref())?;
        recheck_file(&self.lock_path,self.lock_mark.as_ref())?;
        if document(state.file.as_ref(),self.rid,&self.server)?!=state.value {return Err(bad());}
        self.source.recheck()?;Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {let state=self.state()?;self.current_locked(&state)}
    pub(crate) fn evidence(&self)->Result<Value> {
        self.original()?;
        Ok(json!({"path":self.path,"role":[self.rid,self.server],"version":1,"originalPending":self.original_pending,
            "receipt":self.initial_value,"mark":self.initial_file.as_ref().map(SourceFile::mark),"grantsWire":false}))
    }
    fn write_owned(&self,state:&mut State,value:Value)->Result<()> {
        if self.preview||self.lock.is_none(){return Err(bad());}
        self.current_locked(state)?;
        let directory=self.directory.as_ref().ok_or_else(bad)?;directory.recheck()?;
        let raw=serde_json::to_vec_pretty(&value).map_err(|_|bad())?;if raw.len() as u64>LIMIT{return Err(bad());}
        let mut temp=checked(tempfile::NamedTempFile::new_in(&self.folder))?;
        use std::io::Write;
        checked(temp.write_all(&raw))?;checked(temp.flush())?;checked(temp.as_file().sync_all())?;
        let created_id=file_id(temp.as_file())?;
        // Close the synchronized writable stage before capturing its final
        // metadata, and retain its exact original FileID across publication.
        let mut temp=temp.into_temp_path();temp.disable_cleanup(true);
        let staged=SourceFile::capture(&temp,LIMIT)?.ok_or_else(bad)?;
        if staged.mark().id!=created_id||staged.raw()!=raw {return Err(bad());}
        self.current_locked(state)?;
        // The existing create-new role lock is the durable incomplete-publication
        // fence. Once native replacement can start, every error retains it.
        checked(self.lock.as_ref().ok_or_else(bad)?.sync_all())?;
        state.publication_pending=true;
        staged.recheck()?;self.current_files_locked(state)?;
        publish_receipt_file(temp,&self.path,state.file.is_some(),staged)?;
        let file=SourceFile::capture(&self.path,LIMIT)?.ok_or_else(bad)?;
        if file.mark().id!=created_id||file.raw()!=raw||document(Some(&file),self.rid,&self.server)?!=value {return Err(bad());}
        state.file=Some(file);state.value=value;
        // All original source/directory/lock/physical-file/bytes checks still
        // run on the newly published leaf before the failure latch is cleared.
        self.current_files_locked(state)?;
        state.publication_pending=false;
        Ok(())
    }
    pub(crate) fn publish(&self,owner:&SweepOwner)->Result<()> {
        owner.current()?;
        if self.preview||self.original_pending||owner.admission().role().rid!=self.rid||owner.admission().role().server_id!=self.server {return Err(bad());}
        let plan=owner.plan();let snapshot=owner.snapshot();
        let row=snapshot.counters.row(plan.target)?;
        let pending_value=json!({"day":owner.admission().day().map_err(|_|bad())?,"dun_id":plan.target,"num":1,
            "auto_num":snapshot.counters.base["auto_num"],"stage_auto_num":row["auto_num"],"origin":"reservedBeforeSend","evidence":{}});
        pending(&pending_value)?;
        {
            let mut state=self.state()?;self.current_locked(&state)?;
            if state.published.is_some()||!state.value["pending"].is_null(){return Err(bad());}
            let mut value=state.value.clone();value["pending"]=pending_value;self.write_owned(&mut state,value)?;
            state.published=Some(owner.attempt());
        }
        owner.current()?;self.current()
    }
    // Receipt-only settlement of this exact non-JSON owner, never gameplay.
    // The proof has private journal fields and rereads/replays this exact row.
    pub(crate) fn clear_terminal(&self,terminal:&SweepTerminal)->Result<()> {
        terminal.current()?;let owner=terminal.owner();owner.original()?;
        let mut state=self.state()?;self.current_locked(&state)?;
        if state.published!=Some(owner.attempt())||self.preview||self.lock.is_none(){return Err(bad());}
        let mut value=state.value.clone();value["pending"]=Value::Null;self.write_owned(&mut state,value)?;
        state.published=None;self.current_locked(&state)?;terminal.current()
    }
}
impl Drop for LegacyStoryReceipt {
    fn drop(&mut self) {
        // A failed or poisoned publication keeps the exact original lock. No
        // retry/drop path may turn an ambiguous file operation into admission.
        if self.state.lock().map_or(true,|state|state.publication_pending) {return;}
        if let Some(lock)=&self.lock {
            if self.source.recheck().is_ok()&&self.directory.as_ref().is_some_and(|d|d.recheck().is_ok())
                &&self.lock_mark.as_ref().is_some_and(|f|f.raw().is_empty()&&f.recheck().is_ok()) {
                if let Ok(current)=File::open(&self.lock_path) {if matches!((file_id(&current),file_id(lock)),(Ok(a),Ok(b)) if a==b){let _=fs::remove_file(&self.lock_path);}}
            }
        }
    }
}

/// Read-only previous-source root fence. Missing roots remain missing; all
/// entries, including orphan locks and incomplete publications, are accounted.
pub(crate) struct StoryRootCustody {source:Directory,path:PathBuf,directory:Option<Directory>,files:BTreeMap<String,SourceFile>}
impl StoryRootCustody {
    fn names(path:&Path)->Result<Vec<String>> {
        let mut names=Vec::new();
        for entry in checked(fs::read_dir(path))? {
            let entry=checked(entry)?;path_check(&entry.path())?;
            if !checked(entry.file_type())?.is_file()||names.len()>=4096 {return Err(bad());}
            let name=entry.file_name().into_string().map_err(|_|bad())?;
            if name.len()!=69||!name.ends_with(".json")||!name.as_bytes()[..64].iter().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(b)) {return Err(bad());}
            names.push(name);
        }
        names.sort();Ok(names)
    }
    fn clear(file:&SourceFile,name:&str)->Result<()> {
        let value=object(file.raw())?;let role=value["role"].as_array().filter(|a|a.len()==2).ok_or_else(bad)?;
        let rid=role[0].as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).ok_or_else(bad)?;
        let server=role[1].as_str().filter(|s|!s.is_empty()).ok_or_else(bad)?;
        if format!("{}.json",crate::legacy_giftcode::role_digest(rid,server)?)!=name||!document(Some(file),rid,server)?["pending"].is_null() {return Err(bad());}
        Ok(())
    }
    pub(crate) fn capture(source:&Path)->Result<Self> {
        let source=Directory::capture(source)?;let path=source.path().join("story_sweep_receipts");let directory=Directory::optional(&path)?;
        let mut files=BTreeMap::new();let mut total=0u64;
        if directory.is_some() {for name in Self::names(&path)? {
            let file=SourceFile::capture(&path.join(&name),LIMIT)?.ok_or_else(bad)?;
            total=total.checked_add(file.raw().len() as u64).filter(|sum|*sum<=64*1024*1024).ok_or_else(bad)?;
            Self::clear(&file,&name)?;files.insert(name,file);
        }}
        let held=Self {source,path,directory,files};held.current()?;Ok(held)
    }
    pub(crate) fn current(&self)->Result<()> {
        self.source.recheck()?;
        match &self.directory {None=>absent(&self.path)?,Some(directory)=>{
            directory.recheck()?;
            if Self::names(&self.path)?!=self.files.keys().cloned().collect::<Vec<_>>() {return Err(bad());}
            for (name,file) in &self.files {file.recheck()?;Self::clear(file,name)?;}
            if Self::names(&self.path)?!=self.files.keys().cloned().collect::<Vec<_>>() {return Err(bad());}
            directory.recheck()?;
        }}self.source.recheck()
    }
}
#[cfg(all(test,windows))]
#[path="story_sweep_receipt_tests.rs"]
mod tests;
