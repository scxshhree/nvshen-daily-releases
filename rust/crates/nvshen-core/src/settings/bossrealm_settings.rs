//! Original bossrealm preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original bossrealm source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    local_lock:Option<SourceFile>,options:Value,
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
        let local_lock=if let Some(binding)=&document.local_workspace {
            let directory=source.as_ref().ok_or_else(bad)?;
            if checked(store.local_workspace_path())?.as_path()!=directory.path() {return Err(bad());}
            Some(checked(binding.retain_lock(directory))?)
        }else{None};
        let options=document.params.get("bossrealm").cloned().unwrap_or(Value::Null);
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,options}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(crate) fn check_workspace_owner(&self,owner:&recruit::LegacyCustody)->Result<()> {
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
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("settings.original.inclusive");

        if !self.0.protected_path.is_absolute()
            ||self.0.protected.as_ref().map(|file|file.mark().hash())!=self.0.revision.as_deref() {return Err(bad());}
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("settings.current.inclusive");

        
        #[cfg(all(test,windows))]
        let cost_r4_22=crate::bossrealm::cost_r3::span("r4.settings.original-and-first-publication");
self.original()?;publication::check_clear(&self.0.protected_path)?;
        #[cfg(all(test,windows))]
        drop(cost_r4_22);

        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        
        #[cfg(all(test,windows))]
        let cost_r4_23=crate::bossrealm::cost_r3::span("r4.settings.parent-current");
match &self.0.parent {Some(directory)=>checked(directory.recheck())?,None=>checked(source_files::absent(parent))?}
        #[cfg(all(test,windows))]
        drop(cost_r4_23);

        
        #[cfg(all(test,windows))]
        let cost_r4_24=crate::bossrealm::cost_r3::span("r4.settings.protected-double-read");
checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        #[cfg(all(test,windows))]
        drop(cost_r4_24);

        if let Some(source)=&self.0.source {
            
        #[cfg(all(test,windows))]
        let cost_r4_25=crate::bossrealm::cost_r3::span("r4.settings.five-configs");
source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;
            if let Some(lock)=&self.0.local_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        #[cfg(all(test,windows))]
        drop(cost_r4_25);

        }
        
        #[cfg(all(test,windows))]
        let cost_r4_24=crate::bossrealm::cost_r3::span("r4.settings.protected-double-read");
checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        #[cfg(all(test,windows))]
        drop(cost_r4_24);

        
        #[cfg(all(test,windows))]
        let cost_r4_26=crate::bossrealm::cost_r3::span("r4.settings.final-publication");
publication::check_clear(&self.0.protected_path)?;
        #[cfg(all(test,windows))]
        drop(cost_r4_26);
Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"bossrealm":self.0.options,"grantsWire":false})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bossrealm_local_workspace_refuses_missing_or_replaced_owner_lock() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("settings.protected"));
        let saved=store.create_local_workspace(None).unwrap();
        let source=store.local_workspace_path().unwrap();
        let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
        assert!(original.is_local_workspace());
        assert!(CONFIGS.iter().all(|name|!source.join(name).exists()));
        let lock=source.join("unattended.lock");
        fs::rename(&lock,source.join("prior.lock")).unwrap();
        assert!(original.current().is_err());
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(original.current().is_err());
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(!original.journal_path().exists());
    }
}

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
        let created=checked(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path))?;drop(created);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;let lease=MutationSettingsLease {file};lease.current()?;self.current()?;Ok(lease)
    }
}
