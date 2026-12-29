//! Original blackshop preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,ExclusiveSourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original blackshop source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
// Return the same original error; never inspect successful file/guard objects.
fn observed<T,E:std::fmt::Debug>(point:&'static str,result:std::result::Result<T,E>)->std::result::Result<T,E>{
    #[cfg(all(test,windows))]if let Err(error)=&result{eprintln!("[blackshop-settings-refusal] point={point} error={error:?}");}
    #[cfg(not(all(test,windows)))]let _=point;
    result
}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    options:Value,workspace_lock:Option<SourceFile>,workspace_policy:Option<recruit_policy::Captured>,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>);
impl Original {
    pub(crate) fn capture(store:&Store,expected:Option<&str>,source:Option<&Path>)->Result<Self> {
        publication::check_clear(&store.path)?;
        let path=checked(std::path::absolute(&store.path))?;
        let parent=checked(Directory::optional(path.parent().ok_or_else(bad)?))?;
        let protected=checked(SourceFile::capture(&path,MAX_BYTES as u64))?;
        let revision=protected.as_ref().map(|file|digest(file.raw()));
        if revision.as_deref()!=expected {return Err(bad());}
        let document=match protected.as_ref() {
            Some(file)=>{
                let text=checked(std::str::from_utf8(file.raw()))?;
                let plain=checked(credentials::unprotect(text))?;
                checked(serde_json::from_value::<Document>(checked(source_files::object(&plain))?))?
            },
            None=>default_document(),
        };
        view(document.clone(),revision.clone())?;
        if document.legacy_source.as_deref()!=source {return Err(bad());}
        let mut configs=BTreeMap::new();
        let source=if let Some(source)=source {
            if !source.is_absolute()||checked(source.canonicalize())?.as_path()!=source {return Err(bad());}
            let directory=checked(Directory::capture(source))?;
            let mut any=false;
            for name in CONFIGS {
                let path=source.join(name);publication::check_clear(&path)?;
                let file=checked(SourceFile::capture(&path,MAX_BYTES as u64))?;
                any|=file.is_some();configs.insert(name.into(),file);
            }
            checked(source_files::verify_source_configs(&document, &directory, &configs))?;
            if !any && document.local_workspace.is_none() {return Err(bad());}
            Some(directory)
        }else{
            if !document.archive.is_empty() {return Err(bad());}None
        };
        let workspace_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let workspace_policy=workspace_lock.as_ref()
            .map(|_|recruit_policy::Captured::capture(&document,&path,revision.as_deref()))
            .transpose()?;
        let options=super::shop_purchase::effective_workspace_plan(&document,"blackshop");
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,options,workspace_lock,workspace_policy}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.workspace_lock.is_some()}
    pub(crate) fn check_workspace_owner(&self,owner:&super::recruit::LegacyCustody)->Result<()> {
        if let Some(lock)=&self.0.workspace_lock {
            if !owner.matches_workspace(self.0.source.as_ref().ok_or_else(bad)?,lock) {return Err(bad());}
            self.current()?;
        }
        Ok(())
    }
    pub(crate) fn workspace_spending_policy(&self,identity:&str)->Result<crate::spending::Policy> {
        let saved=self.0.workspace_policy.as_ref().ok_or_else(bad)?;
        let origin=saved.select(identity)?
            .filter(|origin|origin.kind()==recruit_policy::OriginKind::ExplicitGuiSave)
            .ok_or("Blackshop diamond actions require an explicitly saved spending policy for this role")?;
        Ok(origin.policy().clone())
    }
    pub(crate) fn journal_path(&self)->PathBuf {
        self.source().unwrap_or_else(||self.0.protected_path.parent().expect("captured absolute parent"))
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self)->Result<()> {
        if !self.0.protected_path.is_absolute()
            ||self.0.protected.as_ref().map(|file|file.mark().hash())!=self.0.revision.as_deref() {return Err(bad());}
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        observed("original-identity",self.original())?;publication::check_clear(&self.0.protected_path)?;
        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            observed("original-protected-pair",source_files::recheck_protected_pair235(directory,&self.0.protected_path,self.0.protected.as_ref(),bad,||self.current_source()))?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            self.current_source()?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        }
        publication::check_clear(&self.0.protected_path)?;
        Ok(())
    }
    fn current_source(&self)->Result<()> {
        if let Some(source)=&self.0.source {
            observed("original-source-configs",source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad))?;
            if let Some(lock)=&self.0.workspace_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"blackshop":self.0.options,"grantsWire":false})
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent journal into existence.
pub(crate) struct MutationSettingsLease {file:SourceFile,workspace_lock:Option<SourceFile>}
impl MutationSettingsLease {
    pub(crate) fn current(&self)->Result<()> {
        checked(self.file.recheck())?;
        if let Some(lock)=&self.workspace_lock {
            checked(lock.recheck())?;
            checked(lock.diagnostic_raw())?;
        }
        Ok(())
    }
}
impl Original {
    pub(crate) fn mutation_lease(&self)->Result<MutationSettingsLease> {
        self.current()?;let path=self.0.protected_path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let created=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(created);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let workspace_lock=self.0.workspace_lock.as_ref().map(|lock|
            checked(local_workspace::lease_task_lock(self.0.source.as_ref().ok_or_else(bad)?,lock))).transpose()?;
        let lease=MutationSettingsLease {file,workspace_lock};
        lease.current()?;self.current()?;Ok(lease)
    }
}

