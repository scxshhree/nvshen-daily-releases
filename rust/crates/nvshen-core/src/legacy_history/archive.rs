use super::*;
use chrono::{DateTime, TimeDelta, Utc};
use flate2::{write::GzEncoder, Compression};
use std::io::{Seek, SeekFrom, Write};
#[cfg(windows)]
use std::{fs::OpenOptions, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle}};
#[cfg(target_os = "android")]
use std::os::unix::fs::MetadataExt;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Storage::FileSystem::{
        FileDispositionInfo, GetFileInformationByHandle, MoveFileExW,
        SetFileAttributesW, SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE,
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
        MOVEFILE_WRITE_THROUGH,
    },
};

fn guard(cancel: &CancellationToken, current: &impl Fn() -> bool) -> Result<(), Error> {
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if !current() {
        return Err(Error::SourceChanged);
    }
    Ok(())
}

#[cfg(windows)]
fn open(path: &Path, directory: bool, delete: bool) -> Result<File, Error> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Source)?;
    let file = OpenOptions::new()
        .access_mode(GENERIC_READ | if delete { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ | if directory { FILE_SHARE_WRITE } else { 0 })
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT
                | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 },
        )
        .open(path)
        .map_err(|_| Error::Source)?;
    let metadata = file.metadata().map_err(|_| Error::Source)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file() || info.nNumberOfLinks != 1
        }
    {
        return Err(Error::Source);
    }
    Ok(file)
}

#[cfg(target_os = "android")]
fn open(path: &Path, directory: bool, _delete: bool) -> Result<File, Error> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Source)?;
    let before = fs::symlink_metadata(path).map_err(|_| Error::Source)?;
    if if directory { !before.is_dir() } else { !before.is_file() || before.nlink() != 1 } {
        return Err(Error::Source);
    }
    let file = File::open(path).map_err(|_| Error::Source)?;
    let opened = file.metadata().map_err(|_| Error::Source)?;
    if !same_file(&before, &opened) {
        return Err(Error::Source);
    }
    Ok(file)
}

#[cfg(target_os = "android")]
fn same_file(expected: &fs::Metadata, current: &fs::Metadata) -> bool {
    expected.dev() == current.dev() && expected.ino() == current.ino()
        && expected.nlink() == current.nlink() && expected.file_type() == current.file_type()
}

#[cfg(windows)]
fn pin_ancestry(folder: &Path) -> Result<Vec<File>, Error> {
    folder
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|path| open(path, true, false))
        .collect()
}

fn read_bounded(file: &File, compressed: bool) -> Result<Zeroizing<Vec<u8>>, Error> {
    if file.metadata().map_err(|_| Error::Record)?.len() > MAX_BYTES as u64 {
        return Err(Error::Record);
    }
    let mut stream = file;
    stream.seek(SeekFrom::Start(0)).map_err(|_| Error::Record)?;
    let mut raw = Zeroizing::new(Vec::new());
    if compressed {
        MultiGzDecoder::new(stream)
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut raw)
    } else {
        stream.take((MAX_BYTES + 1) as u64).read_to_end(&mut raw)
    }
    .map_err(|_| Error::Record)?;
    if raw.len() > MAX_BYTES {
        return Err(Error::Record);
    }
    Ok(raw)
}

fn ensure_archive_folder(archive: &Path) -> Result<File, Error> {
    crate::accounts::no_redirect(archive).map_err(|_| Error::Source)?;
    match fs::create_dir(archive) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err(Error::Source),
    }
    open(archive, true, false)
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

