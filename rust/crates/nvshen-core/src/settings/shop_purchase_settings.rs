//! Original shop_purchase preference/source custody only; never wire or financial authority.
use super::source_files::{Directory, SourceFile, CONFIGS};
use super::*;
use std::sync::Arc;

const TASKS: [&str; 3] = ["exchange", "mallbuy", "mallbuy_daily"];
pub(super) const WORKSPACE_PURCHASE: &str = "_workspace_shop_purchase";

fn plan_digest(task: &str, row: &Map<String, Value>) -> Result<String> {
    let mut plan = row.clone();
    plan.remove(WORKSPACE_PURCHASE);
    let raw = checked(serde_json::to_vec(&(task, plan)))?;
    Ok(digest(&raw))
}

pub(super) fn is_workspace_shop(document: &Document, task: &str) -> bool {
    document.local_workspace.is_some() && (TASKS.contains(&task) || matches!(task,"helper"|"blackshop"))
}

pub(super) fn workspace_purchase_saved(document: &Document, task: &str) -> bool {
    is_workspace_shop(document, task)
        && document.params.get(task).and_then(Value::as_object).is_some_and(|row| {
            row.get("dry_run") == Some(&Value::Bool(false))
                && plan_digest(task, row).ok().is_some_and(|current| {
                    row.get(WORKSPACE_PURCHASE).and_then(Value::as_str) == Some(current.as_str())
                })
        })
}

pub(super) fn workspace_preview(document: &Document, task: &str) -> Option<Value> {
    (is_workspace_shop(document, task)
        && document.params.get(task).and_then(|row| row.get("dry_run")).is_none_or(Value::is_boolean))
        .then(|| json!(!workspace_purchase_saved(document, task)))
}

pub(super) fn discard_stale_workspace_purchase(document: &mut Document, task: &str) {
    if is_workspace_shop(document, task) && !workspace_purchase_saved(document, task) {
        if let Some(row) = document.params.get_mut(task).and_then(Value::as_object_mut) {
            row.remove(WORKSPACE_PURCHASE);
        }
    }
}

pub(super) fn record_workspace_purchase(
    document: &mut Document, task: &str, patch: &Map<String, Value>, previously_saved: bool,
) -> Result<()> {
    if is_workspace_shop(document, task) {
        let row = document.params.get_mut(task).and_then(Value::as_object_mut).ok_or_else(bad)?;
        row.remove(WORKSPACE_PURCHASE);
        if row.get("dry_run") == Some(&Value::Bool(false))
            && (previously_saved || patch.get("dry_run") == Some(&Value::Bool(false)))
        {
            let confirmed = plan_digest(task, row)?;
            row.insert(WORKSPACE_PURCHASE.into(), Value::String(confirmed));
        }
    }
    Ok(())
}

pub(super) fn effective_workspace_plan(document:&Document,task:&str)->Value {
    let mut row = document.params.get(task).cloned().unwrap_or(Value::Null);
    if let Some(dry) = workspace_preview(document, task) {
        // Only the shop parser accepts additional empty sentinels.
        if row.is_null() || TASKS.contains(&task)
            && (row == json!(false) || row == json!(0) || row == json!("") || row == json!([])) {
            row = json!({});
        }
        if let Some(row) = row.as_object_mut() {
            row.remove(WORKSPACE_PURCHASE);
            row.insert("dry_run".into(), dry);
        }
    }
    row
}

fn options(document: &Document) -> Value {
    Value::Object(TASKS.into_iter().map(|task| (task.into(),effective_workspace_plan(document,task))).collect())
}

fn bad() -> String {
    "Original shop_purchase source/account settings changed".into()
}
fn checked<T>(value: std::result::Result<T, impl std::fmt::Display>) -> Result<T> {
    value.map_err(|_| bad())
}
// Return the same original error; never inspect successful file/guard objects.
fn observed<T, E: std::fmt::Debug>(
    point: &'static str,
    result: std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    #[cfg(all(test, windows))]
    if let Err(error) = &result {
        eprintln!("[shop_purchase-settings-refusal] point={point} error={error:?}");
    }
    #[cfg(not(all(test, windows)))]
    let _ = point;
    result
}
struct Held {
    protected_path: PathBuf,
    parent: Option<Directory>,
    protected: Option<SourceFile>,
    revision: Option<String>,
    source: Option<Directory>,
    configs: BTreeMap<String, Option<SourceFile>>,
    options: Value,
    workspace_lock: Option<SourceFile>,
    workspace_policy: Option<recruit_policy::Captured>,
    extras: BTreeMap<String, Option<SourceFile>>,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>);
