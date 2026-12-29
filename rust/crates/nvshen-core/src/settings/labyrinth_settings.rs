//! Original labyrinth preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;
#[path="labyrinth_source_record.rs"]
pub(crate) mod source_record;

const WORKSPACE_BET_APPROVAL:&str="_workspace_mora_bet";

pub(super) fn record_workspace_bet(saved:&mut Map<String,Value>,patch:&Map<String,Value>){
    if let Some(bet)=patch.get("mora_bet"){
        saved.insert(WORKSPACE_BET_APPROVAL.into(),bet.clone());
    }
}

pub(super) fn discard_replaced_workspace_bet(saved: &mut Map<String, Value>, patch: &Map<String, Value>) {
    if patch.get("mora_bet").is_some_and(|bet| saved.get("mora_bet") != Some(bet)) {
        saved.remove(WORKSPACE_BET_APPROVAL);
    }
}

pub(super) fn strip_preset_authority(row: &mut Map<String, Value>) {
    row.remove(WORKSPACE_BET_APPROVAL);
}

pub(super) fn workspace_bet(saved:Option<&Map<String,Value>>)->u64{
    saved.and_then(|saved|{
        let bet=saved.get("mora_bet")?;
        if saved.get(WORKSPACE_BET_APPROVAL)!=Some(bet){return None;}
        bet.as_u64().filter(|bet|*bet<=4)
    }).unwrap_or(0)
}
fn effective_saved(saved:&Value,workspace_bet_guard:bool)->Result<Value>{
    if !workspace_bet_guard{return Ok(saved.clone());}
    crate::labyrinth::Options::parse(Some(saved))?;
    let mut options=saved.as_object().cloned().unwrap_or_default();
    options.insert("mora_bet".into(),json!(workspace_bet(saved.as_object())));
    Ok(Value::Object(options))
}

