//! Original interstellar preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;
#[path="interstellar_source_record.rs"]
pub(crate) mod source_record;

fn bad()->String {"Original interstellar source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    local_lock:Option<SourceFile>,options:Value,document:Document,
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
            if !any && document.local_workspace.is_none() {return Err(bad());}
            checked(source_files::verify_source_configs(&document,&directory,&configs))?;
            Some(directory)
        }else{
            if !document.archive.is_empty() {return Err(bad());}None
        };
        let local_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let options=document.params.get("interstellar").cloned().unwrap_or_else(||json!({}));
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,options,document}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(super) fn check_workspace_owner(&self,owner:&recruit::LegacyCustody)->Result<()> {
        if let Some(lock)=&self.0.local_lock {
            let source=self.0.source.as_ref().ok_or_else(bad)?;
            if !owner.matches_workspace(source,lock) {return Err(bad());}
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
    pub(crate) fn current(&self)->Result<()> {
        self.original()?;publication::check_clear(&self.0.protected_path)?;
        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            source_files::recheck_protected_pair235(directory,&self.0.protected_path,self.0.protected.as_ref(),bad,||self.current_source())?;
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
            source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;
            if let Some(lock)=&self.0.local_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"interstellar":self.0.options,"grantsWire":false})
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
        let created=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(created);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;let lease=MutationSettingsLease {file};lease.current()?;self.current()?;Ok(lease)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn cycle_partial_source_preserves_options_and_receipts_without_accepting_config_drift() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};

        let root = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let partial = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let options = json!({
            "gemrealm":{"do_rob":false,"dry_run":true},
            "interstellar":{"max_rounds":13,"dry_run":true},
            "labyrinth":{"mora_bet":0,"max_rooms":8,"dry_run":true}
        });
        let original_params = serde_json::to_vec(&options).unwrap();
        fs::write(first.path().join("task_params.json"), &original_params).unwrap();
        fs::write(first.path().join("gui_state.json"), b"{}").unwrap();
        let gui = br#"{"checked":["gemrealm","interstellar","labyrinth"]}"#;
        fs::write(partial.path().join("gui_state.json"), gui).unwrap();
        let imported = store.import_folder(None, first.path()).unwrap();
        let saved = store.import_folder(imported.revision.as_deref(), partial.path()).unwrap();
        let revision = saved.revision.as_deref();
        let source = store.legacy_source().unwrap().unwrap();
        let gem = || gemrealm::Original::capture(&store, revision, Some(&source),
            owned_role_bindings::Bindings::capture(&store).unwrap());
        let star = || Original::capture(&store, revision, Some(&source));
        let maze = || labyrinth::Original::capture(&store, revision, Some(&source));
        let (gem_original, star_original, maze_original) =
            (gem().unwrap(), star().unwrap(), maze().unwrap());
        let receipts: [(Value, fn(&Value) -> Result<Value>, &str); 3] = [
            (gem_original.receipt_source().unwrap(), gemrealm::source_record::replay, "gemrealm"),
            (star_original.receipt_source().unwrap(), source_record::replay, "interstellar"),
            (maze_original.receipt_source().unwrap(), labyrinth::source_record::replay, "labyrinth"),
        ];
        for (receipt, replay, task) in &receipts {
            assert_eq!(replay(receipt).unwrap(), options[*task]);
            assert!(receipt["raw_sources"]["task_params.json"].is_null());
            let mut altered = receipt.clone();
            altered["raw_sources"]["gui_state.json"] = json!(STANDARD.encode([gui.as_slice(), b" "].concat()));
            assert!(replay(&altered).is_err());
            altered["raw_sources"]["gui_state.json"] = Value::Null;
            assert!(replay(&altered).is_err());
            let mut fabricated = receipt.clone();
            fabricated["raw_sources"]["task_params.json"] = json!(STANDARD.encode(&original_params));
            assert!(replay(&fabricated).is_err());
        }
        let held_refuses = || {
            assert!(gem_original.current().is_err());
            assert!(star_original.current().is_err());
            assert!(maze_original.current().is_err());
            assert!(gem().is_err() && star().is_err() && maze().is_err());
        };
        let late = source.join("task_params.json");
        assert!(!late.exists());
        fs::write(&late, &original_params).unwrap();
        held_refuses();
        fs::remove_file(&late).unwrap();
        gem_original.current().unwrap();
        let current = source.join("gui_state.json");
        fs::rename(&current, source.join("prior_gui.json")).unwrap();
        fs::write(current, gui).unwrap();
        held_refuses();
        for (receipt, replay, task) in receipts {
            assert_eq!(replay(&receipt).unwrap(), options[task]);
        }
        assert!(!source.join("diamond_spending.sqlite3").exists());
    }

    #[test]
    fn interstellar_local_workspace_refuses_missing_or_replaced_owner_lock() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("settings.protected"));
        let saved=store.create_local_workspace(None).unwrap();
        let source=store.local_workspace_path().unwrap();
        let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
        let lock=source.join("unattended.lock");
        fs::rename(&lock,source.join("prior.lock")).unwrap();
        let aliases=std::collections::BTreeSet::from([
            crate::spending::identity("interstellar-local","gjx",7,"ns_300").unwrap(),
        ]);
        assert!(interstellar_legacy::LegacyOrigin::capture(&original,aliases.clone()).is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(original.current().is_err());
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(interstellar_legacy::LegacyOrigin::capture(&original,aliases).is_err());
        assert!(!original.journal_path().exists());
    }
}