/// Python's persistent role receipt is mirrored before any native socket entry.
pub(crate) struct PythonReceipt {folder:Directory,path:PathBuf,lock:ExclusiveSourceFile,blocked:bool,rid:u32,server:String,state:std::sync::Mutex<PythonState>}
struct PythonState {file:Option<SourceFile>,value:Value,attempt:Option<uuid::Uuid>,poisoned:bool}
impl PythonReceipt {
    pub(crate) fn capture(source:&Path,rid:u32,server:&str)->Result<Self>{
        let folder=source.join("blackshop_receipts");checked(crate::accounts::no_redirect(&folder))?;checked(std::fs::create_dir_all(&folder))?;
        let directory=checked(Directory::capture(&folder))?;let role=crate::legacy_giftcode::role_digest(rid,server)?;
        let path=folder.join(format!("{role}.json"));let lock_path=folder.join(format!("{role}.lock"));checked(crate::accounts::no_redirect(&lock_path))?;
        let mut created=checked(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock_path))?;
        if checked(created.metadata())?.len()==0{checked(created.write_all(b"0"))?;checked(created.flush())?;checked(created.sync_all())?;}drop(created);
        let lock=checked(ExclusiveSourceFile::capture(&lock_path,4096))?;
        let file=checked(SourceFile::capture(&path,32*1024*1024))?;
        let value=if let Some(file)=&file{checked(source_files::object(file.raw()))?}else{json!({})};
        let blocked=file.is_some()&&(value["schema"]!=1||value["identity"]!=json!([rid,server])||value["state"]!="confirmed");
        let result=Self {folder:directory,path,lock,blocked,rid,server:server.into(),state:std::sync::Mutex::new(PythonState {file,value,attempt:None,poisoned:false})};result.current()?;Ok(result)
    }
    pub(crate) fn blocked(&self)->bool{self.blocked}
    fn current_state(&self,state:&PythonState)->Result<()>{if state.poisoned{return observed("python-state-poisoned",Err(bad()));}observed("python-folder-current",checked(self.folder.recheck()))?;observed("python-role-lock-current",checked(self.lock.recheck()))?;observed("python-receipt-file-current",checked(source_files::recheck_file(&self.path,state.file.as_ref())))?;observed("python-folder-after",checked(self.folder.recheck()))}
    pub(crate) fn current(&self)->Result<()>{let state=self.state.lock().map_err(|_|bad())?;observed("python-current-state",self.current_state(&state))}
    pub(crate) fn evidence(&self)->Result<Value>{let state=self.state.lock().map_err(|_|bad())?;self.current_state(&state)?;Ok(json!({"path":self.path,"sha256":state.file.as_ref().map(|file|file.mark().hash()),"blocked":self.blocked,"grantsReplay":false}))}
    fn write(&self,state:&mut PythonState,value:Value)->Result<()>{
        self.current_state(state)?;let raw=serde_json::to_vec_pretty(&value).map_err(|_|bad())?;if raw.len()>32*1024*1024{return Err(bad());}
        let mut temporary=checked(tempfile::NamedTempFile::new_in(self.folder.path()))?;checked(temporary.write_all(&raw))?;checked(temporary.flush())?;checked(temporary.as_file().sync_all())?;
        let mut temporary=temporary.into_temp_path();temporary.disable_cleanup(true);let staged=checked(SourceFile::capture(&temporary,32*1024*1024))?.ok_or_else(bad)?;
        self.current_state(state)?;let mark=staged.mark().clone();checked(staged.recheck())?;state.poisoned=true;
        if state.file.is_none(){drop(staged);checked(temporary.persist_noclobber(&self.path))?;}else{
            #[cfg(windows)]{
                use std::os::windows::ffi::OsStrExt;
                use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW,SetFileAttributesW,FILE_ATTRIBUTE_NORMAL};
                let wide=|path:&Path|->Result<Vec<u16>>{let mut value=path.as_os_str().encode_wide().collect::<Vec<_>>();if value.contains(&0){return Err(bad());}value.push(0);Ok(value)};
                let from=wide(&temporary)?;let to=wide(&self.path)?;checked(staged.recheck())?;drop(staged);
                if unsafe{SetFileAttributesW(from.as_ptr(),FILE_ATTRIBUTE_NORMAL)}==0||unsafe{ReplaceFileW(to.as_ptr(),from.as_ptr(),std::ptr::null(),0,std::ptr::null(),std::ptr::null())}==0{return Err(bad());}
            }
            #[cfg(not(windows))]{drop(staged);checked(temporary.persist(&self.path))?;}
        }
        let file=checked(SourceFile::capture(&self.path,32*1024*1024))?.ok_or_else(bad)?;
        if file.mark().physical_id()!=mark.physical_id()||file.raw()!=raw{return Err(bad());}
        checked(self.folder.recheck())?;checked(self.lock.recheck())?;checked(file.recheck())?;state.file=Some(file);state.value=value;state.poisoned=false;self.current_state(state)
    }
    pub(crate) fn pending_for(&self,owner:&crate::transport::blackshop_native::BlackshopOwner)->Result<bool>{
        let state=self.state.lock().map_err(|_|bad())?;self.current_state(&state)?;
        if state.attempt.is_some_and(|attempt|attempt!=owner.attempt()){return Err(bad());}
        Ok(state.attempt==Some(owner.attempt())&&state.value["state"]=="pending")
    }
    pub(crate) fn publish(&self,owner:&crate::transport::blackshop_native::BlackshopOwner)->Result<()>{
        owner.current()?;if self.blocked||owner.admission().role().rid!=self.rid||owner.admission().role().server_id!=self.server{return Err(bad());}
        let mut state=self.state.lock().map_err(|_|bad())?;self.current_state(&state)?;if state.attempt.is_some(){return Err(bad());}
        let mut value=state.value.clone();let object=value.as_object_mut().ok_or_else(bad)?;
        // These are operation-owned schema1 fields. Unknown extension keys are
        // retained, but old ACK/settlement/time/native proofs never become part
        // of a new pending operation.
        for key in ["schema","identity","state","operationId","startedAt","confirmedAt","command","before","target","cost","currency","paid",
            "beforeAssets","afterAssets","beforeQuantity","afterQuantity","reply","after","nativeJournal","nativeRun","nativeFacts","nativeTerminal","nativeAfter","nativeBefore","nativeMirrorPending"]{object.remove(key);}
        for(key,entry)in json!({"schema":1,"identity":[self.rid,self.server],"state":"pending","operationId":owner.attempt().simple().to_string(),
            "startedAt":chrono::Utc::now().to_rfc3339(),"command":owner.plan().command(),"before":owner.python_before_shelf()?,
            "beforeAssets":owner.snapshot().assets,"nativeJournal":owner.path(),"nativeRun":owner.run().simple().to_string(),
            "nativeBefore":owner.snapshot().evidence(),"nativeMirrorPending":true}).as_object().ok_or_else(bad)?{object.insert(key.clone(),entry.clone());}
        if let Some(target)=&owner.plan().target {value["target"]=target.clone();value["cost"]=json!(owner.plan().amount);value["currency"]=json!(owner.plan().currency);
            value["beforeQuantity"]=json!(owner.snapshot().money(crate::blackshop::n(target,"item_id")?)?);
        }else{value["paid"]=json!(owner.plan().total>0);}
        self.write(&mut state,value)?;state.attempt=Some(owner.attempt());drop(state);owner.current()
    }
    pub(crate) fn reply(&self,owner:&crate::transport::blackshop_native::BlackshopOwner,packet:&crate::transport::Packet)->Result<()>{
        owner.current()?;if packet.command!=owner.plan().command(){return Err(bad());}
        let reply=crate::economic_resources::complete_native_packet(crate::codec::Codec::bundled().map_err(|_|bad())?,packet).map_err(|_|bad())?.clone();
        let mut state=self.state.lock().map_err(|_|bad())?;self.current_state(&state)?;
        if state.attempt!=Some(owner.attempt())||state.value["state"]!="pending"||state.value.get("reply").is_some(){return Err(bad());}
        let mut value=state.value.clone();value["reply"]=reply;self.write(&mut state,value)?;drop(state);owner.current()
    }
    pub(crate) fn clear(&self,terminal:&crate::economic::blackshop::BlackshopTerminal)->Result<()>{
        terminal.current()?;let owner=terminal.owner();let mut state=self.state.lock().map_err(|_|bad())?;self.current_state(&state)?;
        if state.attempt!=Some(owner.attempt())||state.value["operationId"]!=owner.attempt().simple().to_string()||state.value["state"]!="pending"{return Err(bad());}
        let mut value=state.value.clone();value["state"]=json!("confirmed");value["confirmedAt"]=json!(chrono::Utc::now().to_rfc3339());value["nativeTerminal"]=json!(terminal.state());value["nativeMirrorPending"]=json!(false);
        let compatibility=terminal.python_fields().map_err(|e|e.to_string())?;
        if let Some(fields)=compatibility.as_object(){
            if value.get("reply")!=fields.get("reply"){return Err(bad());}
            value.as_object_mut().ok_or_else(bad)?.extend(fields.clone());
        }
        // Original Python Journal.save persists the complete per-operation
        // history BEFORE publishing its confirmed pointer. Every history error
        // therefore leaves this operation's durable pending pointer untouched.
        let role=crate::legacy_giftcode::role_digest(self.rid,&self.server)?;let history=self.folder.path().join("history").join(role);checked(crate::accounts::no_redirect(&history))?;checked(std::fs::create_dir_all(&history))?;
        let directory=checked(Directory::capture(&history))?;let path=history.join(format!("{}.json",owner.attempt().simple()));let raw=serde_json::to_vec_pretty(&value).map_err(|_|bad())?;
        let mut file=checked(tempfile::NamedTempFile::new_in(&history))?;checked(file.write_all(&raw))?;checked(file.flush())?;checked(file.as_file().sync_all())?;
        self.current_state(&state)?;checked(directory.recheck())?;checked(crate::accounts::no_redirect(&path))?;checked(file.persist_noclobber(&path))?;
        let history_file=checked(SourceFile::capture(&path,32*1024*1024))?.ok_or_else(bad)?;if history_file.raw()!=raw{return Err(bad());}
        checked(history_file.recheck())?;checked(directory.recheck())?;self.current_state(&state)?;terminal.current()?;
        #[cfg(all(test,windows))]crate::transport::blackshop_native::test_point("python-history-persisted",owner);
        self.write(&mut state,value)?;state.attempt=None;self.current_state(&state)?;drop(state);terminal.current()
    }

}

