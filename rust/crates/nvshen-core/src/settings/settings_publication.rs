//! Private protected-settings publication custody; never an automatic recovery/reset API.
use super::*;

pub(super) const SUFFIX: &str = ".publication-pending.json";

fn blocked() -> String {
    "Protected settings publication is unresolved; original evidence was retained".into()
}

fn marker_path(path: &Path) -> Result<PathBuf> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(blocked)?;
    if name.is_empty() || name.len() > 180 || name.contains(['/', '\\', ':'])
        || path.as_os_str().len() > 4096
    {
        return Err(blocked());
    }
    Ok(path.with_file_name(format!("{name}{SUFFIX}")))
}

/// Presence always blocks, including malformed, redirected and stale markers.
/// Stored JSON is never imported as authority to clear or resume a publication.
pub(super) fn check_clear(path: &Path) -> Result<()> {
    check_clear_path223(path,|marker|no_redirect(marker).map_err(|_|blocked()))
}
pub(super) fn check_recruit_config223(leaf:&super::source_files::RecruitConfigLeaf223<'_>)->Result<()> {
    check_clear_path223(&leaf.path223(),|marker|leaf.publication223(marker).map_err(|_|blocked()))
}
fn check_clear_path223(path:&Path,check_path:impl FnOnce(&Path)->Result<()>)->Result<()> {
    let marker = marker_path(path)?;
    check_path(&marker)?;
    match fs::symlink_metadata(&marker) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(blocked()),
    }
}

pub(super) struct Prepared {
    inner: Inner,
}

enum Inner {
    Plain { staged: tempfile::NamedTempFile, path: PathBuf },
    #[cfg(windows)]
    Replace(Box<windows::Attempt>),
}

/// Called with actual Store raw/output/staged values BEFORE its final CAS/source callback.
pub(super) fn prepare(
    staged: tempfile::NamedTempFile,
    path: &Path,
    old: Option<&[u8]>,
    output: &[u8],
) -> Result<Prepared> {
    check_clear(path)?;
    #[cfg(windows)]
    if let Some(old) = old {
        return windows::Attempt::prepare(staged, path, old, output)
            .map(|attempt| Prepared { inner: Inner::Replace(Box::new(attempt)) });
    }
    let _ = (old, output);
    Ok(Prepared { inner: Inner::Plain { staged, path: path.into() } })
}

