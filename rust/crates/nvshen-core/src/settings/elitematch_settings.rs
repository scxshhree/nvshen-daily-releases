//! Original elitematch preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original elitematch source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
// Return the same original error; never inspect successful file/guard objects.
fn observed<T,E:std::fmt::Debug>(point:&'static str,result:std::result::Result<T,E>)->std::result::Result<T,E>{
    #[cfg(all(test,windows))]if let Err(error)=&result{eprintln!("[elitematch-settings-refusal] point={point} error={error:?}");}
    #[cfg(not(all(test,windows)))]let _=point;
    result
}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    options:Value,extras:BTreeMap<String,Option<SourceFile>>,bindings:Arc<owned_role_bindings::Bindings>,restored_whitelist:Option<Value>,
    workspace_lock:Option<SourceFile>,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>,Option<crate::pvp::Selection>);
impl Original {
    pub(crate) fn with_pvp(mut self,parent:crate::settings::festivalclaim::Original)->Result<Self>{if self.1.is_some(){return Err(bad());}self.1=Some(crate::pvp::Selection::capture(parent,"elitematch",&self.0.options)?);self.current()?;Ok(self)}

    pub(crate) fn capture(store:&Store,expected:Option<&str>,source:Option<&Path>,bindings:Arc<owned_role_bindings::Bindings>)->Result<Self> {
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
        let workspace_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let options=document.params.get("elitematch").cloned().unwrap_or(Value::Null);
        let restored_whitelist=backup_store::restored_whitelist(&document).cloned();
        let mut extras=BTreeMap::new();
        if let Some(directory)=&source{for name in ["whitelist.json","all_roles.json","accounts_saved.json"]{if name=="whitelist.json" && restored_whitelist.is_some(){continue;}let file=checked(SourceFile::capture(&directory.path().join(name),MAX_BYTES as u64))?;if let Some(file)=&file{if name=="accounts_saved.json"{serde_json::from_slice::<Value>(file.raw()).map_err(|_|bad())?;}else{source_files::object(file.raw())?;}}extras.insert(name.into(),file);}}
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,options,extras,bindings,restored_whitelist,workspace_lock}),None);
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {self.1.as_ref().map_or(&self.0.options,crate::pvp::Selection::effective)}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.workspace_lock.is_some()}
    pub(crate) fn journal_path(&self)->PathBuf {
        self.source().unwrap_or_else(||self.0.protected_path.parent().expect("captured absolute parent"))
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self)->Result<()> {
        if let Some(parent)=&self.1{parent.current()?;}
        if !self.0.protected_path.is_absolute()
            ||self.0.protected.as_ref().map(|file|file.mark().hash())!=self.0.revision.as_deref() {return Err(bad());}
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        observed("original-identity",self.original())?;publication::check_clear(&self.0.protected_path)?;
        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            observed("original-protected-pair",source_files::recheck_protected_pair235(directory,&self.0.protected_path,self.0.protected.as_ref(),bad,|| {
                self.current_source()
            }))?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            self.current_source()?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        }
        publication::check_clear(&self.0.protected_path)?;
        if let Some(directory)=&self.0.source{for(name,file)in &self.0.extras{checked(source_files::recheck_file(&directory.path().join(name),file.as_ref()))?;}}
        self.0.bindings.current()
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
        let mut value=json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"elitematch":self.0.options,"whitelistSha256":backup_store::whitelist_hash(self.0.restored_whitelist.as_ref(),self.0.extras.get("whitelist.json").and_then(Option::as_ref)),"allRolesSha256":self.0.extras.get("all_roles.json").and_then(Option::as_ref).map(|f|f.mark().hash()),"accountsSavedSha256":self.0.extras.get("accounts_saved.json").and_then(Option::as_ref).map(|f|f.mark().hash()),"grantsWire":false});
        if self.1.is_some() {value["elitematch"]=self.options().clone();}value
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent gift journal into existence.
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


#[path="elitematch_whitelist.rs"]mod whitelist;
impl Original{
    pub(crate) fn allowed(&self,target:&Value)->Result<bool>{
        self.current()?;let value=|key:&str|self.0.extras.get(key).and_then(Option::as_ref).map(|f|source_files::object(f.raw())).transpose();
        let whitelist=backup_store::effective_whitelist(self.0.restored_whitelist.as_ref(),self.0.extras.get("whitelist.json").and_then(Option::as_ref))?;
        let roles=value("all_roles.json")?;
        let accounts=self.0.extras.get("accounts_saved.json").and_then(Option::as_ref).map(|f|serde_json::from_slice::<Value>(f.raw()).map_err(|_|bad())).transpose()?;
        let accounts=self.0.bindings.with_legacy(accounts)?;
        let allowed=whitelist::allowed(target,whitelist.as_deref(),roles.as_ref(),accounts.as_ref())?;self.current()?;Ok(allowed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elitematch_local_workspace_does_not_recreate_or_adopt_an_owner_lock() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("settings-v1.protected"));
        let workspace=store.create_local_workspace(None).unwrap();
        let saved=store.save_task(workspace.revision.as_deref(),"elitematch",json!({"dry_run":true})).unwrap();
        let source=store.local_workspace_path().unwrap();
        let bindings=owned_role_bindings::Bindings::capture(&store).unwrap();
        let original=Original::capture(&store,saved.revision.as_deref(),Some(&source),bindings.clone()).unwrap();
        assert!(original.is_local_workspace());
        assert!(!crate::elitematch::Options::parse(Some(original.options())).unwrap().writes());
        original.mutation_lease().unwrap();

        let lock=source.join("unattended.lock");
        fs::rename(&lock,source.join("prior.lock")).unwrap();
        assert!(original.current().is_err());
        assert!(original.mutation_lease().is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source),bindings).is_err());
        assert!(original.current().is_err());
        assert!(!original.journal_path().exists());
    }
}
