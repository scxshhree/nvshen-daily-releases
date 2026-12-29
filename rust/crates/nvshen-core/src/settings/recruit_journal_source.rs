//! Child of the existing source_files module; reuse its physical file identity reader.
use super::*;

pub(crate) struct LegacyCustody {directory:Directory,lock:SourceFile}
impl LegacyCustody {
    pub(crate) fn capture(folder:&Path,locked:&File)->Result<Self> {
        let directory=Directory::capture(folder)?;
        let lock=SourceFile::capture(&folder.join("unattended.lock"),MAX_CARETAKER_LOCK)?.ok_or_else(invalid)?;
        if file_id(locked)?!=lock.mark().id {return Err(invalid());}
        let original=Self {directory,lock};original.current()?;Ok(original)
    }
    pub(in crate::settings) fn matches_workspace(&self,directory:&Directory,lock:&SourceFile)->bool {
        self.directory.path()==directory.path()&&self.directory.id()==directory.id()&&self.lock.mark()==lock.mark()
    }
    pub(crate) fn original(&self)->Result<()> {
        if file_id(&self.lock.0.file)?!=self.lock.mark().id {return Err(invalid());}Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        #[cfg(all(test,windows))]
        let _cost=(crate::transport::arena235::cost235_test("legacy.lock.current"),crate::transport::guildboss::cost_test("legacy.lock.current"));
        self.original()?;
        self.directory.recheck()?;
        {
            #[cfg(all(test,windows))]
            let _read=(crate::transport::arena235::cost235_test("legacy.lock.read"),crate::transport::guildboss::cost_test("legacy.lock.read"));
            self.recheck_lock235()?;
        }
        #[cfg(all(test,windows))]
        after_legacy_lock_read235();
        self.directory.recheck()
    }
    // Only the fixed original source lock uses this bounded leaf. The same
    // complete Directory endpoints still enclose the original ID/mtime/full
    // byte reader; ordinary SourceFile and exclusive owned-handle reads keep
    // their original implementations. This is a fresh check, never a cache.
    fn recheck_lock235(&self)->Result<()> {
        #[cfg(windows)]
        if self.directory.path().is_absolute() {
            let expected=self.directory.path().join("unattended.lock");
            if self.lock.0.path!=expected||self.lock.0.path.parent()!=Some(self.directory.path()) {return Err(invalid());}
            return self.lock.recheck_path223(|path| {
                if path!=expected||path.parent()!=Some(self.directory.path()) {return Err(invalid());}
                let metadata=fs::symlink_metadata(path).map_err(|_|invalid())?;
                use std::os::windows::fs::MetadataExt;
                if !metadata.is_file()||metadata.file_type().is_symlink()||metadata.file_attributes()&0x400!=0 {return Err(invalid());}
                Ok(())
            });
        }
        // Preserve the complete original path reader for relative source paths
        // and every non-Windows target.
        self.lock.recheck()
    }
}

/// Read-only public preflight: preserve original Present or original Absent,
/// never create a source leaf before the full role selection/driver succeeds.
pub(crate) struct ReadOnlyLegacyCustody {directory:Directory,lock:Option<SourceFile>}
impl ReadOnlyLegacyCustody {
    pub(crate) fn capture(folder:&Path)->Result<Self> {
        let directory=Directory::capture(folder)?;
        let lock=SourceFile::capture(&folder.join("unattended.lock"),MAX_CARETAKER_LOCK)?;
        if let Some(file)=&lock {file.hold_shared_lock()?;}
        let value=Self {directory,lock};value.current()?;Ok(value)
    }
    pub(crate) fn current(&self)->Result<()> {
        self.directory.recheck()?;
        match &self.lock {Some(file)=>file.recheck()?,None=>absent(&self.directory.path().join("unattended.lock"))?}
        self.directory.recheck()
    }
}

