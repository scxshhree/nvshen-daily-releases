use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path},
};
#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::GENERIC_WRITE,
    Storage::FileSystem::{
        FileDispositionInfo, FileRenameInfo, SetFileInformationByHandle, DELETE,
        FILE_DISPOSITION_INFO, FILE_RENAME_INFO,
    },
};
pub const MAX_PACKAGE_BYTES: usize = 256 * 1024 * 1024;
pub(super) fn checked(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err("迁移文件路径无效".into());
    }
    let mut current = Some(path);
    while let Some(part) = current {
        match fs::symlink_metadata(part) {
            Ok(meta) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        return Err("迁移文件路径包含重解析点".into());
                    }
                }
                if meta.file_type().is_symlink() {
                    return Err("迁移文件路径包含符号链接".into());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err("迁移文件路径不可读取".into()),
        }
        current = part.parent();
    }
    Ok(())
}
fn options() -> OpenOptions {
    let mut value = OpenOptions::new();
    #[cfg(windows)]
    {
        value.custom_flags(0x00200000).share_mode(0);
    }
    value
}
struct Guard {
    #[cfg(windows)]
    _parents: Vec<File>,
}
fn pin_parents(path: &Path) -> Result<Guard, String> {
    checked(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let mut parents = Vec::new();
        let parent = path.parent().ok_or("迁移文件路径无效")?;
        let ancestors: Vec<_> = parent.ancestors().collect();
        for folder in ancestors.into_iter().rev() {
            // FILE_READ_ATTRIBUTES, share READ|WRITE but no DELETE: directory
            // ancestors cannot be replaced while the selected file is opened.
            let file = OpenOptions::new()
                .access_mode(0x80)
                .share_mode(3)
                .custom_flags(0x02200000)
                .open(folder)
                .map_err(|_| "迁移文件父目录无法固定")?;
            let metadata = file.metadata().map_err(|_| "迁移文件父目录不可读取")?;
            if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
                return Err("迁移文件父目录已变化或包含重解析点".into());
            }
            parents.push(file);
        }
        checked(path)?;
        return Ok(Guard { _parents: parents });
    }
    #[cfg(not(windows))]
    Ok(Guard {})
}
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    read_document(path,MAX_PACKAGE_BYTES)
}
pub(crate) fn read_document(path:&Path,maximum:usize)->Result<Vec<u8>,String>{
    let _guard = pin_parents(path)?;
    let file = options()
        .read(true)
        .open(path)
        .map_err(|_| "迁移文件打开失败")?;
    let meta = file.metadata().map_err(|_| "迁移文件状态读取失败")?;
    if !meta.is_file() || meta.len() > maximum as u64 {
        return Err("文件超过大小限制或不是普通文件".into());
    }
    let mut bytes = Vec::new();
    file.take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "迁移文件读取失败")?;
    checked(path)?;
    if bytes.len() > maximum {
        return Err("文件超过大小限制".into());
    }
    Ok(bytes)
}
pub(crate) fn write_new_document(path: &Path, bytes: &[u8], maximum: usize) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > maximum {
        return Err("导出文件大小无效".into());
    }
    #[cfg(windows)]
    return write_new_document_with(path, |file| file.write_all(bytes));
    #[cfg(not(windows))]
    {
        let _guard = pin_parents(path)?;
        let mut file = options()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|_| "请选择新的文件名，已有文件不会覆盖")?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| "导出文件保存未完成")?;
        checked(path)
    }
}

#[cfg(windows)]
struct StagedDocument {
    file: File,
    published: bool,
}

#[cfg(windows)]
impl Drop for StagedDocument {
    fn drop(&mut self) {
        if !self.published {
            // Delete the owned staging handle, never a path reopened after an error.
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            unsafe {
                SetFileInformationByHandle(
                    self.file.as_raw_handle(),
                    FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
                );
            }
        }
    }
}

#[cfg(windows)]
impl StagedDocument {
    fn publish(mut self, path: &Path) -> io::Result<()> {
        use std::mem::{offset_of, size_of, size_of_val};
        let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let name_offset = offset_of!(FILE_RENAME_INFO, FileName);
        let header_size = size_of::<FILE_RENAME_INFO>();
        let buffer_len = (name_offset + size_of_val(name.as_slice())).max(header_size);
        let mut buffer = vec![FILE_RENAME_INFO::default(); buffer_len.div_ceil(header_size)];
        let header = buffer.as_mut_ptr();
        // The zeroed header keeps ReplaceIfExists false and RootDirectory null.
        // The aligned allocation includes the entire variable-length UTF-16 name.
        let renamed = unsafe {
            (*header).FileNameLength = (size_of_val(name.as_slice()) - size_of::<u16>()) as u32;
            std::ptr::copy_nonoverlapping(
                name.as_ptr(),
                header.cast::<u8>().add(name_offset).cast::<u16>(),
                name.len(),
            );
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileRenameInfo,
                header.cast(),
                buffer_len as u32,
            )
        };
        if renamed == 0 {
            return Err(io::Error::last_os_error());
        }
        self.published = true;
        Ok(())
    }
}

