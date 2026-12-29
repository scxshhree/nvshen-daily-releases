//! Current protected options and explicit original spending authority.
use super::*;
use crate::quickbattle::Options;
use source_files::{Directory, SourceFile};
use std::sync::Arc;

pub(super) const WORKSPACE_BUY_50: &str = "_workspace_buy_50";

pub(super) fn workspace_buy_saved(row: Option<&Map<String, Value>>) -> bool {
    row.is_some_and(|row| {
        row.get("buy_50") == Some(&Value::Bool(true))
            && row.get(WORKSPACE_BUY_50) == Some(&Value::Bool(true))
    })
}

pub(super) fn record_workspace_buy(document: &mut Document, patch: &Map<String, Value>) {
    if document.legacy_source.is_some() && document.local_workspace.is_none() {
        return;
    }
    if patch.get("buy_50") == Some(&Value::Bool(true)) {
        if let Some(saved) = document.params.get_mut("fastcombat").and_then(Value::as_object_mut) {
            saved.insert(WORKSPACE_BUY_50.into(), Value::Bool(true));
        }
    }
}

struct Workspace {
    directory: Directory,
    lock: SourceFile,
    policy: Option<recruit_policy::Captured>,
}

#[derive(Clone)]
pub(crate) struct Original {
    store: Store,
    revision: Option<String>,
    source: Option<PathBuf>,
    files: BTreeMap<String, Option<String>>,
    row: Option<Value>,
    options: Options,
    saved_care: Value,
    original_params: Option<Value>,
    original_care: Option<Value>,
    retained_care: bool,
    workspace: Option<Arc<Workspace>>,
}

fn origin_error() -> String {
    "Saved quick-battle options or original explicit spending policy are unavailable".into()
}

fn explicit_policy(care: &Value, identity: &str) -> Result<crate::spending::Policy> {
    if identity.len() != 64
        || !identity
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(origin_error());
    }
    let root = care.as_object().ok_or_else(origin_error)?;
    let profile = match root.get("roles") {
        Some(roles) => roles.as_object().ok_or_else(origin_error)?.get(identity),
        None => None,
    };
    let selected = profile.unwrap_or(care);
    let value = selected
        .as_object()
        .ok_or_else(origin_error)?
        .get("spending")
        .ok_or_else(origin_error)?;
    let policy: crate::spending::Policy =
        serde_json::from_value(value.clone()).map_err(|_| origin_error())?;
    policy.validate().map_err(|_| origin_error())?;
    Ok(policy)
}

