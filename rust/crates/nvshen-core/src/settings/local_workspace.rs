//! App-private task and journal storage, without legacy import provenance.
use super::*;
use source_files::{Directory, FileId, SourceFile};

const LEAF: &str = "legacy";
const LOCK: &str = "unattended.lock";

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Binding {
    directory: FileId,
    lock: FileId,
}

impl Binding {
    fn new(directory: &Directory, lock: &SourceFile) -> Self {
        Self { directory: directory.id().clone(), lock: lock.mark().physical_id().clone() }
    }

    pub(super) fn capture(source: &Path) -> Result<Self> {
        let directory = Directory::capture(source)?;
        let lock = checked_lock(source)?;
        directory.recheck()?;
        Ok(Self::new(&directory, &lock))
    }

    pub(super) fn retain_lock(&self, directory: &Directory) -> Result<SourceFile> {
        let lock = checked_lock(directory.path())?;
        directory.recheck()?;
        if Self::new(directory, &lock) != *self {
            return Err("本机工作区已移动或被替换，原资料未改动".into());
        }
        Ok(lock)
    }
}

fn checked_lock(source: &Path) -> Result<SourceFile> {
    for name in source_files::CONFIGS {
        source_files::absent(&source.join(name))?;
    }
    let lock = SourceFile::capture(&source.join(LOCK), 0)?.ok_or_else(storage_error)?;
    lock.diagnostic_raw()?;
    Ok(lock)
}

pub(super) fn retain_task_lock(
    store: &Store,
    document: &Document,
    source: Option<&Directory>,
) -> Result<Option<SourceFile>> {
    document.local_workspace.as_ref().map(|binding| {
        let source = source.ok_or_else(storage_error)?;
        if store.local_workspace_path()?.as_path() != source.path() {
            return Err(storage_error());
        }
        binding.retain_lock(source)
    }).transpose()
}

pub(super) fn lease_task_lock(
    source: &Directory,
    expected: &SourceFile,
) -> Result<SourceFile> {
    let lock = checked_lock(source.path())?;
    if lock.mark() != expected.mark() {
        return Err(storage_error());
    }
    lock.hold_shared_lock()?;
    lock.recheck()?;
    lock.diagnostic_raw()?;
    source.recheck()?;
    Ok(lock)
}

fn require_unused(source: &Path) -> Result<()> {
    for entry in fs::read_dir(source).map_err(|_| storage_error())? {
        if entry.map_err(|_| storage_error())?.file_name() != LOCK {
            return Err("本机工作区目录已有资料，未接管或覆盖".into());
        }
    }
    Ok(())
}

impl Store {
    pub(super) fn local_workspace_path(&self) -> Result<PathBuf> {
        let parent = self.path.parent().ok_or_else(storage_error)?;
        no_redirect(parent).map_err(|_| storage_error())?;
        Ok(parent.canonicalize().map_err(|_| storage_error())?.join(LEAF))
    }

    pub(super) fn selected_source(&self, document: &Document) -> Result<Option<PathBuf>> {
        if let Some(binding) = &document.local_workspace {
            let source = self.local_workspace_path()?;
            if document.legacy_source.as_deref() != Some(source.as_path())
                || document.stonedun_import.is_some() {
                return Err(storage_error());
            }
            if Binding::capture(&source)? != *binding {
                return Err("本机工作区已移动或被替换，原资料未改动".into());
            }
        }
        Ok(document.legacy_source.clone())
    }

    pub fn create_local_workspace(&self, revision: Option<&str>) -> Result<Snapshot> {
        let prepared = std::cell::OnceCell::new();
        self.update_checked(revision, |document| {
            if document.legacy_source.is_some() {
                return Err("已有任务资料来源，未建立新工作区".into());
            }
            recruit_policy::verify(document)?;
            let source = self.local_workspace_path()?;
            let parent = source.parent().ok_or_else(storage_error)?;
            for leaf in ["diamond_spending.sqlite3", "diamond_spending.sqlite3-wal",
                "diamond_spending.sqlite3-shm", "diamond_spending.sqlite3-journal"] {
                if source_files::absent(&parent.join(leaf)).is_err() {
                    return Err("本机已有钻石账本，请先接入原资料；未建立新的账本来源".into());
                }
            }
            no_redirect(&source).map_err(|_| storage_error())?;
            match fs::create_dir(&source) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(storage_error()),
            }
            let directory = Directory::capture(&source)?;
            require_unused(&source)?;
            let lock_path = source.join(LOCK);
            no_redirect(&lock_path).map_err(|_| storage_error())?;
            match OpenOptions::new().write(true).create_new(true).open(&lock_path) {
                Ok(file) => file.sync_all().map_err(|_| storage_error())?,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(storage_error()),
            }
            let lock = checked_lock(&source)?;
            document.local_workspace = Some(Binding::new(&directory, &lock));
            prepared.set((directory, lock)).map_err(|_| storage_error())?;
            recruit_policy::rebind_saved_source(document, source);
            Ok(())
        }, || {
            let (directory, lock) = prepared.get().ok_or_else(storage_error)?;
            directory.recheck()?;
            lock.recheck()?;
            require_unused(directory.path())
        })
    }

    fn adopt_existing_local_workspace(&self, revision: Option<&str>) -> Result<Snapshot> {
        let prepared = std::cell::OnceCell::new();
        self.update_checked(revision, |document| {
            if document.legacy_source.is_some() {
                return Err("已有任务资料来源，未建立新工作区".into());
            }
            recruit_policy::verify(document)?;
            let source = self.local_workspace_path()?;
            no_redirect(&source).map_err(|_| storage_error())?;
            match fs::create_dir(&source) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(storage_error()),
            }
            let directory = Directory::capture(&source)?;
            let lock_path = source.join(LOCK);
            no_redirect(&lock_path).map_err(|_| storage_error())?;
            match OpenOptions::new().write(true).create_new(true).open(&lock_path) {
                Ok(file) => file.sync_all().map_err(|_| storage_error())?,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(storage_error()),
            }
            let lock = checked_lock(&source)?;
            document.local_workspace = Some(Binding::new(&directory, &lock));
            prepared.set((directory, lock)).map_err(|_| storage_error())?;
            recruit_policy::rebind_saved_source(document, source);
            Ok(())
        }, || {
            let (directory, lock) = prepared.get().ok_or_else(storage_error)?;
            directory.recheck()?;
            lock.recheck()?;
            Ok(())
        })
    }

    pub fn ensure_local_workspace(&self) -> Result<Snapshot> {
        let saved = self.snapshot()?;
        if saved.task_source.is_some() {
            return Ok(saved);
        }
        let source = self.local_workspace_path()?;
        let parent = source.parent().ok_or_else(storage_error)?;
        let has_legacy_db = [
            "diamond_spending.sqlite3",
            "diamond_spending.sqlite3-wal",
            "diamond_spending.sqlite3-shm",
            "diamond_spending.sqlite3-journal",
        ]
        .iter()
        .any(|leaf| source_files::absent(&parent.join(leaf)).is_err());
        if has_legacy_db || source.exists() {
            return self.adopt_existing_local_workspace(saved.revision.as_deref());
        }
        self.create_local_workspace(saved.revision.as_deref())
    }
}
