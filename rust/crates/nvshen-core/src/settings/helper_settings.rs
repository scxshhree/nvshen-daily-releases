//! Original helper preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original helper source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    local_lock:Option<SourceFile>,workspace_policy:Option<recruit_policy::Captured>,options:Value,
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
            if !any&&document.local_workspace.is_none() {return Err(bad());}
            Some(directory)
        }else{
            if !document.archive.is_empty() {return Err(bad());}None
        };
        let local_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let workspace_policy=local_lock.as_ref()
            .map(|_|recruit_policy::Captured::capture(&document,&path,revision.as_deref()))
            .transpose()?;
        let options=super::shop_purchase::effective_workspace_plan(&document,"helper");
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,workspace_policy,options}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(crate) fn workspace_spending_policy(&self,identity:&str)->Result<crate::spending::Policy> {
        let saved=self.0.workspace_policy.as_ref().ok_or_else(bad)?;
        let origin=saved.select(identity)?
            .filter(|origin|origin.kind()==recruit_policy::OriginKind::ExplicitGuiSave)
            .ok_or("小助手付费项需要为当前角色适用的已保存钻石预算")?;
        Ok(origin.policy().clone())
    }
    pub(crate) fn check_workspace_owner(&self,owner:&source_files::LegacyCustody)->Result<()> {
        if let Some(lock)=&self.0.local_lock {
            let directory=self.0.source.as_ref().ok_or_else(bad)?;
            if !owner.matches_workspace(directory,lock) {return Err(bad());}
            self.current()?;
        }
        Ok(())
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
    fn recheck_source(&self)->Result<()> {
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
            source_files::recheck_protected_pair235(directory,&self.0.protected_path,self.0.protected.as_ref(),bad,||self.recheck_source())?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            self.recheck_source()?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        }
        publication::check_clear(&self.0.protected_path)?;
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"helper":self.0.options,"grantsWire":false})
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent helper journal into existence.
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
        let opened=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(opened);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let workspace_lock=self.0.local_lock.as_ref().map(|lock|
            checked(local_workspace::lease_task_lock(self.0.source.as_ref().ok_or_else(bad)?,lock))).transpose()?;
        let lease=MutationSettingsLease {file,workspace_lock};
        lease.current()?;self.current()?;Ok(lease)
    }
}