#[cfg(windows)]
fn write_new_document_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), String> {
    let _guard = pin_parents(path)?;
    const NAME_IN_USE: &str = "请选择新的文件名，已有文件不会覆盖";
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(NAME_IN_USE.into()),
    }
    let parent = path.parent().ok_or("迁移文件路径无效")?;
    let temporary = parent.join(format!(".nvshen-export-{}.tmp", uuid::Uuid::new_v4()));
    let file = options()
        .write(true)
        .access_mode(GENERIC_WRITE | DELETE)
        .create_new(true)
        .open(temporary)
        .map_err(|_| "无法在导出目录创建临时文件")?;
    let mut staged = StagedDocument {
        file,
        published: false,
    };
    write(&mut staged.file)
        .and_then(|_| staged.file.sync_all())
        .map_err(|_| "导出文件保存未完成")?;
    checked(path)?;
    staged.publish(path).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            NAME_IN_USE.into()
        } else {
            "无法保存导出文件，已有文件不会覆盖".into()
        }
    })
}
pub fn write_new(path: &Path, sealed: &[u8]) -> Result<(), String> {
    write_new_document(path, sealed, MAX_PACKAGE_BYTES)
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Temporary(std::path::PathBuf);
    impl Temporary {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nvshen-transfer-file-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Temporary {
        fn drop(&mut self) {
            // The exact unique directory created by this test, never an input path.
            let prefix = format!("nvshen-transfer-file-{}-", std::process::id());
            if self.0.parent() == Some(std::env::temp_dir().as_path())
                && self
                    .0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&prefix)
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }
    #[test]
    fn selected_file_roundtrip_and_existing_destination_stays_identical() {
        let root = Temporary::new();
        let path = root.path().join("中文 % export.nvtransfer");
        write_new(&path, b"sealed\0binary").unwrap();
        assert_eq!(read(&path).unwrap(), b"sealed\0binary");
        assert!(write_new(&path, b"replace").is_err());
        assert_eq!(fs::read(path).unwrap(), b"sealed\0binary");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[cfg(windows)]
    #[test]
    fn partial_write_leaves_no_output_and_allows_same_name_retry() {
        let root = Temporary::new();
        let path = root.path().join("retry.zip");
        let error = write_new_document_with(&path, |file| {
            file.write_all(b"partial")?;
            assert!(!path.exists());
            Err(io::Error::other("injected write failure"))
        })
        .unwrap_err();
        assert_eq!(error, "导出文件保存未完成");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        write_new_document(&path, b"complete", 1024).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"complete");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[cfg(windows)]
    #[test]
    fn destination_created_while_staging_is_not_overwritten() {
        let root = Temporary::new();
        let path = root.path().join("race.nvtransfer");
        let result = write_new_document_with(&path, |file| {
            file.write_all(b"new export")?;
            assert!(!path.exists());
            fs::write(&path, b"competing export")
        });
        assert!(result.is_err());
        assert_eq!(fs::read(path).unwrap(), b"competing export");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[test]
    fn paths_and_empty_envelopes_fail_without_any_file() {
        let root = Temporary::new();
        assert!(read(Path::new("content://provider/file")).is_err());
        assert!(write_new(&root.path().join("empty"), b"").is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }
    #[test]
    fn oversize_real_file_is_rejected_before_reading() {
        let root = Temporary::new();
        let path = root.path().join("large");
        let file = File::create(&path).unwrap();
        file.set_len(MAX_PACKAGE_BYTES as u64 + 1).unwrap();
        drop(file);
        assert!(read(&path).is_err());
        assert_eq!(
            fs::metadata(path).unwrap().len(),
            MAX_PACKAGE_BYTES as u64 + 1
        );
    }
    #[cfg(windows)]
    #[test]
    fn selected_package_with_an_active_writer_is_not_read_concurrently() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = Temporary::new();
        let path = root.path().join("active");
        fs::write(&path, b"original-sealed").unwrap();
        let writer = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        assert!(read(&path).is_err());
        drop(writer);
        assert_eq!(read(&path).unwrap(), b"original-sealed");
    }
    #[cfg(unix)]
    #[test]
    fn selected_symlink_never_reads_or_overwrites_its_target() {
        let root = Temporary::new();
        let path = root.path().join("original");
        fs::write(&path, b"unknown").unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read(&link).is_err() && write_new(&link, b"replacement").is_err());
        assert_eq!(fs::read(path).unwrap(), b"unknown");
    }
}
