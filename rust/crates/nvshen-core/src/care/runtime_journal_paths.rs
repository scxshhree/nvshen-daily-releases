//! One synchronous physical bracket for the original six journal siblings.
//! It retains no result, source document, cipher head, permission or clock.
use super::*;
use std::path::Path;

fn original(paths:&[PathBuf;6])->Result<()> {
    for path in paths {no_redirect(path).map_err(|_|error())?;}Ok(())
}
#[cfg(not(windows))]
pub(super) fn check(paths:&[PathBuf;6])->Result<()> {original(paths)}

#[cfg(windows)]
fn file_id(file:&File)->Result<(u32,u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
    let mut info=BY_HANDLE_FILE_INFORMATION::default();
    if unsafe {GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0 {return Err(error());}
    Ok((info.dwVolumeSerialNumber,(u64::from(info.nFileIndexHigh)<<32)|u64::from(info.nFileIndexLow)))
}
#[cfg(windows)]
fn open_directory(path:&Path)->Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    let file=std::fs::OpenOptions::new().read(true).custom_flags(0x02000000).open(path).map_err(|_|error())?;
    if !file.metadata().map_err(|_|error())?.is_dir() {return Err(error());}Ok(file)
}
#[cfg(windows)]
pub(super) fn check(paths:&[PathBuf;6])->Result<()> {
    use std::os::windows::fs::MetadataExt;
    let Some(parent)=paths[0].parent().filter(|parent|parent.is_absolute()) else{return original(paths);};
    if paths.iter().any(|path|path.parent()!=Some(parent)||path.file_name().is_none()) {return Err(error());}
    // Preserve the original behavior for a missing parent and relative paths.
    no_redirect(parent).map_err(|_|error())?;
    match fs::symlink_metadata(parent) {
        Err(cause) if cause.kind()==std::io::ErrorKind::NotFound=>return original(paths),
        Ok(metadata) if metadata.is_dir()=>{},
        Ok(_)=>return original(paths),Err(_)=>return Err(error()),
    }
    let held=open_directory(parent)?;let identity=file_id(&held)?;
    let leaves:Result<()>=(|| {
        for (index,path) in paths.iter().enumerate() {
            match fs::symlink_metadata(path) {
                Ok(metadata)=>{
                    if metadata.file_type().is_symlink()||metadata.file_attributes()&0x400!=0 {return Err(error());}
                },
                Err(cause) if cause.kind()==std::io::ErrorKind::NotFound=>{},
                Err(_)=>return Err(error()),
            }
            #[cfg(test)] after_leaf(index,path);
            #[cfg(not(test))] let _=index;
        }Ok(())
    })();
    // Always run the full parent/handle endpoint, even when a leaf refused.
    let parent_after=(|| {
        no_redirect(parent).map_err(|_|error())?;
        if file_id(&held)?!=identity||file_id(&open_directory(parent)?)?!=identity {return Err(error());}
        Ok(())
    })();
    leaves?;parent_after
}

