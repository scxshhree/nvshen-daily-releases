//! Original daily_complete preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original daily_complete source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    local_lock:Option<SourceFile>,options:Value,care:Value,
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
        let local_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let options=checked(serde_json::to_value(&document.params))?;let care=document.care.clone();
        crate::care::validate(&care)?;
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,options,care}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn tasks(&self)->&Value {&self.0.options}
    pub(crate) fn care(&self)->&Value {&self.0.care}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(crate) fn check_workspace_owner(&self,owner:&super::source_files::LegacyCustody)->Result<()> {
        let source=self.0.source.as_ref().ok_or_else(bad)?;
        let lock=self.0.local_lock.as_ref().ok_or_else(bad)?;
        if !owner.matches_workspace(source,lock){return Err(bad());}
        self.current()
    }
    pub(crate) fn reward_journal_path(&self)->PathBuf{self.0.protected_path.parent().expect("captured absolute parent").join("free-rewards-v1.sqlite3")}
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
        self.original()?;publication::check_clear(&self.0.protected_path)?;
        let recheck_source=||->Result<()> {
            if let Some(source)=&self.0.source {
                source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;
                if let Some(lock)=&self.0.local_lock {
                    checked(lock.recheck())?;
                    checked(lock.diagnostic_raw())?;
                    checked(source.recheck())?;
                }
            }
            Ok(())
        };
        if let Some(directory)=&self.0.parent {
            source_files::recheck_protected_pair235(
                directory,&self.0.protected_path,self.0.protected.as_ref(),bad,recheck_source,
            )?;
        }else{
            let parent=self.0.protected_path.parent().ok_or_else(bad)?;
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            recheck_source()?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            publication::check_clear(&self.0.protected_path)?;
        }
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"completeTaskRows":self.0.options,"completeCare":self.0.care,"grantsWire":false})
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent gift journal into existence.
pub(crate) struct MutationSettingsLease {file:SourceFile,_workspace_lock:Option<SourceFile>}
impl MutationSettingsLease {
    pub(crate) fn current(&self)->Result<()> {checked(self.file.recheck())}
}
impl Original {
    pub(crate) fn mutation_lease(&self)->Result<MutationSettingsLease> {
        self.current()?;let path=self.0.protected_path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let created=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(created);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        // Batch journal creation runs before any per-role guard exists.
        let workspace_lock=self.0.local_lock.as_ref().map(|lock|
            checked(local_workspace::lease_task_lock(self.0.source.as_ref().ok_or_else(bad)?,lock))
        ).transpose()?;
        let lease=MutationSettingsLease {file,_workspace_lock:workspace_lock};lease.current()?;self.current()?;Ok(lease)
    }
}

pub(crate) use super::source_files::{FreeJournalCustody,ReceiptJournalCustody};

/// Full streaming caretaker fence and original shared-lock identity for V8 DAILY.
pub(crate) struct DailyFence{folder:Directory,state:Option<super::source_files::FenceFile>,lock:super::source_files::LegacyCustody}
impl DailyFence{
    pub(crate) fn capture(original:&Original,locked:&std::fs::File)->Result<Self>{
        let source=original.0.source.as_ref().ok_or_else(bad)?;
        let folder=source.path();
        let directory=checked(Directory::capture(folder))?;let lock=checked(super::source_files::LegacyCustody::capture(folder,locked))?;
        if let Some(expected)=&original.0.local_lock {
            if !lock.matches_workspace(source,expected) {return Err(bad());}
        }
        let state=checked(super::source_files::FenceFile::capture(&folder.join("unattended.json"),super::source_files::MAX_CARETAKER))?;
        let value=Self{folder:directory,state,lock};value.current()?;Ok(value)
    }
    pub(crate) fn original(&self)->Result<()>{checked(self.lock.original())}
    pub(crate) fn current(&self)->Result<()>{
        self.original()?;checked(self.folder.recheck())?;checked(self.lock.current())?;
        if let Some(state)=&self.state{checked(state.recheck())?;}else{checked(super::source_files::absent(&self.folder.path().join("unattended.json")))?;}
        checked(self.folder.recheck())?;checked(self.lock.current())
    }
}
