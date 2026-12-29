//! Read original tower receipts and locks without creating or changing them.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as FmtWrite,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use thiserror::Error;

const MAX_RECEIPT: u64 = 65536;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("通天塔旧版角色身份无效")]
    Identity,
    #[error("通天塔旧版路径无效，原记录未更改")]
    Path,
    #[error("通天塔旧版收据不可读或结构无效，原记录未更改")]
    Storage,
    #[error("通天塔旧版收据或锁已变化，未继续")]
    Changed,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pending {
    command: u16,
    day: u64,
    tower: u32,
    count: u32,
    buy_count: u32,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NullablePending {
    Empty(()),
    Value(Pending),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: u8,
    role: (u32, String),
    pending: NullablePending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    folder: PathBuf,
    rid: u32,
    server: String,
    original: Option<Vec<u8>>,
    pending: Option<Pending>,
    lock_present: bool,
}

impl Snapshot {
    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn has_lock(&self) -> bool {
        self.lock_present
    }

    pub(crate) fn blocked(&self) -> bool {
        self.has_pending() || self.has_lock()
    }

    pub(crate) fn recheck(&self) -> Result<(), Error> {
        if inspect(&self.folder, self.rid, &self.server)? != *self {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

fn role_json(rid: u32, server: &str) -> Result<String, Error> {
    if rid == 0 || server.is_empty() || server.len() > 256 || server.chars().any(char::is_control) {
        return Err(Error::Identity);
    }
    let raw = serde_json::to_string(server).map_err(|_| Error::Identity)?;
    let mut escaped = String::new();
    for character in raw.chars() {
        if character.is_ascii() {
            escaped.push(character);
        } else {
            let mut buffer = [0; 2];
            for part in character.encode_utf16(&mut buffer) {
                write!(escaped, "\\u{part:04x}").map_err(|_| Error::Identity)?;
            }
        }
    }
    Ok(format!("[{rid}, {escaped}]"))
}

fn receipt_path(folder: &Path, rid: u32, server: &str) -> Result<PathBuf, Error> {
    let identity = role_json(rid, server)?;
    let digest = format!("{:x}", Sha256::digest(identity.as_bytes()));
    Ok(folder.join("tower_receipts").join(format!("{digest}.json")))
}

fn lock_present(path: &Path) -> Result<bool, Error> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Path)?;
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Storage),
    }
}

fn receipt_bytes(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Storage),
    };
    let metadata = file.metadata().map_err(|_| Error::Storage)?;
    if !metadata.is_file() || metadata.len() > MAX_RECEIPT {
        return Err(Error::Storage);
    }
    let mut bytes = Vec::new();
    file.take(MAX_RECEIPT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Storage)?;
    if bytes.len() as u64 > MAX_RECEIPT {
        return Err(Error::Storage);
    }
    let after = path.metadata().map_err(|_| Error::Changed)?;
    if after.len() != metadata.len() || after.modified().ok() != metadata.modified().ok() {
        return Err(Error::Changed);
    }
    Ok(Some(bytes))
}