/// Mutable SQLite contents may change, but the original file and parent may not.
#[derive(Clone)]
pub(crate) struct JournalCustody {
    path:PathBuf, directory:Directory, held:Arc<File>, id:FileId,
}
impl JournalCustody {
    pub(crate) fn capture(path:&Path)->Result<Self> {Self::capture_mode(path,true)}
    pub(crate) fn capture_existing(path:&Path)->Result<Self> {Self::capture_mode(path,false)}
    fn capture_mode(path:&Path,create:bool)->Result<Self> {
        if !path.is_absolute() || path.file_name().and_then(|name|name.to_str())!=Some("diamond_spending.sqlite3") {
            return Err(invalid());
        }
        path_check(path)?;
        let directory=Directory::capture(path.parent().ok_or_else(invalid)?)?;
        let held=OpenOptions::new().read(true).write(true).create(create).truncate(false)
            .open(path).map_err(|_|invalid())?;
        if !held.metadata().map_err(|_|invalid())?.is_file() {return Err(invalid());}
        let custody=Self {path:path.into(),directory,id:file_id(&held)?,held:Arc::new(held)};
        custody.current()?;Ok(custody)
    }
    pub(crate) fn path(&self)->&Path {&self.path}
    pub(crate) fn physical_identity(&self)->Result<Value> {
        self.current()?;
        let value=json!({"exists":true,"path":self.path,"parent":self.directory.id(),"file":self.id});
        self.current()?;Ok(value)
    }
    pub(crate) fn original(&self)->Result<()> {
        if file_id(&self.held)?!=self.id {return Err(invalid());} Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_total=crate::transport::arena235::cost235_test("journal.custody.current");
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_original_before=crate::transport::arena235::cost235_test("journal.custody.original-before");
        self.original()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_journal_original_before);
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_directory_before=crate::transport::arena235::cost235_test("journal.custody.directory-before");
        self.directory.recheck()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_journal_directory_before);
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_path=crate::transport::arena235::cost235_test("journal.custody.path");
        path_check(&self.path)?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_journal_path);
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_open=crate::transport::arena235::cost235_test("journal.custody.open-id");
        let current=OpenOptions::new().read(true).write(true).open(&self.path).map_err(|_|invalid())?;
        if file_id(&current)?!=self.id {return Err(invalid());}
        #[cfg(all(test,windows))] drop(deep_deadline_r1_journal_open);
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_sides=crate::transport::arena235::cost235_test("journal.custody.sidecars");
        for suffix in ["-journal","-wal","-shm"] {
            let mut sibling=self.path.as_os_str().to_owned();sibling.push(suffix);
            path_check(Path::new(&sibling))?;
        }
        #[cfg(all(test,windows))] drop(deep_deadline_r1_journal_sides);
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_directory_after=crate::transport::arena235::cost235_test("journal.custody.directory-after");
        self.directory.recheck()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_journal_directory_after);
        #[cfg(all(test,windows))] let deep_deadline_r1_journal_original_after=crate::transport::arena235::cost235_test("journal.custody.original-after");
        self.original()
    }
}

/// Only this owning constructor can create the exclusive source-lock proof.
/// Re-read lock bytes through the same handle which owns LockFileEx; a second
/// handle cannot read a nonempty exclusively locked Windows byte range.
pub(crate) struct ExclusiveLegacyCustody {file:File,custody:LegacyCustody}
impl ExclusiveLegacyCustody {
    pub(crate) fn capture(folder:&Path)->Result<Self> {
        Self::capture_mode(folder,true)
    }
    pub(crate) fn capture_existing(folder:&Path)->Result<Self> {Self::capture_mode(folder,false)}
    fn capture_mode(folder:&Path,create:bool)->Result<Self> {
        path_check(folder)?;let path=folder.join("unattended.lock");path_check(&path)?;
        let file=OpenOptions::new().read(true).write(true).create(create).truncate(false).open(&path).map_err(|_|invalid())?;
        let custody=LegacyCustody::capture(folder,&file)?;
        fs2::FileExt::try_lock_exclusive(&file).map_err(|_|invalid())?;
        let value=Self {file,custody};value.current()?;Ok(value)
    }
    /// A replacement certificate must name this exact retained source and
    /// original full mark. Read through the handle that owns the exclusive lock.
    pub(in crate::settings) fn current_for_mark(&self,source:&Path,expected:&FileMark)->Result<()> {
        if self.custody.directory.path()!=source
            || self.custody.lock.0.path!=source.join("unattended.lock")
            || self.custody.lock.mark()!=expected {return Err(invalid());}
        self.current()
    }
    pub(crate) fn current(&self)->Result<()> {
        self.custody.original()?;self.custody.directory.recheck()?;
        let path=self.custody.directory.path().join("unattended.lock");path_check(&path)?;
        let current=OpenOptions::new().read(true).open(&path).map_err(|_|invalid())?;
        if file_id(&current)?!=self.custody.lock.mark().id||file_id(&self.file)?!=self.custody.lock.mark().id {return Err(invalid());}
        let before=self.file.metadata().map_err(|_|invalid())?;
        if before.len()!=self.custody.lock.mark().bytes||nanos(before.modified().map_err(|_|invalid())?)?!=self.custody.lock.mark().modified_nanos {return Err(invalid());}
        let mut original=&self.file;original.seek(SeekFrom::Start(0)).map_err(|_|invalid())?;
        let mut raw=Vec::new();original.take(MAX_CARETAKER_LOCK+1).read_to_end(&mut raw).map_err(|_|invalid())?;
        let after=self.file.metadata().map_err(|_|invalid())?;
        if raw!=self.custody.lock.raw()||after.len()!=self.custody.lock.mark().bytes
            ||nanos(after.modified().map_err(|_|invalid())?)?!=self.custody.lock.mark().modified_nanos {return Err(invalid());}
        self.custody.directory.recheck()?;self.custody.original()
    }
}