impl Original {
    pub(crate) fn capture(
        store: &Store,
        revision: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        let raw = read(&store.path)?;
        let actual = raw.as_ref().map(|bytes| digest(bytes));
        if actual.as_deref() != revision {
            return Err("Original quick-battle revision changed".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        if document.schema != 1 || document.legacy_source.as_deref() != source {
            return Err("Original quick-battle source changed".into());
        }
        let row = document.params.get("fastcombat").cloned();
        let mut options = Options::parse(row.as_ref())?;
        let retained_care = document.archive.contains_key("unattended_settings.json")
            && document.stonedun_import.as_ref().is_some_and(|proof| {
                !proof.config_was_present("unattended_settings.json")
            });
        let mut files = BTreeMap::new();
        let mut originals = BTreeMap::new();
        if let Some(folder) = source {
            TowerPaidOrigin::check_source(folder)?;
            let directory = Directory::capture(folder)?;
            for name in ["task_params.json", "unattended_settings.json"] {
                let path = folder.join(name);
                publication::check_clear(&path)?;
                let file = SourceFile::capture(&path, MAX_BYTES as u64)?;
                let value = source_files::verify_source_config(&document, &directory, name, file.as_ref())
                    .map_err(|_| "Original quick-battle source differs from protected archive")?;
                files.insert(name.into(), file.as_ref().map(|file| file.mark().hash().to_owned()));
                originals.insert(name, value);
            }
            directory.recheck()?;
        }
        let workspace = if document.local_workspace.is_some() {
            let directory = Directory::capture(source.ok_or_else(origin_error)?)?;
            let lock = local_workspace::retain_task_lock(store, &document, Some(&directory))?
                .ok_or_else(origin_error)?;
            options.buy_50 = workspace_buy_saved(row.as_ref().and_then(Value::as_object));
            let policy = if options.writes() && options.buy_50 {
                let path = std::path::absolute(&store.path).map_err(|_| origin_error())?;
                Some(recruit_policy::Captured::capture(&document, &path, revision)?)
            } else {
                None
            };
            Some(Arc::new(Workspace { directory, lock, policy }))
        } else {
            None
        };
        if read(&store.path)?.as_ref().map(|bytes| digest(bytes)) != actual {
            return Err("Original quick-battle settings changed during capture".into());
        }
        Ok(Self {
            store: store.clone(),
            revision: actual,
            source: source.map(Path::to_path_buf),
            files,
            row,
            options,
            saved_care: document.care,
            original_params: originals.remove("task_params.json").flatten(),
            original_care: originals.remove("unattended_settings.json").flatten(),
            retained_care,
            workspace,
        })
    }

    pub(crate) fn options(&self) -> &Options {
        &self.options
    }

    pub(crate) fn permits_nonpaid_without_budget(&self) -> bool {
        self.is_local_workspace() || self.retained_care
    }

    pub(crate) fn policy(&self, identity: &str) -> Result<Option<crate::spending::Policy>> {
        self.recheck()?;
        if self.options.times == 0 || self.options.dry || !self.options.buy_50 {
            return Ok(None);
        }
        if let Some(workspace) = &self.workspace {
            let budget = workspace.policy.as_ref().ok_or_else(origin_error)?
                .select(identity)?
                .filter(|origin| origin.kind() == recruit_policy::OriginKind::ExplicitGuiSave)
                .map(|origin| origin.policy().clone());
            let price = u64::from(crate::quickbattle::PAID_COST);
            return Ok(budget.filter(|policy| policy.day_limit >= price
                && policy.categories.get("quickbattle").is_some_and(|amount| *amount >= price)));
        }
        self.source.as_ref().ok_or_else(origin_error)?;
        let row = self
            .row
            .as_ref()
            .filter(|row| row.is_object())
            .ok_or_else(origin_error)?;
        if Options::parse(Some(row))? != self.options {
            return Err(origin_error());
        }
        if self.retained_care {
            return Ok(None);
        }
        let original = explicit_policy(
            self.original_care.as_ref().ok_or_else(origin_error)?,
            identity,
        )?;
        let saved = explicit_policy(&self.saved_care, identity)?;
        if serde_json::to_value(&original).map_err(|_| origin_error())?
            != serde_json::to_value(&saved).map_err(|_| origin_error())?
        {
            return Err("Original and saved quick-battle spending policies differ".into());
        }
        Ok(Some(original))
    }

    pub(crate) fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    pub(crate) fn is_local_workspace(&self) -> bool {
        self.workspace.is_some()
    }

    pub(crate) fn require_workspace_owner(&self, owner: &recruit::LegacyCustody) -> Result<()> {
        let workspace = self.workspace.as_ref().ok_or_else(origin_error)?;
        if !owner.matches_workspace(&workspace.directory, &workspace.lock) {
            return Err(origin_error());
        }
        self.recheck()
    }

    pub(crate) fn evidence(&self) -> Value {
        let mut effective_row = self.row.clone();
        if self.is_local_workspace() {
            effective_row.get_or_insert_with(|| json!({}))["buy_50"] = json!(self.options.buy_50);
        }
        json!({
            "revision":self.revision,
            "sourceHashes":self.files,
            "options":self.options,
            "row":effective_row
        })
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        if let Some(workspace) = &self.workspace {
            workspace.directory.recheck()?;
            workspace.lock.recheck()?;
        }
        let fresh = Self::capture(
            &self.store,
            self.revision.as_deref(),
            self.source.as_deref(),
        )?;
        if fresh.row != self.row
            || fresh.files != self.files
            || fresh.options != self.options
            || fresh.saved_care != self.saved_care
            || fresh.original_params != self.original_params
            || fresh.original_care != self.original_care
            || fresh.retained_care != self.retained_care
        {
            return Err("Original quick-battle row/source changed".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "quickbattle_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[test]
fn quickbattle_partial_import_keeps_options_without_carrying_paid_authority() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(first.join("task_params.json"),
        br#"{"fastcombat":{"times":4,"stop_on_empty":false,"buy_50":true}}"#).unwrap();
    let care = serde_json::to_vec(&care::defaults()).unwrap();
    fs::write(first.join("unattended_settings.json"), &care).unwrap();
    fs::write(second.join("gui_state.json"), br#"{"checked":["fastcombat"]}"#).unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let capture = |saved: &Snapshot| Original::capture(
        &store, saved.revision.as_deref(), store.legacy_source().unwrap().as_deref(),
    );
    let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
    let saved = store.import_folder(None, &first).unwrap();
    assert!(capture(&saved).unwrap().policy(&identity).unwrap().is_some());
    let saved = store.import_folder(saved.revision.as_deref(), &second).unwrap();
    let retained = capture(&saved).unwrap();
    assert_eq!(retained.options().times, 4);
    assert!(!retained.options().stop_on_empty);
    assert!(retained.options().buy_50);
    assert!(retained.policy(&identity).unwrap().is_none());
    assert!(retained.permits_nonpaid_without_budget());
    retained.recheck().unwrap();
    fs::write(second.join("unattended_settings.json"), care).unwrap();
    assert!(retained.recheck().is_err());
    assert!(capture(&saved).is_err());
}

#[cfg(all(test, windows))]
#[test]
fn quickbattle_local_workspace_missing_or_replaced_lock_is_not_recreated() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.create_local_workspace(None).unwrap();
    let source = store.local_workspace_path().unwrap();
    let original = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
    let id = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
    let lock = source.join("unattended.lock");
    fs::rename(&lock, source.join("previous.lock")).unwrap();
    let acquire = || crate::legacy_admission::quickbattle::QuickGuard::acquire_workspace(
        &original, &id, 7, "ns_300");
    assert!(acquire().is_err());
    assert!(!lock.exists());
    fs::File::create(&lock).unwrap();
    assert!(acquire().is_err());
    assert!(original.recheck().is_err());
    assert!(!source.join("quick_battle_receipts").exists());
    assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[cfg(all(test, windows))]
#[test]
fn quickbattle_local_workspace_buy_requires_direct_save_and_explicit_scoped_budget() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let initial = store.create_local_workspace(None).unwrap();
    let source = store.local_workspace_path().unwrap();
    let id = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
    let capture = |snapshot: &Snapshot| {
        Original::capture(&store, snapshot.revision.as_deref(), Some(&source)).unwrap()
    };
    assert_eq!(initial.params["fastcombat"]["buy_50"], false);
    assert!(capture(&initial).policy(&id).unwrap().is_none());

    let zip = BTreeMap::from([(
        "task_params.json".into(),
        serde_json::to_vec(&json!({"fastcombat":{"buy_50":true, "_workspace_buy_50":true}})).unwrap(),
    )]);
    assert!(store.preview_backup_restore(initial.revision.as_deref(), &zip).is_err());
    let preset = store.save_parameter_preset(initial.revision.as_deref(), "Buy", "fastcombat",
        json!({"buy_50":true})).unwrap();
    let (_, key) = parameter_preset_scope::preset_key("Buy").unwrap();
    let preset = store.apply_parameter_preset_scope(preset.revision.as_deref(), &key,
        &["fastcombat".into()]).unwrap().settings;
    assert_eq!(preset.params["fastcombat"]["buy_50"], false);
    assert!(capture(&preset).policy(&id).unwrap().is_none());

    let enabled = store.save_task(preset.revision.as_deref(), "fastcombat",
        json!({"buy_50":true})).unwrap();
    assert_eq!(enabled.params["fastcombat"]["buy_50"], true);
    assert!(capture(&enabled).policy(&id).unwrap().is_none());
    let budget = store.save_care(enabled.revision.as_deref(), None, care::defaults()).unwrap();
    assert_eq!(capture(&budget).policy(&id).unwrap().unwrap().categories["quickbattle"], 50);
    let mut denied = care::defaults();
    denied["spending"]["categories"]["quickbattle"] = json!(0);
    let denied = store.save_care(budget.revision.as_deref(), Some(&id), denied).unwrap();
    assert!(capture(&denied).policy(&id).unwrap().is_none());

    let preset = store.save_preset(denied.revision.as_deref(), "formerly enabled".into()).unwrap();
    let preset_key = preset.presets.iter().find(|(_, value)| value.name == "formerly enabled")
        .map(|(key, _)| key.clone()).unwrap();
    let reset = store.reset_task_parameter_defaults(preset.revision.as_deref()).unwrap().settings;
    assert_eq!(reset.params["fastcombat"]["buy_50"], false);
    let restored = store.apply_preset(reset.revision.as_deref(), &preset_key).unwrap();
    assert_eq!(restored.params["fastcombat"]["buy_50"], false);
    assert!(capture(&restored).policy(&id).unwrap().is_none());
}