pub(crate) fn inspect(folder: &Path, rid: u32, server: &str) -> Result<Snapshot, Error> {
    let path = receipt_path(folder, rid, server)?;
    crate::accounts::no_redirect(folder).map_err(|_| Error::Path)?;
    if !folder.is_dir() {
        return Err(Error::Path);
    }
    let lock = path.with_extension("lock");
    let before_lock = lock_present(&lock)?;
    let original = receipt_bytes(&path)?;
    let pending = if let Some(raw) = &original {
        let receipt: Receipt = serde_json::from_slice(raw).map_err(|_| Error::Storage)?;
        if receipt.version != 1 || receipt.role != (rid, server.into()) {
            return Err(Error::Storage);
        }
        match receipt.pending {
            NullablePending::Empty(()) => None,
            NullablePending::Value(pending) => {
                if ![11321, 11324].contains(&pending.command)
                    || pending.tower == 0
                    || pending.count > 5
                    || pending.buy_count > 3
                {
                    return Err(Error::Storage);
                }
                Some(pending)
            }
        }
    } else {
        None
    };
    if lock_present(&lock)? != before_lock || receipt_bytes(&path)? != original {
        return Err(Error::Changed);
    }
    Ok(Snapshot {
        folder: folder.into(),
        rid,
        server: server.into(),
        original,
        pending,
        lock_present: before_lock,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AcquisitionLock {
    NotCreated,
    OwnedEmptyRetained,
    OwnedTokenRetained,
    OwnedPartialRetained,
    ForeignOrUncheckableRetained,
}

#[derive(Debug, thiserror::Error)]
#[error("{detail}; original tower lock: {lock:?}")]
pub(crate) struct GuardError {
    detail: String,
    lock: AcquisitionLock,
}

impl GuardError {
    pub(crate) fn lock(&self) -> AcquisitionLock {
        self.lock
    }

    fn before(detail: impl std::fmt::Display) -> Self {
        Self {
            detail: detail.to_string(),
            lock: AcquisitionLock::NotCreated,
        }
    }
}

/// Exact Python existence-lock ownership; it never creates or rewrites a receipt.
pub(crate) struct Guard {
    file: Option<File>,
    original: Snapshot,
    folder: PathBuf,
    receipt_path: PathBuf,
    lock_path: PathBuf,
    token: String,
    identity: String,
    journal: crate::economic::Journal,
    journal_seen: std::cell::Cell<bool>,
}

fn lock_bytes(path: &Path) -> Result<Vec<u8>, Error> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Path)?;
    let file = File::open(path).map_err(|_| Error::Storage)?;
    let metadata = file.metadata().map_err(|_| Error::Storage)?;
    if !metadata.is_file() || metadata.len() > 256 {
        return Err(Error::Changed);
    }
    let mut bytes = vec![];
    file.take(257)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Storage)?;
    if bytes.len() > 256 {
        return Err(Error::Changed);
    }
    Ok(bytes)
}

fn lock_options() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{
            Foundation::{GENERIC_READ, GENERIC_WRITE},
            Storage::FileSystem::{DELETE, FILE_SHARE_READ},
        };
        // Readers can check the token; other writers and delete/rename are excluded.
        options
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ);
    }
    options
}