/// Captures original absence without creating the original SQLite file.
/// Only a later positive native use may create it, exclusively and once.
pub(crate) struct DeferredJournalCustody {
    path:PathBuf,directory:Directory,held:std::sync::OnceLock<JournalCustody>,
}
impl DeferredJournalCustody {
    pub(crate) fn existed_originally(&self)->bool {self.held.get().is_some()}
    pub(crate) fn capture(path:&Path)->Result<Self> {
        if !path.is_absolute()||path.file_name().and_then(|name|name.to_str())!=Some("diamond_spending.sqlite3") {return Err(invalid());}
        path_check(path)?;
        let directory=Directory::capture(path.parent().ok_or_else(invalid)?)?;
        let held=std::sync::OnceLock::new();
        if path.try_exists().map_err(|_|invalid())? {
            let file=OpenOptions::new().read(true).write(true).open(path).map_err(|_|invalid())?;
            if !file.metadata().map_err(|_|invalid())?.is_file() {return Err(invalid());}
            let value=JournalCustody {path:path.into(),directory:directory.clone(),id:file_id(&file)?,held:Arc::new(file)};
            value.current()?;held.set(value).map_err(|_|invalid())?;
        }
        let value=Self {path:path.into(),directory,held};value.current()?;Ok(value)
    }
    pub(crate) fn path(&self)->&Path {&self.path}
    pub(crate) fn original(&self)->Result<()> {
        if self.path.parent()!=Some(self.directory.path())||file_id(&self.directory.held)?!=*self.directory.id() {return Err(invalid());}
        if let Some(held)=self.held.get() {held.original()?;}Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        self.original()?;self.directory.recheck()?;
        if let Some(held)=self.held.get() {held.current()?;}else {
            absent(&self.path)?;
            for suffix in ["-journal","-wal","-shm"] {let mut name=self.path.as_os_str().to_owned();name.push(suffix);absent(Path::new(&name))?;}
        }
        self.directory.recheck()?;self.original()
    }
    pub(crate) fn ensure_present(&self)->Result<()> {
        self.current()?;
        if self.held.get().is_some() {return Ok(());}
        // create_new refuses a late foreign file instead of adopting its history.
        let file=OpenOptions::new().read(true).write(true).create_new(true).open(&self.path).map_err(|_|invalid())?;
        if !file.metadata().map_err(|_|invalid())?.is_file() {return Err(invalid());}
        let value=JournalCustody {path:self.path.clone(),directory:self.directory.clone(),id:file_id(&file)?,held:Arc::new(file)};
        value.current()?;self.held.set(value).map_err(|_|invalid())?;self.current()
    }
}

// An independent TLS hook after this lock's complete successful read and before
// its original final Directory endpoint. No account/config hook is reused.
#[cfg(all(test,windows))]
thread_local! {
    static AFTER_LEGACY_LOCK235:std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const {std::cell::RefCell::new(None)};
}
#[cfg(all(test,windows))]
fn after_legacy_lock_read235() {
    AFTER_LEGACY_LOCK235.with(|slot| {
        if let Some(callback)=slot.borrow_mut().as_mut() {callback();}
    });
}

#[cfg(all(test,windows))]
mod legacy_lock235_tests {
    use super::*;
    use std::sync::{Arc,atomic::{AtomicBool,Ordering}};

