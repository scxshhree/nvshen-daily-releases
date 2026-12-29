//! Original festivalclaim preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original festivalclaim source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    local_lock:Option<SourceFile>,options:Value,tasks:Value,dict_items:Value,document:Document,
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
        let tasks=serde_json::to_value(&document.params).map_err(|_|bad())?;
        let dict_items=match configs.get("task_params.json").and_then(Option::as_ref){Some(file)=>crate::festivalclaim::original_dictionary_items(file.raw(),&tasks)?,None=>json!({})};
        let options=document.params.get("festivalclaim").cloned().unwrap_or(Value::Null);
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,options,tasks,dict_items,document}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn tasks(&self)->&Value {&self.0.tasks}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(crate) fn settings_folder(&self)->&Path {
        self.0.protected_path.parent().expect("captured absolute parent")
    }
    pub(crate) fn check_workspace_owner(&self,owner:&recruit::LegacyCustody)->Result<()> {
        let directory=self.0.source.as_ref().ok_or_else(bad)?;
        let lock=self.0.local_lock.as_ref().ok_or_else(bad)?;
        if !owner.matches_workspace(directory,lock) {return Err(bad());}
        self.current()
    }
    pub(crate) fn journal_path(&self)->PathBuf {
        self.source().unwrap_or_else(||self.settings_folder())
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self)->Result<()> {
        if !self.0.protected_path.is_absolute()
            ||self.0.protected.as_ref().map(|file|file.mark().hash())!=self.0.revision.as_deref() {return Err(bad());}
        Ok(())
    }
    fn current_source(&self)->Result<()> {
        if let Some(source)=&self.0.source {
            source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;
            if let Some(lock)=&self.0.local_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        self.original()?;publication::check_clear(&self.0.protected_path)?;
        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            // Same complete protected/source/protected reads as the child
            // Pyramid owner, with both original physical parent endpoints.
            source_files::recheck_protected_pair235(directory,&self.0.protected_path,self.0.protected.as_ref(),bad,||self.current_source())?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            self.current_source()?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            publication::check_clear(&self.0.protected_path)?;
        }
        Ok(())
    }
    pub(crate) fn require_pyramid_capture(&self,child:&super::pyramid::Original)->Result<()> {
        self.original()?;
        child.require_festival_capture(&self.0.protected_path,self.0.parent.as_ref(),
            self.0.protected.as_ref(),self.0.revision.as_deref(),self.0.source.as_ref(),
            &self.0.configs,self.0.local_lock.as_ref(),&self.0.tasks)
    }
    pub(crate) fn capture_workspace_pyramid(&self)->Result<super::pyramid::Original> {
        self.current()?;
        if !self.is_local_workspace() {return Err(bad());}
        let child=super::pyramid::Original::capture_for_local_group(
            &Store::new(self.0.protected_path.clone()), self.0.revision.as_deref(), self.source(),
        )?;
        self.require_pyramid_capture(&child)?;
        self.current()?;
        Ok(child)
    }
    pub(crate) fn evidence(&self)->Value {
        let mut value=json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"festivalclaim":self.0.options,"completeTaskRows":self.0.tasks,"grantsWire":false});
        if self.0.dict_items.as_object().is_some_and(|rows|!rows.is_empty()){value["dictItemRows"]=self.0.dict_items.clone();}value
    }
}
#[cfg(all(test,windows))]
#[path="festivalclaim_settings_tests.rs"]
mod tests;

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent gift journal into existence.
pub(crate) struct MutationSettingsLease {file:SourceFile}
impl MutationSettingsLease {
    pub(crate) fn current(&self)->Result<()> {checked(self.file.recheck())}
}
impl Original {
    pub(crate) fn mutation_lease(&self)->Result<MutationSettingsLease> {
        self.current()?;let path=self.0.protected_path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let created=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(created);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;let lease=MutationSettingsLease {file};lease.current()?;self.current()?;Ok(lease)
    }
}

#[path="festivalclaim_pass_source.rs"]
pub(crate) mod pass_receipt_source;