impl Original {
    pub(crate) fn capture(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        publication::check_clear(&store.path)?;
        let path = checked(std::path::absolute(&store.path))?;
        let parent = checked(Directory::optional(path.parent().ok_or_else(bad)?))?;
        let protected = checked(SourceFile::capture(&path, MAX_BYTES as u64))?;
        let revision = protected.as_ref().map(|file| digest(file.raw()));
        if revision.as_deref() != expected {
            return Err(bad());
        }
        let document = match protected.as_ref() {
            Some(file) => {
                let text = checked(std::str::from_utf8(file.raw()))?;
                let plain = checked(credentials::unprotect(text))?;
                checked(serde_json::from_value::<Document>(checked(
                    source_files::object(&plain),
                )?))?
            }
            None => default_document(),
        };
        view(document.clone(), revision.clone())?;
        if document.legacy_source.as_deref() != source {
            return Err(bad());
        }
        let mut configs = BTreeMap::new();
        let source = if let Some(source) = source {
            if !source.is_absolute() || checked(source.canonicalize())?.as_path() != source {
                return Err(bad());
            }
            let directory = checked(Directory::capture(source))?;
            let mut any = false;
            for name in CONFIGS {
                let path = source.join(name);
                publication::check_clear(&path)?;
                let file = checked(SourceFile::capture(&path, MAX_BYTES as u64))?;
                any |= file.is_some();
                configs.insert(name.into(), file);
            }
            checked(source_files::verify_source_configs(&document, &directory, &configs))?;
            if !any && document.local_workspace.is_none() {
                return Err(bad());
            }
            Some(directory)
        } else {
            if !document.archive.is_empty() {
                return Err(bad());
            }
            None
        };
        let workspace_lock = checked(local_workspace::retain_task_lock(store, &document, source.as_ref()))?;
        let workspace_policy=workspace_lock.as_ref()
            .map(|_|recruit_policy::Captured::capture(&document,&path,revision.as_deref()))
            .transpose()?;
        let options = options(&document);
        let mut extras = BTreeMap::new();
        if let Some(directory) = &source {
            for name in ["accounts_saved.json"] {
                let file = checked(SourceFile::capture(
                    &directory.path().join(name),
                    MAX_BYTES as u64,
                ))?;
                if let Some(file) = &file {
                    if name == "accounts_saved.json" {
                        serde_json::from_slice::<Value>(file.raw()).map_err(|_| bad())?;
                    } else {
                        source_files::object(file.raw())?;
                    }
                }
                extras.insert(name.into(), file);
            }
        }
        let original = Self(Arc::new(Held {
            protected_path: path,
            parent,
            protected,
            revision,
            source,
            configs,
            options,
            workspace_lock,
            workspace_policy,
            extras,
        }));
        original.current()?;
        Ok(original)
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn options(&self) -> &Value {
        &self.0.options
    }
    pub(crate) fn source(&self) -> Option<&Path> {
        self.0.source.as_ref().map(Directory::path)
    }
    pub(crate) fn is_local_workspace(&self) -> bool {
        self.0.workspace_lock.is_some()
    }
    pub(crate) fn workspace_spending_policy(&self, identity:&str) -> Result<crate::spending::Policy> {
        let saved=self.0.workspace_policy.as_ref().ok_or_else(bad)?;
        let origin=saved.select(identity)?
            .filter(|origin|origin.kind()==recruit_policy::OriginKind::ExplicitGuiSave)
            .ok_or("商城付费项需要当前角色适用的已保存钻石预算")?;
        Ok(origin.policy().clone())
    }
    fn current_source(&self) -> Result<()> {
        if let Some(source) = &self.0.source {
            observed(
                "original-source-configs",
                source_files::recheck_configs_with_source_error223(source, &self.0.configs, bad),
            )?;
            if let Some(lock) = &self.0.workspace_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        Ok(())
    }
    pub(crate) fn journal_path(&self) -> PathBuf {
        self.source()
            .unwrap_or_else(|| {
                self.0
                    .protected_path
                    .parent()
                    .expect("captured absolute parent")
            })
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self) -> Result<()> {
        if !self.0.protected_path.is_absolute()
            || self.0.protected.as_ref().map(|file| file.mark().hash())
                != self.0.revision.as_deref()
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn current(&self) -> Result<()> {
        observed("original-identity", self.original())?;
        publication::check_clear(&self.0.protected_path)?;
        let parent = self.0.protected_path.parent().ok_or_else(bad)?;
        if let Some(directory) = &self.0.parent {
            observed(
                "original-protected-pair",
                source_files::recheck_protected_pair235(
                    directory,
                    &self.0.protected_path,
                    self.0.protected.as_ref(),
                    bad,
                    || self.current_source(),
                ),
            )?;
        } else {
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(
                &self.0.protected_path,
                self.0.protected.as_ref(),
            ))?;
            self.current_source()?;
            checked(source_files::recheck_file(
                &self.0.protected_path,
                self.0.protected.as_ref(),
            ))?;
        }
        publication::check_clear(&self.0.protected_path)?;
        if let Some(directory) = &self.0.source {
            for (name, file) in &self.0.extras {
                checked(source_files::recheck_file(
                    &directory.path().join(name),
                    file.as_ref(),
                ))?;
            }
        }
        Ok(())
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"shop_purchase":self.0.options,"grantsWire":false})
    }
}