    struct ReadHookReset235;
    impl Drop for ReadHookReset235 {
        fn drop(&mut self) {AFTER_LEGACY_LOCK235.with(|slot|{slot.borrow_mut().take();});}
    }
    fn install_lock_read235(callback:impl FnMut()+'static)->ReadHookReset235 {
        AFTER_LEGACY_LOCK235.with(|slot|assert!(slot.borrow_mut().replace(Box::new(callback)).is_none()));
        ReadHookReset235
    }
    struct Junction235(PathBuf);
    impl Drop for Junction235 {fn drop(&mut self) {let _=fs::remove_dir(&self.0);}}
    fn junction235(path:&Path,target:&Path)->Junction235 {
        let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"])
            .arg(path).arg(target).output().unwrap();
        assert!(output.status.success(),"temporary native junction setup failed");
        use std::os::windows::fs::MetadataExt;
        assert_ne!(fs::symlink_metadata(path).unwrap().file_attributes()&0x400,0);
        Junction235(path.into())
    }
    fn capture235(folder:&Path)->(LegacyCustody,File) {
        let path=folder.join("unattended.lock");
        let locked=OpenOptions::new().read(true).write(true).open(&path).unwrap();
        let custody=LegacyCustody::capture(folder,&locked).unwrap();
        assert_eq!(file_id(&locked).unwrap(),custody.lock.mark().id);
        (custody,locked)
    }
    // Move the same retained child out before renaming its Windows parent.
    // No source handle is closed, and the returned directory and file IDs are
    // still the originals. This permits a meaningful final-parent-only test.
    fn retain_parent235(parent:&Path,retained:&Path,scratch:&Path) {
        fs::rename(parent.join("unattended.lock"),scratch).unwrap();
        fs::rename(parent,retained).unwrap();
        fs::rename(scratch,retained.join("unattended.lock")).unwrap();
    }

