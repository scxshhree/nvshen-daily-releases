//! Original arena_team preference/source custody only; never wire or financial authority.
use super::source_files::{Directory, SourceFile, CONFIGS};
use super::*;
use std::sync::Arc;

fn bad() -> String {
    "Original arena_team source/account settings changed".into()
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
        eprintln!("[arena_team-settings-refusal] point={point} error={error:?}");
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
    extras: BTreeMap<String, Option<SourceFile>>,
    bindings: Arc<owned_role_bindings::Bindings>,
    restored_whitelist: Option<Value>,
    workspace_lock: Option<SourceFile>,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>);
impl Original {
    pub(crate) fn capture(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
        bindings: Arc<owned_role_bindings::Bindings>,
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
        let workspace_lock =
            checked(local_workspace::retain_task_lock(store, &document, source.as_ref()))?;
        let options = json!({"arenateam":document.params.get("arenateam").cloned().unwrap_or(Value::Null),"arenamany":document.params.get("arenamany").cloned().unwrap_or(Value::Null)});
        let restored_whitelist = backup_store::restored_whitelist(&document).cloned();
        let mut extras = BTreeMap::new();
        if let Some(directory) = source.as_ref().filter(|_| workspace_lock.is_none()) {
            for name in ["whitelist.json", "all_roles.json", "accounts_saved.json"] {
                if name == "whitelist.json" && restored_whitelist.is_some() {
                    continue;
                }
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
            extras,
            bindings,
            restored_whitelist,
            workspace_lock,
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
    pub(crate) fn check_workspace_owner(&self, owner: &recruit::LegacyCustody) -> Result<()> {
        if let Some(lock) = &self.0.workspace_lock {
            let source = self.0.source.as_ref().ok_or_else(bad)?;
            if !owner.matches_workspace(source, lock) {
                return Err(bad());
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
        self.0.bindings.current()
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
    pub(crate) fn evidence(&self) -> Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"arena_team":self.0.options,"whitelistSha256":backup_store::whitelist_hash(self.0.restored_whitelist.as_ref(),self.0.extras.get("whitelist.json").and_then(Option::as_ref)),"allRolesSha256":self.0.extras.get("all_roles.json").and_then(Option::as_ref).map(|f|f.mark().hash()),"accountsSavedSha256":self.0.extras.get("accounts_saved.json").and_then(Option::as_ref).map(|f|f.mark().hash()),"grantsWire":false})
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent gift journal into existence.
pub(crate) struct MutationSettingsLease {
    file: SourceFile,
}
impl MutationSettingsLease {
    pub(crate) fn current(&self) -> Result<()> {
        checked(self.file.recheck())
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
                .create(true)
                .truncate(false)
                .open(&path),
        )?;
        drop(created);
        let file = checked(SourceFile::capture(&path, 4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let lease = MutationSettingsLease { file };
        lease.current()?;
        self.current()?;
        Ok(lease)
    }
}

#[path = "arena_team_whitelist.rs"]
mod whitelist;
impl Original {
    pub(crate) fn allowed(&self, target: &Value) -> Result<bool> {
        self.current()?;
        let value = |key: &str| {
            self.0
                .extras
                .get(key)
                .and_then(Option::as_ref)
                .map(|f| source_files::object(f.raw()))
                .transpose()
        };
        let whitelist = backup_store::effective_whitelist(
            self.0.restored_whitelist.as_ref(),
            self.0.extras.get("whitelist.json").and_then(Option::as_ref),
        )?;
        let roles = value("all_roles.json")?;
        let accounts = self
            .0
            .extras
            .get("accounts_saved.json")
            .and_then(Option::as_ref)
            .map(|f| serde_json::from_slice::<Value>(f.raw()).map_err(|_| bad()))
            .transpose()?;
        let accounts = self.0.bindings.with_legacy(accounts)?;
        let result = whitelist::allowed(
            target,
            whitelist.as_deref(),
            roles.as_ref(),
            accounts.as_ref(),
        )?;
        self.current()?;
        Ok(result)
    }
}