impl Prepared {
    /// No await, callback, retry or reopening a different Store owner.
    pub(super) fn publish(self) -> Result<()> {
        match self.inner {
            Inner::Plain { staged, path } => {
                check_clear(&path)?;
                staged.persist(path).map_err(|_| storage_error())?;
                Ok(())
            }
            #[cfg(windows)]
            Inner::Replace(attempt) => (*attempt).publish(),
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        io::{Seek, SeekFrom},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        time::UNIX_EPOCH,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfo, GetFileInformationByHandle, ReplaceFileW, SetFileAttributesW,
        SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_NORMAL,
        FILE_DISPOSITION_INFO,
    };

    const MAX_MARKER: usize = 64 * 1024;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Id { volume: u64, index: u64 }

    fn id(file: &File) -> Result<Id> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(blocked());
        }
        Ok(Id {
            volume: u64::from(info.dwVolumeSerialNumber),
            index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        })
    }

    fn checked_path(path: &Path) -> Result<()> {
        no_redirect(path).map_err(|_| blocked())?;
        if !path.is_absolute() || path.as_os_str().len() > 4096 { return Err(blocked()); }
        Ok(())
    }

    fn absent(path: &Path) -> Result<()> {
        checked_path(path)?;
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(blocked()),
        }
    }

    fn wide(path: &Path) -> Result<Vec<u16>> {
        let value: Vec<u16> = path.as_os_str().encode_wide().collect();
        if value.is_empty() || value.len() > 4096 || value.contains(&0) { return Err(blocked()); }
        Ok(value.into_iter().chain(Some(0)).collect())
    }

    fn modified(metadata: &fs::Metadata) -> Result<String> {
        Ok(metadata.modified().map_err(|_| blocked())?
            .duration_since(UNIX_EPOCH).map_err(|_| blocked())?.as_nanos().to_string())
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Mark { id: Id, bytes: u64, modified_nanos: String, sha256: String }

    struct Fact {
        path: PathBuf,
        mark: Mark,
        raw: Zeroizing<Vec<u8>>,
    }

    impl Fact {
        fn capture(path: &Path, maximum: usize) -> Result<Self> {
            checked_path(path)?;
            let file = File::open(path).map_err(|_| blocked())?;
            Self::from_file(path, &file, maximum)
        }

        fn from_file(path: &Path, file: &File, maximum: usize) -> Result<Self> {
            checked_path(path)?;
            let before = file.metadata().map_err(|_| blocked())?;
            if !before.is_file() || before.len() > maximum as u64 { return Err(blocked()); }
            let original_id = id(file)?;
            let original_time = modified(&before)?;
            let mut reader = file.try_clone().map_err(|_| blocked())?;
            reader.seek(SeekFrom::Start(0)).map_err(|_| blocked())?;
            let mut raw = Zeroizing::new(Vec::new());
            reader.take(maximum as u64 + 1).read_to_end(&mut raw).map_err(|_| blocked())?;
            let after = file.metadata().map_err(|_| blocked())?;
            if raw.len() as u64 != before.len() || raw.len() > maximum
                || after.len() != before.len() || id(file)? != original_id
                || modified(&after)? != original_time
            { return Err(blocked()); }
            let current = File::open(path).map_err(|_| blocked())?;
            if id(&current)? != original_id { return Err(blocked()); }
            Ok(Self {
                path: path.into(),
                mark: Mark { id: original_id, bytes: before.len(), modified_nanos: original_time,
                    sha256: digest(&raw) },
                raw,
            })
        }

        fn check_at(&self, path: &Path, maximum: usize) -> Result<()> {
            let current = Self::capture(path, maximum)?;
            if current.mark != self.mark || current.raw.as_slice() != self.raw.as_slice() {
                return Err(blocked());
            }
            Ok(())
        }

        fn check_metadata(&self) -> Result<()> {
            checked_path(&self.path)?;
            let file = File::open(&self.path).map_err(|_| blocked())?;
            let metadata = file.metadata().map_err(|_| blocked())?;
            if !metadata.is_file() || id(&file)? != self.mark.id
                || metadata.len() != self.mark.bytes
                || modified(&metadata)? != self.mark.modified_nanos
            { return Err(blocked()); }
            Ok(())
        }
    }

    struct Held {
        fact: Fact,
        file: File,
    }

    impl Held {
        fn capture(path: &Path) -> Result<Self> {
            checked_path(path)?;
            let file = File::open(path).map_err(|_| blocked())?;
            let fact = Fact::from_file(path, &file, MAX_BYTES)?;
            Ok(Self { fact, file })
        }
        fn check_at(&self, path: &Path) -> Result<()> {
            if id(&self.file)? != self.fact.mark.id { return Err(blocked()); }
            self.fact.check_at(path, MAX_BYTES)
        }
    }

    struct Directory { path: PathBuf, id: Id, file: File }

    impl Directory {
        fn open(path: &Path) -> Result<File> {
            checked_path(path)?;
            let file = OpenOptions::new().read(true).custom_flags(0x02000000)
                .open(path).map_err(|_| blocked())?;
            if !file.metadata().map_err(|_| blocked())?.is_dir() { return Err(blocked()); }
            Ok(file)
        }
        fn capture(path: &Path) -> Result<Self> {
            let file = Self::open(path)?;
            Ok(Self { path: path.into(), id: id(&file)?, file })
        }
        fn check(&self) -> Result<()> {
            if id(&self.file)? != self.id || id(&Self::open(&self.path)?)? != self.id {
                return Err(blocked());
            }
            Ok(())
        }
    }

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Marker {
        schema: u8,
        nonce: String,
        target: PathBuf,
        stage: PathBuf,
        backup: PathBuf,
        recovery: PathBuf,
        directory: Id,
        old: Mark,
        new: Mark,
        recovery_mark: Mark,
    }

    struct OwnedMarker { path: PathBuf, file: File, fact: Fact, target: PathBuf }

    impl OwnedMarker {
        fn create(path: &Path, target: &Path, marker: &Marker) -> Result<Self> {
            absent(path)?;
            let raw = Zeroizing::new(serde_json::to_vec(marker).map_err(|_| blocked())?);
            if raw.is_empty() || raw.len() > MAX_MARKER { return Err(blocked()); }
            // DELETE access permits removal of this exact held marker, never a replacement path.
            let mut file = OpenOptions::new().read(true).write(true).create_new(true)
                .access_mode(0x80000000 | 0x40000000 | 0x00010000)
                .open(path).map_err(|_| blocked())?;
            file.write_all(&raw).and_then(|_| file.sync_all()).map_err(|_| blocked())?;
            let fact = Fact::from_file(path, &file, MAX_MARKER)?;
            if fact.raw.as_slice() != raw.as_slice() { return Err(blocked()); }
            Ok(Self { path: path.into(), file, fact, target: target.into() })
        }

        fn check(&self) -> Result<()> {
            if id(&self.file)? != self.fact.mark.id { return Err(blocked()); }
            self.fact.check_at(&self.path, MAX_MARKER)
        }

        fn clear(self) -> Result<()> {
            self.check()?;
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            let removed = unsafe {
                SetFileInformationByHandle(
                    self.file.as_raw_handle(), FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            };
            if removed == 0 { return Err(blocked()); }
            let target = self.target.clone();
            drop(self);
            check_clear(&target)
        }
    }

    pub(super) struct Attempt {
        directory: Directory,
        target: PathBuf,
        marker_path: PathBuf,
        native_backup: PathBuf,
        nonce: String,
        old: Held,
        stage: Fact,
        stage_path: tempfile::TempPath,
        recovery: Held,
    }

    impl Attempt {
        pub(super) fn prepare(
            staged: tempfile::NamedTempFile, path: &Path, old: &[u8], output: &[u8],
        ) -> Result<Self> {
            if old.is_empty() || output.is_empty() || old.len() > MAX_BYTES || output.len() > MAX_BYTES {
                return Err(blocked());
            }
            check_clear(path)?;
            no_redirect(path).map_err(|_| blocked())?;
            let parent = path.parent().ok_or_else(blocked)?.canonicalize().map_err(|_| blocked())?;
            let target = parent.join(path.file_name().ok_or_else(blocked)?);
            let directory = Directory::capture(&parent)?;
            let held = Held::capture(&target)?;
            if held.fact.raw.as_slice() != old { return Err(blocked()); }
            let recovery_path = parent.join(format!("settings-{}.recovery", digest(old)));
            let recovery = Held::capture(&recovery_path)?;
            if recovery.fact.raw.as_slice() != old { return Err(blocked()); }
            let stage_path = staged.path().canonicalize().map_err(|_| blocked())?;
            if stage_path.parent() != Some(parent.as_path()) || stage_path == target
                || stage_path == recovery_path
            { return Err(blocked()); }
            checked_path(&stage_path)?;
            directory.check()?;
            let stage_wide = wide(&stage_path)?;
            if unsafe { SetFileAttributesW(stage_wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
                return Err(blocked());
            }
            staged.as_file().sync_all().map_err(|_| blocked())?;
            let stage = Fact::capture(&stage_path, MAX_BYTES)?;
            if stage.raw.as_slice() != output { return Err(blocked()); }
            let nonce = uuid::Uuid::new_v4().simple().to_string();
            let native_backup = parent.join(format!(".settings-native-{nonce}.backup"));
            absent(&native_backup)?;
            let marker_path = marker_path(&target)?;
            absent(&marker_path)?;
            directory.check()?;
            held.check_at(&target)?;
            recovery.check_at(&recovery_path)?;
            let stage_path = staged.into_temp_path();
            Ok(Self { directory, target, marker_path, native_backup, nonce,
                old: held, stage, stage_path, recovery })
        }

        pub(super) fn publish(mut self) -> Result<()> {
            check_clear(&self.target)?;
            self.directory.check()?;
            self.old.fact.check_metadata()?;
            self.stage.check_metadata()?;
            self.recovery.fact.check_metadata()?;
            absent(&self.native_backup)?;
            let marker = Marker {
                schema: 1, nonce: self.nonce.clone(), target: self.target.clone(),
                stage: self.stage.path.clone(), backup: self.native_backup.clone(),
                recovery: self.recovery.fact.path.clone(), directory: self.directory.id.clone(),
                old: self.old.fact.mark.clone(), new: self.stage.mark.clone(),
                recovery_mark: self.recovery.fact.mark.clone(),
            };
            self.stage_path.disable_cleanup(true);
            let owned = OwnedMarker::create(&self.marker_path, &self.target, &marker)?;
            self.directory.check()?;
            owned.check()?;
            self.old.fact.check_metadata()?;
            self.stage.check_metadata()?;
            self.recovery.fact.check_metadata()?;
            absent(&self.native_backup)?;
            let native = native_replace(&self.target, &self.stage.path, &self.native_backup);
            match native {
                Ok(()) => {
                    self.directory.check()?;
                    self.stage.check_at(&self.target, MAX_BYTES)?;
                    self.old.check_at(&self.native_backup)?;
                    absent(&self.stage.path)?;
                    self.recovery.check_at(&self.recovery.fact.path)?;
                    owned.clear()?;
                    Ok(())
                }
                Err(error) => {
                    // Even an unchanged-looking1176/1177 is unresolved, never ordinary denial.
                    if error.raw_os_error() == Some(32)
                        && self.unchanged().is_ok() && owned.check().is_ok()
                    {
                        owned.clear()?;
                        return Err(storage_error());
                    }
                    Err(blocked())
                }
            }
        }

        fn unchanged(&self) -> Result<()> {
            self.directory.check()?;
            self.old.check_at(&self.target)?;
            self.stage.check_at(&self.stage.path, MAX_BYTES)?;
            absent(&self.native_backup)?;
            self.recovery.check_at(&self.recovery.fact.path)
        }
    }

    fn actual_replace(target: &Path, stage: &Path, backup: &Path) -> std::io::Result<()> {
        let target = wide(target).map_err(std::io::Error::other)?;
        let stage = wide(stage).map_err(std::io::Error::other)?;
        let backup = wide(backup).map_err(std::io::Error::other)?;
        if unsafe {
            ReplaceFileW(target.as_ptr(), stage.as_ptr(), backup.as_ptr(), 0,
                std::ptr::null(), std::ptr::null())
        } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn native_replace(target: &Path, stage: &Path, backup: &Path) -> std::io::Result<()> {
        #[cfg(test)]
        {
            NATIVE_CALLS.with(|calls| calls.set(calls.get() + 1));
            let fault = NATIVE_FAULT.with(|slot| slot.take());
            match fault {
                Some(NativeFault::Partial1176) => return Err(std::io::Error::from_raw_os_error(1176)),
                Some(NativeFault::Partial1177) => {
                    fs::rename(target, backup)?;
                    return Err(std::io::Error::from_raw_os_error(1177));
                }
                Some(NativeFault::NewBytesAfterSuccess) => {
                    actual_replace(target, stage, backup)?;
                    fs::write(target, b"simulated changed protected bytes")?;
                    return Ok(());
                }
                Some(NativeFault::BackupBytesAfterSuccess) => {
                    actual_replace(target, stage, backup)?;
                    fs::write(backup, b"simulated changed native backup")?;
                    return Ok(());
                }
                Some(NativeFault::MarkerBytesAfterSuccess) => {
                    actual_replace(target, stage, backup)?;
                    let marker = marker_path(target).map_err(std::io::Error::other)?;
                    fs::write(marker, b"simulated changed pending marker")?;
                    return Ok(());
                }
                Some(NativeFault::MarkerIdentityAfterSuccess) => {
                    actual_replace(target, stage, backup)?;
                    let marker = marker_path(target).map_err(std::io::Error::other)?;
                    let raw = fs::read(&marker)?;
                    fs::rename(&marker, marker.with_extension("retained-marker"))?;
                    fs::write(marker, raw)?;
                    return Ok(());
                }
                None => {}
            }
        }
        actual_replace(target, stage, backup)
    }

    #[cfg(test)]
    #[derive(Clone, Copy)]
    pub(in crate::settings) enum NativeFault {
        Partial1176,
        Partial1177,
        NewBytesAfterSuccess,
        BackupBytesAfterSuccess,
        MarkerBytesAfterSuccess,
        MarkerIdentityAfterSuccess,
    }

    #[cfg(test)]
    thread_local! {
        static NATIVE_FAULT: std::cell::Cell<Option<NativeFault>> = const { std::cell::Cell::new(None) };
        static NATIVE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[cfg(test)]
    pub(in crate::settings) struct FaultGuard;
    #[cfg(test)]
    impl Drop for FaultGuard {
        fn drop(&mut self) { NATIVE_FAULT.with(|slot| slot.set(None)); }
    }
    #[cfg(test)]
    pub(in crate::settings) fn inject(fault: NativeFault) -> FaultGuard {
        NATIVE_FAULT.with(|slot| assert!(slot.replace(Some(fault)).is_none()));
        FaultGuard
    }
    #[cfg(test)]
    pub(in crate::settings) fn native_calls() -> usize { NATIVE_CALLS.with(|calls| calls.get()) }
}

#[cfg(all(test, windows))]
pub(super) use windows::{inject, native_calls, NativeFault};