    #[test]
    fn legacy_lock235_current_retains_full_bytes_mtime_fileid_and_original_lock_handle() {
        for fault in ["bytes-with-restored-mtime","mtime-only","equal-byte-file-replacement","missing"] {
            let root=tempfile::tempdir().unwrap();let path=root.path().join("unattended.lock");
            let bytes=b"original source lock bytes";fs::write(&path,bytes).unwrap();
            let locked=OpenOptions::new().read(true).write(true).open(&path).unwrap();
            fs2::FileExt::try_lock_shared(&locked).unwrap();
            let custody=LegacyCustody::capture(root.path(),&locked).unwrap();
            custody.current().unwrap();custody.current().unwrap();custody.original().unwrap();
            let competing=OpenOptions::new().read(true).write(true).open(&path).unwrap();
            assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err(),"current must retain the caller's shared lock");
            fs2::FileExt::unlock(&locked).unwrap();
            let modified=locked.metadata().unwrap().modified().unwrap();let original_id=file_id(&locked).unwrap();
            match fault {
                "bytes-with-restored-mtime"=>{
                    let mut changed=bytes.to_vec();changed[0]^=1;fs::write(&path,&changed).unwrap();
                    locked.set_times(fs::FileTimes::new().set_modified(modified)).unwrap();
                    assert_eq!(file_id(&File::open(&path).unwrap()).unwrap(),original_id);
                    assert_eq!(fs::metadata(&path).unwrap().len(),bytes.len()as u64);
                    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(),modified);
                },
                "mtime-only"=>{
                    locked.set_times(fs::FileTimes::new().set_modified(modified+std::time::Duration::from_secs(2))).unwrap();
                    assert_eq!(fs::read(&path).unwrap(),bytes);
                },
                "equal-byte-file-replacement"=>{
                    let retained=root.path().join("retained-original-lock");fs::rename(&path,&retained).unwrap();fs::write(&path,bytes).unwrap();
                    let replacement=OpenOptions::new().write(true).open(&path).unwrap();
                    replacement.set_times(fs::FileTimes::new().set_modified(modified)).unwrap();
                    assert_ne!(file_id(&replacement).unwrap(),original_id);
                    assert_eq!(fs::read(&path).unwrap(),fs::read(&retained).unwrap());
                },
                _=>fs::remove_file(&path).unwrap(),
            }
            assert_eq!(custody.current().unwrap_err(),invalid(),"{fault}");
            custody.original().unwrap();assert_eq!(file_id(&locked).unwrap(),original_id);
        }
        // The exclusive implementation must continue to read its nonempty
        // bytes through the same handle that actually owns LockFileEx.
        let root=tempfile::tempdir().unwrap();let path=root.path().join("unattended.lock");
        fs::write(&path,b"nonempty exclusive source lock").unwrap();
        let exclusive=ExclusiveLegacyCustody::capture(root.path()).unwrap();exclusive.current().unwrap();
        let competing=OpenOptions::new().read(true).write(true).open(&path).unwrap();
        assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());
        drop(exclusive);fs2::FileExt::try_lock_exclusive(&competing).unwrap();fs2::FileExt::unlock(&competing).unwrap();
        assert_eq!(fs::read(path).unwrap(),b"nonempty exclusive source lock");
    }

    #[test]
    fn legacy_lock235_final_parent_replacement_after_complete_lock_read_refuses_equal_bytes() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("source");fs::create_dir(&parent).unwrap();
        let path=parent.join("unattended.lock");let bytes=b"retained original lock";fs::write(&path,bytes).unwrap();
        let(custody,locked)=capture235(&parent);let directory_id=custody.directory.id().clone();let lock_id=file_id(&locked).unwrap();
        let source=parent.clone();let retained=root.path().join("retained-source");let retained_read=retained.clone();
        let scratch=root.path().join("detached-original-lock");let fired=Arc::new(AtomicBool::new(false));let flag=fired.clone();
        let _reset=install_lock_read235(move || {
            if !flag.swap(true,Ordering::SeqCst) {
                retain_parent235(&source,&retained,&scratch);fs::create_dir(&source).unwrap();
                fs::write(source.join("unattended.lock"),bytes).unwrap();
            }
        });
        assert_eq!(custody.current().unwrap_err(),invalid());assert!(fired.load(Ordering::SeqCst));
        assert_eq!(Directory::capture(&retained_read).unwrap().id(),&directory_id);
        assert_ne!(Directory::capture(&parent).unwrap().id(),&directory_id);
        assert_eq!(file_id(&File::open(retained_read.join("unattended.lock")).unwrap()).unwrap(),lock_id);
        assert_eq!(fs::read(path).unwrap(),fs::read(retained_read.join("unattended.lock")).unwrap());custody.original().unwrap();
    }

    #[test]
    fn legacy_lock235_same_original_parent_junction_and_present_or_dangling_leaf_reparse_refuse() {
        for fault in ["same-original-parent","dangling-parent","present-leaf","dangling-leaf"] {
            let root=tempfile::tempdir().unwrap();let parent=root.path().join("source");fs::create_dir(&parent).unwrap();
            let path=parent.join("unattended.lock");let bytes=b"same original lock bytes";fs::write(&path,bytes).unwrap();
            let(custody,locked)=capture235(&parent);let lock_id=file_id(&locked).unwrap();
            let retained=root.path().join("retained-source");let scratch=root.path().join("detached-original-lock");
            let target=root.path().join("outside-target");let sentinel=target.join("unattended.lock");
            let junction=match fault {
                "same-original-parent"|"dangling-parent"=>{
                    retain_parent235(&parent,&retained,&scratch);
                    if fault=="same-original-parent" {
                        assert_eq!(file_id(&File::open(retained.join("unattended.lock")).unwrap()).unwrap(),lock_id);
                        let junction=junction235(&parent,&retained);
                        assert_eq!(file_id(&File::open(&path).unwrap()).unwrap(),lock_id);
                        assert_eq!(fs::read(&path).unwrap(),bytes);junction
                    }else{
                        fs::create_dir(&target).unwrap();let junction=junction235(&parent,&target);
                        fs::remove_dir(&target).unwrap();assert!(!target.exists());junction
                    }
                },
                _=>{
                    fs::rename(&path,&scratch).unwrap();
                    fs::create_dir(&target).unwrap();
                    if fault=="present-leaf" {fs::write(&sentinel,b"unrelated target remains").unwrap();}
                    let junction=junction235(&path,&target);
                    if fault=="dangling-leaf" {fs::remove_dir(&target).unwrap();assert!(!target.exists());}
                    junction
                },
            };
            assert_eq!(custody.current().unwrap_err(),invalid(),"{fault}");custody.original().unwrap();
            assert_eq!(file_id(&locked).unwrap(),lock_id);
            if fault=="present-leaf" {assert_eq!(fs::read(sentinel).unwrap(),b"unrelated target remains");}
            drop(junction);
            assert_eq!(fs::read(if fault.ends_with("parent"){retained.join("unattended.lock")}else{scratch}).unwrap(),bytes);
        }
    }
}
