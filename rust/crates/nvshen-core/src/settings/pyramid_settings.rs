//! Retained original settings and archive custody, without mutation authority.
use super::source_files::{Directory, SourceFile, CONFIGS};
use super::*;
use std::sync::Arc;
fn bad() -> String {
    "Original pyramid source/settings changed".into()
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
        Self::capture_source(store, expected, source, false)
    }
    pub(crate) fn capture_for_local_group(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        Self::capture_source(store, expected, source, true)
    }
    fn capture_source(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
        local: bool,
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
        if document.legacy_source.as_deref() != source || document.local_workspace.is_some() != local {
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
            if !any && !local {
                return Err(bad());
            }
            checked(source_files::verify_source_configs(&document, &dir, &configs))?;
            Some(dir)
        } else {
            if !document.archive.is_empty() {
                return Err(bad());
            }
            None
        };
        let local_lock = checked(local_workspace::retain_task_lock(store, &document, source.as_ref()))?;
        let options = document
            .params
            .get("actclaim")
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
        let source = self.0.source.as_ref().ok_or_else(bad)?;
        let lock = self.0.local_lock.as_ref().ok_or_else(bad)?;
        if !owner.matches_workspace(source, lock) { return Err(bad()); }
        self.current()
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
            source_files::recheck_protected_pair235(directory,&self.0.path,self.0.protected.as_ref(),bad,||self.current_source())?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.path,self.0.protected.as_ref()))?;
            self.current_source()?;
            checked(source_files::recheck_file(&self.0.path,self.0.protected.as_ref()))?;
            publication::check_clear(&self.0.path)?;
        }
        Ok(())
    }
    fn current_source(&self) -> Result<()> {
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
    /// Immutable equality proof only. The caller must run the parent current
    /// physical bracket every time; this result grants no retained freshness.
    pub(in crate::settings) fn require_festival_capture(
        &self, path:&Path, parent:Option<&Directory>, protected:Option<&SourceFile>,
        revision:Option<&str>, source:Option<&Directory>,
        configs:&BTreeMap<String,Option<SourceFile>>, lock:Option<&SourceFile>, tasks:&Value,
    )->Result<()> {
        self.original()?;
        let same_directory=|left:Option<&Directory>,right:Option<&Directory>|match(left,right){
            (None,None)=>true,(Some(a),Some(b))=>a.path()==b.path()&&a.id()==b.id(),_=>false,
        };
        let same_file=|left:Option<&SourceFile>,right:Option<&SourceFile>|match(left,right){
            (None,None)=>true,(Some(a),Some(b))=>a.mark()==b.mark()&&a.raw()==b.raw(),_=>false,
        };
        if self.0.path!=path||self.0.revision.as_deref()!=revision
            ||!same_directory(self.0.parent.as_ref(),parent)
            ||!same_file(self.0.protected.as_ref(),protected)
            ||!same_directory(self.0.source.as_ref(),source)
            ||!same_file(self.0.local_lock.as_ref(),lock)
            ||self.0.configs.len()!=configs.len()
            ||self.0.configs.iter().any(|(name,file)|configs.get(name).is_none_or(|other|!same_file(file.as_ref(),other.as_ref())))
            ||&self.0.options!=tasks.get("actclaim").unwrap_or(&Value::Null) {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"settingsPath":self.0.path,"settingsRevision":self.0.revision,
        "source":self.source(),"actclaim":self.0.options,"grantsWire":false})
    }
}

/// Same real settings.lock as Store::update_checked, held only for a mutation.
pub(crate) struct MutationLease {file:SourceFile}
impl MutationLease {pub(crate) fn current(&self)->Result<()> {checked(self.file.recheck())}}
impl Original {
    pub(crate) fn mutation_lease(&self)->Result<MutationLease> {
        self.current()?;
        if self.source().is_none() {return Err("首次免费祈願执行需要原导入来源".into());}
        let path=self.0.path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let file=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(file);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let lease=MutationLease {file};lease.current()?;self.current()?;Ok(lease)
    }
}
// W now provides this original no-create/create-new owner. Reuse it exactly.
pub(crate) use super::recruit::DeferredJournalCustody as DeferredJournal;
pub(crate) use super::source_files::{LegacyPyramidReceipt,PyramidRootCustody,validate_pyramid_receipt_evidence};
