//! Test-only held-child replacement; original source authority remains alive.
use std::{
    fs::{self, File, OpenOptions},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

fn native_id(file:&File)->(u32,u32,u32) {
    let mut info=BY_HANDLE_FILE_INFORMATION::default();
    // The live file owns this handle and the output structure is fully allocated.
    assert_ne!(unsafe {GetFileInformationByHandle(file.as_raw_handle(),&mut info)},0);
    (info.dwVolumeSerialNumber,info.nFileIndexHigh,info.nFileIndexLow)
}
fn directory(path:&Path)->File {
    OpenOptions::new().read(true)
        .share_mode(FILE_SHARE_READ|FILE_SHARE_WRITE|FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS|FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path).unwrap()
}
pub(super) fn replace(path:&Path) {
    let held_parent=directory(path);
    let old_parent=native_id(&held_parent);
    let archive=path.with_extension("cleanup117-original-parent");
    let detached=path.with_extension("cleanup195-held-children");
    let files=fs::read_dir(path).unwrap().map(|entry| {
        let entry=entry.unwrap();
        assert!(entry.file_type().unwrap().is_file());
        let held=File::open(entry.path()).unwrap();
        (entry.file_name(),fs::read(entry.path()).unwrap(),native_id(&held))
    }).collect::<Vec<_>>();

    fs::create_dir(&detached).unwrap();
    for (name,_,_) in &files {fs::rename(path.join(name),detached.join(name)).unwrap();}
    fs::rename(path,&archive).unwrap();
    for (name,bytes,id) in &files {
        fs::rename(detached.join(name),archive.join(name)).unwrap();
        assert_eq!(fs::read(archive.join(name)).unwrap().as_slice(),bytes.as_slice());
        assert_eq!(native_id(&File::open(archive.join(name)).unwrap()),*id);
    }
    fs::create_dir(path).unwrap();
    for (name,bytes,_) in &files {
        fs::write(path.join(name),bytes).unwrap();
        assert_eq!(fs::read(path.join(name)).unwrap().as_slice(),bytes.as_slice());
    }
    assert_eq!(native_id(&held_parent),old_parent);
    assert_eq!(native_id(&directory(&archive)),old_parent);
    assert_ne!(native_id(&directory(path)),old_parent);
    assert!(archive.is_dir());
}