#[cfg(all(test, windows))]
#[test]
fn purchase_local_workspace_presets_cannot_grant_or_expand_saved_purchase() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::new(temp.path().join("settings.protected"));
    let task = "mallbuy_daily";
    let selection = [task.to_owned()];
    let initial = store.create_local_workspace(None).unwrap();
    let preset = store.save_parameter_preset(initial.revision.as_deref(), "Paid", task,
        json!({"dry_run":false,"allow_diamonds":true,"max_diamonds":25})).unwrap();
    let applied = store.apply_parameter_preset_scope(preset.revision.as_deref(),
        &format!("{PARAMETER_PRESET_PREFIX}Paid"), &selection).unwrap().settings;
    assert_eq!(applied.params[task]["dry_run"], true);
    let options = |revision: Option<&str>| {
        let source = store.legacy_source().unwrap().unwrap();
        let original = Original::capture(&store, revision, Some(&source)).unwrap();
        crate::shop_purchase::Options::for_task(task, original.options().get(task)).unwrap()
    };
    assert!(!options(applied.revision.as_deref()).writes());
    let confirmed = store.save_task(applied.revision.as_deref(), task,
        json!({"dry_run":false,"max_diamonds":0})).unwrap();
    assert_eq!(confirmed.params[task]["dry_run"], false);
    assert!(confirmed.params[task].get(WORKSPACE_PURCHASE).is_none());
    assert!(options(confirmed.revision.as_deref()).writes());
    let expanded = store.apply_parameter_preset_scope(confirmed.revision.as_deref(),
        &format!("{PARAMETER_PRESET_PREFIX}Paid"), &selection).unwrap().settings;
    assert_eq!(expanded.params[task]["max_diamonds"], 25);
    assert_eq!(expanded.params[task]["dry_run"], true);
    assert!(!options(expanded.revision.as_deref()).writes());
}

#[cfg(all(test, windows))]
#[test]
fn purchase_local_workspace_helper_and_blackshop_defaults_require_a_direct_save() {
    let temp=tempfile::tempdir().unwrap();
    let store=Store::new(temp.path().join("settings.protected"));
    let mut saved=store.create_local_workspace(None).unwrap();
    let selected=vec!["helper".to_owned(),"blackshop".to_owned()];
    for task in &selected {
        assert_eq!(saved.params[task]["dry_run"],true);
        saved=store.save_task(saved.revision.as_deref(),task,json!({"dry_run":false})).unwrap();
        assert_eq!(saved.params[task]["dry_run"],false);
        saved=store.save_parameter_preset(saved.revision.as_deref(),"Execute",task,
            json!({"dry_run":false})).unwrap();
        assert_eq!(saved.params[task]["dry_run"],false);
        saved=store.save_task(saved.revision.as_deref(),task,json!({"dry_run":true})).unwrap();
    }
    let result=store.apply_parameter_preset_scope(saved.revision.as_deref(),
        &format!("{PARAMETER_PRESET_PREFIX}Execute"),&selected).unwrap();
    for task in &selected {
        assert_eq!(result.settings.params[task]["dry_run"],true);
        assert!(result.settings.params[task].get(WORKSPACE_PURCHASE).is_none());
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent purchase journal into existence.
pub(crate) struct MutationSettingsLease {
    file: SourceFile,
    workspace_lock: Option<SourceFile>,
}
impl MutationSettingsLease {
    pub(crate) fn current(&self) -> Result<()> {
        checked(self.file.recheck())?;
        if let Some(lock) = &self.workspace_lock {
            checked(lock.recheck())?;
            checked(lock.diagnostic_raw())?;
        }
        Ok(())
    }
}
impl Original {
    pub(crate) fn mutation_lease(&self) -> Result<MutationSettingsLease> {
        self.current()?;
        let path = self.0.protected_path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let created = checked(
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(self.0.workspace_lock.is_none())
                .truncate(false)
                .open(&path),
        )?;
        drop(created);
        let file = checked(SourceFile::capture(&path, 4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let workspace_lock = self.0.workspace_lock.as_ref().map(|lock| {
            checked(local_workspace::lease_task_lock(self.0.source.as_ref().ok_or_else(bad)?, lock))
        }).transpose()?;
        let lease = MutationSettingsLease { file, workspace_lock };
        lease.current()?;
        self.current()?;
        Ok(lease)
    }
}
