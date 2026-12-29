//! Original gemrealm preference/source custody only; never wire or financial authority.
use super::source_files::{Directory, SourceFile, CONFIGS};
use super::*;
use std::sync::Arc;

fn bad() -> String {
    "Original gemrealm source/account settings changed".into()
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
        eprintln!("[gemrealm-settings-refusal] point={point} error={error:?}");
    }
    #[cfg(not(all(test, windows)))]
    let _ = point;
    result
}
struct Held {
    document: Document,
    protected_path: PathBuf,
    parent: Option<Directory>,
    protected: Option<SourceFile>,
    revision: Option<String>,
    source: Option<Directory>,
    configs: BTreeMap<String, Option<SourceFile>>,
    care: Value,
    options: Value,
    extras: BTreeMap<String, Option<SourceFile>>,
    bindings: Arc<owned_role_bindings::Bindings>,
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
            if !any && document.local_workspace.is_none() {
                return Err(bad());
            }
            checked(source_files::verify_source_configs(&document, &directory, &configs))?;
            Some(directory)
        } else {
            if !document.archive.is_empty() {
                return Err(bad());
            }
            None
        };
        let options = json!({"gemrealm":document.params.get("gemrealm").cloned().unwrap_or_else(||json!({}))});
        let care = document.care.clone();
        let mut extras = BTreeMap::new();
        if let Some(directory) = &source {
            for name in ["whitelist.json", "all_roles.json", "accounts_saved.json"] {
                if name == "whitelist.json" && backup_store::restored_whitelist(&document).is_some() {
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
        let workspace_lock = checked(local_workspace::retain_task_lock(store, &document, source.as_ref()))?;
        let original = Self(Arc::new(Held {
            document,
            protected_path: path,
            parent,
            protected,
            revision,
            source,
            configs,
            care,
            options,
            extras,
            bindings,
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
            "source":self.source(),"gemrealm":self.0.options,"whitelistSha256":backup_store::whitelist_hash(backup_store::restored_whitelist(&self.0.document),self.0.extras.get("whitelist.json").and_then(Option::as_ref)),"allRolesSha256":self.0.extras.get("all_roles.json").and_then(Option::as_ref).map(|f|f.mark().hash()),"accountsSavedSha256":self.0.extras.get("accounts_saved.json").and_then(Option::as_ref).map(|f|f.mark().hash()),"careProfile":self.0.care,"grantsWire":false})
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent gift journal into existence.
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
                .create(!self.is_local_workspace())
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

impl Original {
    pub(crate) fn care(&self) -> &Value {
        &self.0.care
    }
    pub(crate) fn allowed(&self, target: &Value) -> Result<bool> {
        self.current()?;
        let parse = |key: &str| {
            self.0
                .extras
                .get(key)
                .and_then(Option::as_ref)
                .map(|f| serde_json::from_slice::<Value>(f.raw()).map_err(|_| bad()))
                .transpose()
        };
        let accounts = self.0.bindings.with_gemrealm_roles(parse("accounts_saved.json")?)?;
        let whitelist = backup_store::effective_whitelist(
            backup_store::restored_whitelist(&self.0.document),
            self.0.extras.get("whitelist.json").and_then(Option::as_ref),
        )?;
        let protected = crate::gemrealm::targets::protected(
            target,
            accounts.as_ref(),
            parse("all_roles.json")?.as_ref(),
            whitelist.as_deref(),
        )?;
        self.current()?;
        Ok(!protected)
    }
}

#[path = "gemrealm_source_record.rs"]
pub(crate) mod source_record;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemrealm_local_workspace_refuses_missing_or_replaced_owner_lock() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.create_local_workspace(None).unwrap();
        let source = store.local_workspace_path().unwrap();
        let bindings = owned_role_bindings::Bindings::capture(&store).unwrap();
        let original = Original::capture(&store, saved.revision.as_deref(), Some(&source), bindings.clone()).unwrap();
        let owner_lock = source.join("unattended.lock");
        fs::rename(&owner_lock, source.join("prior.lock")).unwrap();
        assert!(original.current().is_err());
        assert!(original.mutation_lease().is_err());
        assert!(!owner_lock.exists());
        fs::File::create(&owner_lock).unwrap();
        assert!(Original::capture(&store, saved.revision.as_deref(), Some(&source), bindings).is_err());
        assert!(original.current().is_err());
        assert!(!original.journal_path().exists());
    }
}
