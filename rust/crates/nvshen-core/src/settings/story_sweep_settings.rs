//! Retained original settings and archive custody, without mutation authority.
use super::source_files::{Directory, SourceFile, CONFIGS};
use super::*;
use std::sync::Arc;
fn bad() -> String {
    "Original sweep source/settings changed".into()
}
fn checked<T>(v: std::result::Result<T, impl std::fmt::Display>) -> Result<T> {
    v.map_err(|_| bad())
}
struct Held {
    path: PathBuf,
    parent: Option<Directory>,
    protected: Option<SourceFile>,
    revision: Option<String>,
    source: Option<Directory>,
    configs: BTreeMap<String, Option<SourceFile>>,
    local_lock: Option<SourceFile>,
    options: Value,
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
        let revision = protected.as_ref().map(|f| digest(f.raw()));
        if revision.as_deref() != expected {
            return Err(bad());
        }
        let document = if let Some(file) = &protected {
            let text = checked(std::str::from_utf8(file.raw()))?;
            let plain = checked(credentials::unprotect(text))?;
            checked(serde_json::from_value::<Document>(checked(
                source_files::object(&plain),
            )?))?
        } else {
            default_document()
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
            let dir = checked(Directory::capture(source))?;
            let mut any = false;
            for name in CONFIGS {
                let file_path = source.join(name);
                publication::check_clear(&file_path)?;
                let file = checked(SourceFile::capture(&file_path, MAX_BYTES as u64))?;
                any |= file.is_some();
                configs.insert(name.into(), file);
            }
            checked(source_files::verify_source_configs(&document, &dir, &configs))?;
            if !any && document.local_workspace.is_none() {
                return Err(bad());
            }
            Some(dir)
        } else {
            if !document.archive.is_empty() {
                return Err(bad());
            }
            None
        };
        let local_lock = if let Some(binding) = &document.local_workspace {
            let directory = source.as_ref().ok_or_else(bad)?;
            if checked(store.local_workspace_path())?.as_path() != directory.path() {
                return Err(bad());
            }
            Some(checked(binding.retain_lock(directory))?)
        } else {
            None
        };
        let options = document
            .params
            .get("sweep")
            .cloned()
            .unwrap_or(Value::Null);
        let original = Self(Arc::new(Held {
            path,
            parent,
            protected,
            revision,
            source,
            configs,
            local_lock,
            options,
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
        self.0.local_lock.is_some()
    }
    pub(crate) fn check_workspace_owner(&self, owner: &recruit::LegacyCustody) -> Result<()> {
        if let Some(lock) = &self.0.local_lock {
            let directory = self.0.source.as_ref().ok_or_else(bad)?;
            if !owner.matches_workspace(directory, lock) {
                return Err(bad());
            }
            self.current()?;
        }
        Ok(())
    }
    pub(crate) fn journal_path(&self) -> PathBuf {
        self.source()
            .unwrap_or_else(|| self.0.path.parent().expect("absolute settings parent"))
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self) -> Result<()> {
        if !self.0.path.is_absolute()
            || self.0.protected.as_ref().map(|f| f.mark().hash()) != self.0.revision.as_deref()
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn current(&self) -> Result<()> {
        self.original()?;
        publication::check_clear(&self.0.path)?;
        let parent = self.0.path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            source_files::recheck_protected_pair235(directory,&self.0.path,self.0.protected.as_ref(),bad,|| {
                self.check_source()
            })?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.path,self.0.protected.as_ref()))?;
            self.check_source()?;
            checked(source_files::recheck_file(&self.0.path,self.0.protected.as_ref()))?;
            publication::check_clear(&self.0.path)?;
        }
        Ok(())
    }
    fn check_source(&self) -> Result<()> {
        if let Some(source) = &self.0.source {
            source_files::recheck_configs_with_source_error223(source, &self.0.configs, bad)?;
            if let Some(lock) = &self.0.local_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        Ok(())
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"settingsPath":self.0.path,"settingsRevision":self.0.revision,
        "source":self.source(),"sweep":self.0.options,"grantsWire":false})
    }
}

/// Same real settings.lock as Store::update_checked, held only for a mutation.
pub(crate) struct MutationLease {file:SourceFile}
impl MutationLease {pub(crate) fn current(&self)->Result<()> {checked(self.file.recheck())}}
impl Original {
    pub(crate) fn mutation_lease(&self)->Result<MutationLease> {
        self.current()?;
        if self.source().is_none() {return Err("副本掃蕩需要本机工作区或已接入的旧版资料".into());}
        let path=self.0.path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let file=checked(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path))?;drop(file);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let lease=MutationLease {file};lease.current()?;self.current()?;Ok(lease)
    }
}
// W now provides this original no-create/create-new owner. Reuse it exactly.
pub(crate) use super::recruit::DeferredJournalCustody as DeferredJournal;
pub(crate) use super::source_files::{LegacyStoryReceipt,StoryRootCustody,validate_story_receipt_evidence};