#[cfg(windows)]
fn publish(temporary: tempfile::NamedTempFile, target: &Path, _archive: &File) -> Result<(), Error> {
    let (from, to) = (wide(temporary.path()), wide(target));
    // No replacement flag: an existing archive always keeps both copies intact.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(Error::Source);
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn publish(temporary: tempfile::NamedTempFile, target: &Path, archive: &File) -> Result<(), Error> {
    temporary.persist_noclobber(target).map_err(|_| Error::Source)?;
    archive.sync_all().map_err(|_| Error::Source)
}

#[cfg(windows)]
fn remove_committed(original: File, _path: &Path) -> Result<(), Error> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            original.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err(Error::Source);
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn remove_committed(original: File, path: &Path) -> Result<(), Error> {
    // Only called under the app-private generation and settings locks.
    crate::accounts::no_redirect(path).map_err(|_| Error::Source)?;
    let expected = original.metadata().map_err(|_| Error::Source)?;
    let current = fs::symlink_metadata(path).map_err(|_| Error::Source)?;
    if !current.is_file() || current.nlink() != 1 || !same_file(&expected, &current) {
        return Err(Error::Source);
    }
    fs::remove_file(path).map_err(|_| Error::Source)
}

fn archive_one(
    root: &Path,
    name: &str,
    cutoff: DateTime<Utc>,
    cancel: &CancellationToken,
    current: &impl Fn() -> bool,
) -> Result<bool, Error> {
    let target_key = format!("archive/{name}.gz");
    if !valid_key(&target_key) || name.chars().any(char::is_control) {
        return Ok(false);
    }
    let original_path = root.join(name);
    let original = open(&original_path, false, true)?;
    let raw = read_bounded(&original, false)?;
    let details = details_from(&raw)?;
    let stamp = DateTime::parse_from_rfc3339(details["at"].as_str().unwrap())
        .map_err(|_| Error::Record)?;
    if stamp >= cutoff {
        return Ok(false);
    }
    guard(cancel, current)?;
    let archive_folder = root.join("archive");
    let archive = ensure_archive_folder(&archive_folder)?;
    let target = root.join(target_key);
    match fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        _ => return Ok(false),
    }

    let mut temporary = tempfile::NamedTempFile::new_in(&archive_folder).map_err(|_| Error::Source)?;
    let mut gzip = GzEncoder::new(temporary.as_file_mut(), Compression::default());
    gzip.write_all(&raw).map_err(|_| Error::Source)?;
    gzip.finish().map_err(|_| Error::Source)?;
    #[cfg(windows)]
    if unsafe { SetFileAttributesW(wide(temporary.path()).as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
        return Err(Error::Source);
    }
    temporary.as_file().sync_all().map_err(|_| Error::Source)?;
    if read_bounded(temporary.as_file(), true)? != raw {
        return Err(Error::Record);
    }
    guard(cancel, current)?;
    publish(temporary, &target, &archive)?;
    #[cfg(target_os = "android")]
    open(root, true, false)?.sync_all().map_err(|_| Error::Source)?;

    let committed = open(&target, false, false)?;
    if read_bounded(&committed, true)? != raw || read_bounded(&original, false)? != raw {
        return Err(Error::Record);
    }
    guard(cancel, current)?;
    remove_committed(original, &original_path)?;
    Ok(true)
}

pub(super) fn run(
    store: &Store,
    now: DateTime<Utc>,
    cancel: &CancellationToken,
    current: impl Fn() -> bool,
) -> Result<ArchiveReport, Error> {
    guard(cancel, &current)?;
    store.checked()?;
    if !store.root.try_exists().map_err(|_| Error::Source)? {
        return Ok(ArchiveReport::default());
    }
    let root = std::path::absolute(&store.root).map_err(|_| Error::Source)?;
    #[cfg(windows)]
    let _ancestry = pin_ancestry(&root)?;
    #[cfg(target_os = "android")]
    let _private_root = open(&root, true, false)?;
    let cutoff = now.checked_sub_signed(TimeDelta::days(30)).ok_or(Error::Query)?;
    let mut report = ArchiveReport::default();
    for key in store.sources()?.into_iter().rev().filter(|key| !key.contains('/')) {
        guard(cancel, &current)?;
        match archive_one(&root, &key, cutoff, cancel, &current) {
            Ok(true) => report.archived += 1,
            Err(error @ (Error::Cancelled | Error::SourceChanged)) => return Err(error),
            _ => report.skipped += 1,
        }
    }
    Ok(report)
}