fn bad()->String {"Original labyrinth source/account settings changed".into()}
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
        let local_lock=if let Some(binding)=&document.local_workspace {
            let directory=source.as_ref().ok_or_else(bad)?;
            if checked(store.local_workspace_path())?.as_path()!=directory.path() {return Err(bad());}
            Some(checked(binding.retain_lock(directory))?)
        }else{None};
        let options=document.params.get("labyrinth").cloned().unwrap_or_else(||json!({}));
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,options,document}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn configured_options(&self)->Result<Value>{effective_saved(self.options(),self.is_local_workspace())}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(crate) fn check_workspace_owner(&self,owner:&recruit::LegacyCustody)->Result<()> {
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
        match &self.0.parent {Some(directory)=>checked(directory.recheck())?,None=>checked(source_files::absent(parent))?}
        checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        if let Some(source)=&self.0.source {
            source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;
            if let Some(lock)=&self.0.local_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        publication::check_clear(&self.0.protected_path)?;
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"labyrinth":self.0.options,"grantsWire":false})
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labyrinth_local_workspace_creation_preserves_a_saved_wager_and_does_not_enable_the_default() {
        for wager in [None, Some(4)] {
            let root = tempfile::tempdir().unwrap();
            let store = Store::new(root.path().join("settings.protected"));
            let before = match wager {
                Some(value) => store.save_task(None, "labyrinth", json!({"mora_bet":value})).unwrap(),
                None => store.snapshot().unwrap(),
            };
            let expected = wager.unwrap_or(0);
            assert_eq!(before.params["labyrinth"]["mora_bet"], expected);
            let after = store.create_local_workspace(before.revision.as_deref()).unwrap();
            let mut expected_params = before.params.clone();
            // A new local source has not confirmed any shop purchase plan.
            for task in ["blackshop", "exchange", "helper", "mallbuy", "mallbuy_daily"] {
                expected_params.get_mut(task).unwrap()["dry_run"] = json!(true);
            }
            assert_eq!(after.params, expected_params);
            let source = store.legacy_source().unwrap().unwrap();
            let original = Original::capture(&store, after.revision.as_deref(), Some(&source)).unwrap();
            assert_eq!(original.configured_options().unwrap()["mora_bet"], expected);
            assert!(!source.join("diamond_spending.sqlite3").exists());
        }
    }

    #[test]
    fn labyrinth_parameter_preset_only_applies_preferences_not_wager_approval() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let initial = store.create_local_workspace(None).unwrap();
        let saved = store.save_task(initial.revision.as_deref(), "labyrinth", json!({
            "mora_bet": 1, "open_chests": false,
        })).unwrap();
        assert_eq!(saved.params["labyrinth"]["mora_bet"], 1);
        let preset = store.save_parameter_preset(saved.revision.as_deref(), "Maze", "labyrinth", json!({
            "mora_bet": 4, "open_chests": true,
        })).unwrap();
        let keys = ["labyrinth".into()];
        let applied = store.apply_parameter_preset_scope(
            preset.revision.as_deref(), "parameters:Maze", &keys,
        ).unwrap();
        assert_eq!(applied.changed_tasks, 1);
        assert_eq!(applied.settings.params["labyrinth"]["open_chests"], true);
        assert_eq!(applied.settings.params["labyrinth"]["mora_bet"], 0);
        assert_eq!(applied.settings.selected, initial.selected);
        let source = store.local_workspace_path().unwrap();
        let original = Original::capture(&store, applied.settings.revision.as_deref(), Some(&source)).unwrap();
        assert_eq!(original.options()["mora_bet"], 4);
        assert!(original.options().get(WORKSPACE_BET_APPROVAL).is_none());
        assert_eq!(original.configured_options().unwrap()["mora_bet"], 0);
        assert!(!original.journal_path().exists());
        drop(original);

        let manual = store.save_task(applied.settings.revision.as_deref(), "labyrinth", json!({
            "mora_bet": 4,
        })).unwrap();
        assert_eq!(manual.params["labyrinth"]["mora_bet"], 4);
        let repeated = store.apply_parameter_preset_scope(
            manual.revision.as_deref(), "parameters:Maze", &keys,
        ).unwrap();
        assert_eq!(repeated.changed_tasks, 0);
        assert_eq!(repeated.settings.revision, manual.revision);
        assert_eq!(repeated.settings.params["labyrinth"]["mora_bet"], 4);
        let reset = store.reset_task_parameter_defaults(repeated.settings.revision.as_deref()).unwrap();
        assert_eq!(reset.settings.params["labyrinth"]["mora_bet"], 0);
    }

    #[test]
    fn labyrinth_daily_preset_strips_wager_approval_and_undo_restores_original() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let initial = store.create_local_workspace(None).unwrap();
        let approved = store.save_task(initial.revision.as_deref(), "labyrinth", json!({"mora_bet": 4})).unwrap();
        let preset = store.save_preset(approved.revision.as_deref(), "Maze".into()).unwrap();
        let key = preset.presets.iter().find(|(_, preset)| preset.name == "Maze").unwrap().0;
        let raw = read(&store.path).unwrap();
        let document = decode(raw.as_deref().map(Vec::as_slice)).unwrap();
        assert!(document.presets[key].params["labyrinth"].get(WORKSPACE_BET_APPROVAL).is_none());
        let old_preset = store.update(preset.revision.as_deref(), |document| {
            document.presets.get_mut(key).unwrap().params.get_mut("labyrinth").unwrap()
                [WORKSPACE_BET_APPROVAL] = json!(4);
            Ok(())
        }).unwrap();
        let previous = store.save_task(old_preset.revision.as_deref(), "labyrinth", json!({"mora_bet": 1})).unwrap();
        let applied = store.apply_preset(previous.revision.as_deref(), key).unwrap();
        assert_eq!(applied.params["labyrinth"]["mora_bet"], 0);
        let reverted = store.revert_preset(applied.revision.as_deref()).unwrap();
        assert_eq!(reverted.params["labyrinth"]["mora_bet"], 1);
    }

    #[test]
    fn labyrinth_local_workspace_refuses_missing_or_replaced_owner_lock() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("settings.protected"));
        let saved=store.create_local_workspace(None).unwrap();
        let source=store.local_workspace_path().unwrap();
        let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
        let lock=source.join("unattended.lock");
        fs::rename(&lock,source.join("prior.lock")).unwrap();
        let identity=crate::spending::identity("maze-local","gjx",7,"ns_300").unwrap();
        let aliases=std::collections::BTreeSet::from([identity]);
        assert!(super::super::labyrinth_legacy::LegacyOrigin::capture(&original,aliases.clone()).is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(original.current().is_err());
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(super::super::labyrinth_legacy::LegacyOrigin::capture(&original,aliases).is_err());
        assert!(!original.journal_path().exists());
    }
}