pub(crate) struct PythonRoot {source:Directory,path:PathBuf,directory:Option<Directory>,files:BTreeMap<String,SourceFile>}
impl PythonRoot {
    fn names(path:&Path)->Result<Vec<String>>{let mut names=Vec::new();for entry in checked(std::fs::read_dir(path))?{let entry=checked(entry)?;checked(crate::accounts::no_redirect(&entry.path()))?;
        let name=entry.file_name().into_string().map_err(|_|bad())?;
        if name=="history"&&checked(entry.file_type())?.is_dir(){continue;}
        if !checked(entry.file_type())?.is_file()||names.len()>=8192||name.len()!=69||!name.as_bytes()[..64].iter().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(b))||!name.ends_with(".json")&&!name.ends_with(".lock"){return Err(bad());}names.push(name);}names.sort();Ok(names)}
    fn clear(file:&SourceFile,name:&str)->Result<()>{if name.ends_with(".lock"){checked(file.hold_shared_lock())?;return Ok(());}
        let value=checked(source_files::object(file.raw()))?;let identity=value["identity"].as_array().filter(|row|row.len()==2).ok_or_else(bad)?;
        let rid=identity[0].as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).ok_or_else(bad)?;let server=identity[1].as_str().filter(|v|!v.is_empty()).ok_or_else(bad)?;
        if value["schema"]!=1||value["state"]!="confirmed"||name!=format!("{}.json",crate::legacy_giftcode::role_digest(rid,server)?){return Err(bad());}Ok(())}
    pub(crate) fn capture(source:&Path)->Result<Self>{let source=checked(Directory::capture(source))?;let path=source.path().join("blackshop_receipts");let directory=checked(Directory::optional(&path))?;let mut files=BTreeMap::new();
        if directory.is_some(){for name in Self::names(&path)?{let file=checked(SourceFile::capture(&path.join(&name),32*1024*1024))?.ok_or_else(bad)?;Self::clear(&file,&name)?;files.insert(name,file);}}
        let value=Self {source,path,directory,files};value.current()?;Ok(value)}
    pub(crate) fn current(&self)->Result<()>{checked(self.source.recheck())?;if let Some(directory)=&self.directory{checked(directory.recheck())?;
        if Self::names(&self.path)?!=self.files.keys().cloned().collect::<Vec<_>>(){return Err(bad());}for(name,file)in &self.files{checked(file.recheck())?;Self::clear(file,name)?;}checked(directory.recheck())?;
    }else{checked(source_files::absent(&self.path))?;}checked(self.source.recheck())}
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::economic_callers::ExecutionAdmission;

    #[test]
    fn blackshop_partial_import_keeps_plan_and_rejects_source_drift() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let params = br#"{"blackshop":{"dry_run":true,"auto_coin":false,"items":"14001:2"},"mallbuy_daily":{"dry_run":true,"max_diamonds":25}}"#;
        fs::write(first.join("task_params.json"), params).unwrap();
        let gui = second.join("gui_state.json");
        fs::write(&gui, br#"{"checked":["blackshop"]}"#).unwrap();

        let store = Store::new(root.path().join("settings.protected"));
        let revision = store.import_folder(None, &first).unwrap().revision;
        let saved = store.import_folder(revision.as_deref(), &second).unwrap();
        let revision = saved.revision.as_deref();
        let source = store.legacy_source().unwrap().unwrap();
        let journal = root.path().join("free-rewards-v1.sqlite3");
        let load = || ExecutionAdmission::load(&store, revision, &journal);
        let execution = load().unwrap();
        let original = execution.blackshop_original().unwrap();
        assert_eq!(original.source(), Some(source.as_path()));
        assert_eq!(original.options()["items"], "14001:2");
        assert_eq!(original.options()["dry_run"], true);
        original.current().unwrap();
        let mall = execution.shop_purchase_original().unwrap();
        assert_eq!(mall.options()["mallbuy_daily"]["max_diamonds"], 25);
        assert!(!execution.shop_purchase_options("mallbuy_daily").unwrap().writes());

        let late = source.join("task_params.json");
        fs::write(&late, params).unwrap();
        assert!(original.current().is_err());
        assert!(mall.current().is_err());
        assert!(load().and_then(|admission| admission.blackshop_original()).is_err());
        assert!(load().and_then(|admission| admission.shop_purchase_original()).is_err());
        fs::remove_file(late).unwrap();
        let old_gui = source.join("previous-gui.json");
        fs::rename(&gui, &old_gui).unwrap();
        fs::copy(old_gui, gui).unwrap();
        assert!(original.current().is_err());
        assert!(mall.current().is_err());
        assert!(load().and_then(|admission| admission.blackshop_original()).is_err());
        assert!(load().and_then(|admission| admission.shop_purchase_original()).is_err());
    }
}