#[cfg(all(test,windows))]
thread_local! {static AFTER:std::cell::RefCell<Option<Box<dyn FnMut(usize,&Path)>>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
fn after_leaf(index:usize,path:&Path) {AFTER.with(|slot| {if let Some(callback)=slot.borrow_mut().as_mut(){callback(index,path);}});}
#[cfg(all(test,windows))]
mod tests {
    use super::*;
    struct Reset;
    impl Drop for Reset {fn drop(&mut self){AFTER.with(|slot|{slot.borrow_mut().take();});}}
    fn hook(callback:impl FnMut(usize,&Path)+'static)->Reset {AFTER.with(|slot|assert!(slot.borrow_mut().replace(Box::new(callback)).is_none()));Reset}
    fn paths(parent:&Path)->[PathBuf;6] {[
        "caretaker.protected","caretaker-events.sqlite3","caretaker-journal.protected",
        "caretaker-events.sqlite3-journal","caretaker-events.sqlite3-wal","caretaker-events.sqlite3-shm",
    ].map(|name|parent.join(name))}
    #[test]
    fn care_paths235_fixed_siblings_match_old_present_absent_and_relative_behavior_without_creation() {
        let root=tempfile::tempdir().unwrap();let values=paths(root.path());
        check(&values).unwrap();assert_eq!(fs::read_dir(root.path()).unwrap().count(),0);
        for path in &values {fs::write(path,b"original").unwrap();}
        assert_eq!(original(&values),check(&values));
        for path in &values {assert_eq!(fs::read(path).unwrap(),b"original");}
        let missing=paths(&root.path().join("missing-parent"));
        assert_eq!(original(&missing),check(&missing));assert!(!root.path().join("missing-parent").exists());
        let relative=paths(Path::new("care-paths235-nonexistent-relative-fixture"));
        assert_eq!(original(&relative),check(&relative));
        let file_parent=root.path().join("parent-is-file");fs::write(&file_parent,b"keep").unwrap();
        assert_eq!(original(&paths(&file_parent)),check(&paths(&file_parent)));
        assert_eq!(fs::read(&file_parent).unwrap(),b"keep");
    }
    struct Junction(PathBuf);
    impl Drop for Junction {fn drop(&mut self){let _=fs::remove_dir(&self.0);}}
    fn junction(path:&Path,target:&Path)->Junction {
        let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"]).arg(path).arg(target).output().unwrap();
        assert!(output.status.success());Junction(path.into())
    }
    #[test]
    fn care_paths235_every_leaf_reparse_and_same_target_parent_junction_still_refuse() {
        let root=tempfile::tempdir().unwrap();let target=root.path().join("target");fs::create_dir(&target).unwrap();
        let parent=root.path().join("parent");fs::create_dir(&parent).unwrap();
        for path in paths(&parent) {
            let link=junction(&path,&target);assert!(original(&paths(&parent)).is_err());assert!(check(&paths(&parent)).is_err());
            assert_eq!(fs::read_dir(&target).unwrap().count(),0);drop(link);
        }
        let alias=root.path().join("alias");let link=junction(&alias,&parent);
        assert!(check(&paths(&alias)).is_err());drop(link);check(&paths(&parent)).unwrap();
    }
    #[test]
    fn care_paths235_parent_equal_byte_replacement_after_last_leaf_cannot_pass_final_identity() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("parent");fs::create_dir(&parent).unwrap();
        let values=paths(&parent);for path in &values {fs::write(path,b"same original bytes").unwrap();}
        let retained=root.path().join("retained");let source=parent.clone();let old=retained.clone();
        let _reset=hook(move |index,_| {if index==5 {
            fs::rename(&source,&old).unwrap();fs::create_dir(&source).unwrap();
            for path in paths(&source) {fs::write(path,b"same original bytes").unwrap();}
        }});
        assert!(check(&values).is_err());
        for (new,old) in values.iter().zip(paths(&retained)) {assert_eq!(fs::read(new).unwrap(),fs::read(old).unwrap());}
    }
    #[test]
    fn care_paths235_reparse_during_leaf_collection_fails_without_touching_foreign_data() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("parent");fs::create_dir(&parent).unwrap();
        let target=root.path().join("target");fs::create_dir(&target).unwrap();fs::write(target.join("keep"),b"keep").unwrap();
        let values=paths(&parent);let leaf=values[5].clone();let foreign=target.clone();
        let retained=std::sync::Arc::new(std::sync::Mutex::new(None));let keep=retained.clone();
        let _reset=hook(move |index,_| {if index==0 {*keep.lock().unwrap()=Some(junction(&leaf,&foreign));}});
        assert!(check(&values).is_err());assert_eq!(fs::read(target.join("keep")).unwrap(),b"keep");
        drop(retained.lock().unwrap().take());
    }
}