impl Guard {
    pub(crate) fn acquire(
        folder: &Path,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<Self, GuardError> {
        let original = inspect(folder, rid, server).map_err(GuardError::before)?;
        if original.blocked() {
            return Err(GuardError::before(
                "original tower receipt or lock is blocking",
            ));
        }
        let identity =
            crate::spending::identity(account, channel, rid, server).map_err(GuardError::before)?;
        let folder = folder.canonicalize().map_err(GuardError::before)?;
        crate::accounts::no_redirect(&folder).map_err(GuardError::before)?;
        let journal =
            crate::economic::Journal::for_role(
                &folder.join("diamond_spending.sqlite3"), &identity, rid, server,
            )
                .map_err(GuardError::before)?;
        journal
            .check_admission(crate::economic::Domain::TowerDaily)
            .map_err(GuardError::before)?;
        original.recheck().map_err(GuardError::before)?;
        let receipt_path = receipt_path(&folder, rid, server).map_err(GuardError::before)?;
        let parent = receipt_path
            .parent()
            .ok_or_else(|| GuardError::before(Error::Path))?;
        crate::accounts::no_redirect(parent).map_err(GuardError::before)?;
        std::fs::create_dir_all(parent).map_err(GuardError::before)?;
        crate::accounts::no_redirect(parent).map_err(GuardError::before)?;
        original.recheck().map_err(GuardError::before)?;
        journal
            .check_admission(crate::economic::Domain::TowerDaily)
            .map_err(GuardError::before)?;
        let journal_seen = folder
            .join("diamond_spending.sqlite3")
            .try_exists()
            .map_err(GuardError::before)?;
        let lock_path = receipt_path.with_extension("lock");
        crate::accounts::no_redirect(&lock_path).map_err(GuardError::before)?;
        let file = lock_options()
            .open(&lock_path)
            .map_err(GuardError::before)?;
        let mut guard = Self {
            file: Some(file),
            original,
            folder,
            receipt_path,
            lock_path,
            token: format!("rust-tower-{}", uuid::Uuid::new_v4().simple()),
            identity,
            journal,
            journal_seen: std::cell::Cell::new(journal_seen),
        };
        #[cfg(test)]
        if let Err(error) = guard_testing::checkpoint("after-create") {
            return Err(guard.retain_acquisition_failure(error));
        }
        let saved = {
            use std::io::Write;
            let file = guard.file.as_mut().expect("new owned lock handle");
            file.write_all(guard.token.as_bytes())
                .and_then(|_| file.sync_all())
        };
        if let Err(error) = saved {
            return Err(guard.retain_acquisition_failure(error));
        }
        #[cfg(test)]
        if let Err(error) = guard_testing::checkpoint("after-token") {
            return Err(guard.retain_acquisition_failure(error));
        }
        if let Err(error) = guard.recheck(account, channel, rid, server) {
            return Err(guard.retain_acquisition_failure(error));
        }
        if let Err(error) = guard.check_business_journal(true) {
            return Err(guard.retain_acquisition_failure(error));
        }
        Ok(guard)
    }

    fn retain_acquisition_failure(mut self, detail: impl std::fmt::Display) -> GuardError {
        let bytes = self.open_lock_matches().and_then(|same| {
            if !same {
                return Err(Error::Changed);
            }
            lock_bytes(&self.lock_path)
        });
        let state = match bytes {
            Ok(bytes) if bytes.is_empty() => AcquisitionLock::OwnedEmptyRetained,
            Ok(bytes) if bytes == self.token.as_bytes() => AcquisitionLock::OwnedTokenRetained,
            Ok(bytes) if self.token.as_bytes().starts_with(&bytes) => {
                AcquisitionLock::OwnedPartialRetained
            }
            _ => AcquisitionLock::ForeignOrUncheckableRetained,
        };
        // Prevent Drop from releasing a post-create failure, even if the journal is clear.
        self.file.take();
        GuardError {
            detail: detail.to_string(),
            lock: state,
        }
    }

    fn identity_matches(
        &self,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), GuardError> {
        if rid != self.original.rid
            || server != self.original.server
            || crate::spending::identity(account, channel, rid, server)
                .map_err(GuardError::before)?
                != self.identity
        {
            return Err(GuardError::before(Error::Identity));
        }
        Ok(())
    }

    fn owns_lock(&self) -> Result<bool, Error> {
        if !self.open_lock_matches()? {
            return Ok(false);
        }
        Ok(lock_bytes(&self.lock_path)? == self.token.as_bytes())
    }

    fn open_lock_matches(&self) -> Result<bool, Error> {
        let Some(file) = &self.file else {
            return Ok(false);
        };
        crate::accounts::no_redirect(&self.lock_path).map_err(|_| Error::Path)?;
        let opened = file.metadata().map_err(|_| Error::Storage)?;
        let current = self
            .lock_path
            .symlink_metadata()
            .map_err(|_| Error::Changed)?;
        if !opened.is_file() || !current.is_file() {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            return Ok(opened.dev() == current.dev() && opened.ino() == current.ino());
        }
        #[cfg(windows)]
        {
            // This still-open handle denied both write and delete sharing at creation.
            Ok(opened.len() == current.len() && opened.created().ok() == current.created().ok())
        }
        #[cfg(not(any(unix, windows)))]
        {
            Ok(false)
        }
    }

    fn check_original(&self) -> Result<(), Error> {
        crate::accounts::no_redirect(&self.original.folder).map_err(|_| Error::Path)?;
        crate::accounts::no_redirect(&self.folder).map_err(|_| Error::Path)?;
        if !self.folder.is_dir()
            || self
                .original
                .folder
                .canonicalize()
                .map_err(|_| Error::Changed)?
                != self.folder
            || receipt_path(&self.folder, self.original.rid, &self.original.server)?
                != self.receipt_path
            || !self.owns_lock()?
        {
            return Err(Error::Changed);
        }
        let snapshot = inspect(&self.folder, self.original.rid, &self.original.server)?;
        if snapshot.original != self.original.original
            || snapshot.pending != self.original.pending
            || !snapshot.lock_present
        {
            return Err(Error::Changed);
        }
        Ok(())
    }

    fn check_business_journal(&self, require_clear: bool) -> Result<(), GuardError> {
        let path = self.folder.join("diamond_spending.sqlite3");
        let exists = path.try_exists().map_err(GuardError::before)?;
        if self.journal_seen.get() && !exists {
            return Err(GuardError::before(
                "the original business journal disappeared",
            ));
        }
        let result = self
            .journal
            .check_admission(crate::economic::Domain::TowerDaily);
        match result {
            Ok(()) => {}
            Err(crate::economic::Error::Pending) if !require_clear => {}
            Err(error) => return Err(GuardError::before(error)),
        }
        if exists {
            self.journal_seen.set(true);
        }
        Ok(())
    }

    pub(crate) fn recheck(
        &self,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), GuardError> {
        self.identity_matches(account, channel, rid, server)?;
        self.check_original().map_err(GuardError::before)?;
        self.check_business_journal(false)
    }

    pub(crate) fn check_admission(
        &self,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), GuardError> {
        if crate::spending::is_full_approval_active() {
            return self.recheck(account, channel, rid, server);
        }
        self.recheck(account, channel, rid, server)?;
        self.check_business_journal(true)
    }

    fn release_owned(&mut self) -> Result<(), GuardError> {
        if self.file.is_none() {
            return Err(GuardError::before(
                "the original tower lock handle is closed",
            ));
        }
        let checked = self
            .check_original()
            .map_err(GuardError::before)
            .and_then(|_| self.check_business_journal(true))
            .and_then(|_| {
                self.journal
                    .check_tower_release()
                    .map_err(GuardError::before)
            });
        if let Err(error) = checked {
            self.file.take();
            return Err(error);
        }
        #[cfg(windows)]
        {
            #[cfg(test)]
            if let Err(error) = guard_testing::checkpoint("before-kernel-mark") {
                self.file.take();
                return Err(GuardError::before(error));
            }
            if let Err(error) = self.mark_owned_for_deletion() {
                self.file.take();
                return Err(GuardError::before(error));
            }
            #[cfg(test)]
            let marked = guard_testing::checkpoint("after-kernel-mark");
            // The kernel disposition belongs to this object, not whatever later uses its path.
            self.file.take();
            #[cfg(test)]
            {
                marked.map_err(GuardError::before)?;
                guard_testing::checkpoint("after-owned-close").map_err(GuardError::before)?;
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            self.file.take();
            Err(GuardError::before(
                "object-bound tower lock release is unsupported on this platform; lock retained",
            ))
        }
    }

    #[cfg(windows)]
    fn mark_owned_for_deletion(&self) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
        };
        let file = self
            .file
            .as_ref()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotConnected))?;
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        // The live owned handle has DELETE access; repr(C) input and size match the SDK.
        let marked = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        if marked == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn release(mut self) -> Result<(), GuardError> {
        self.release_owned()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.file.is_some() {
            let _ = self.release_owned();
        }
    }
}

#[cfg(test)]
pub(crate) mod guard_testing {
    use std::cell::RefCell;

    type Hook = Box<dyn FnMut(&'static str) -> std::io::Result<()>>;
    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    pub(crate) struct Installed;

    pub(crate) fn install(
        hook: impl FnMut(&'static str) -> std::io::Result<()> + 'static,
    ) -> Installed {
        HOOK.with(|slot| {
            assert!(slot.borrow().is_none());
            *slot.borrow_mut() = Some(Box::new(hook));
        });
        Installed
    }

    pub(super) fn checkpoint(label: &'static str) -> std::io::Result<()> {
        HOOK.with(|slot| {
            if let Some(hook) = &mut *slot.borrow_mut() {
                hook(label)?;
            }
            Ok(())
        })
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            HOOK.with(|slot| *slot.borrow_mut() = None);
        }
    }
}

#[cfg(test)]
#[path = "legacy_tower_tests.rs"]
mod tests;
