//! Creation custody, minted only from this call's actual create_new File handle.
use super::*;

/// A source file whose exact captured handle owns its whole-range exclusive lock.
/// No clone or conversion exposes that File or a reusable current decision.
pub(in crate::settings) struct ExclusiveSourceFile {
    fact:SourceFile,parent:Directory,io:std::sync::Mutex<()>,
}
impl ExclusiveSourceFile {
    pub(in crate::settings) fn capture(path:&Path,maximum:u64)->Result<Self>{
        if maximum>MAX_CARETAKER_LOCK{return Err(invalid());}
        let parent=Directory::capture(path.parent().ok_or_else(invalid)?)?;
        let fact=SourceFile::capture(path,maximum)?.ok_or_else(invalid)?;
        // The same exact SourceFile handle is locked and read for its lifetime.
        fact.hold_exclusive_lock()?;
        let value=Self{fact,parent,io:std::sync::Mutex::new(())};value.recheck()?;Ok(value)
    }
    pub(in crate::settings) fn recheck(&self)->Result<()>{
        let _io=self.io.lock().map_err(|_|invalid())?;
        self.parent.recheck()?;path_check(&self.fact.0.path)?;
        if self.fact.0.path.parent()!=Some(self.parent.path())||file_id(&self.fact.0.file)?!=self.fact.mark().id{return Err(invalid());}
        // This newly opened handle supplies current path identity/metadata only.
        // Reading its bytes would conflict with our own Windows LockFileEx.
        let current=File::open(&self.fact.0.path).map_err(|_|invalid())?;
        let before=current.metadata().map_err(|_|invalid())?;
        let held_before=self.fact.0.file.metadata().map_err(|_|invalid())?;
        for metadata in [&before,&held_before]{
            if !metadata.is_file()||metadata.len()!=self.fact.mark().bytes
                ||nanos(metadata.modified().map_err(|_|invalid())?)?!=self.fact.mark().modified_nanos{return Err(invalid());}
        }
        if file_id(&current)?!=self.fact.mark().id{return Err(invalid());}
        // Read through the ORIGINAL handle, never try_clone/duplicate or a new
        // handle. The private mutex serializes its shared file-position access.
        let mut reader=&self.fact.0.file;reader.seek(SeekFrom::Start(0)).map_err(|_|invalid())?;
        let mut position=0usize;let mut buffer=[0u8;4096];
        loop{
            let count=reader.read(&mut buffer).map_err(|_|invalid())?;if count==0{break;}
            let end=position.checked_add(count).ok_or_else(invalid)?;
            if self.fact.raw().get(position..end)!=Some(&buffer[..count]){return Err(invalid());}position=end;
        }
        let after=current.metadata().map_err(|_|invalid())?;
        let held_after=self.fact.0.file.metadata().map_err(|_|invalid())?;
        if position!=self.fact.raw().len()||file_id(&self.fact.0.file)?!=self.fact.mark().id||file_id(&current)?!=self.fact.mark().id{return Err(invalid());}
        for metadata in [&after,&held_after]{
            if !metadata.is_file()||metadata.len()!=self.fact.mark().bytes
                ||nanos(metadata.modified().map_err(|_|invalid())?)?!=self.fact.mark().modified_nanos{return Err(invalid());}
        }
        path_check(&self.fact.0.path)?;
        let final_current=File::open(&self.fact.0.path).map_err(|_|invalid())?;
        let final_metadata=final_current.metadata().map_err(|_|invalid())?;
        if !final_metadata.is_file()||file_id(&final_current)?!=self.fact.mark().id||final_metadata.len()!=self.fact.mark().bytes
            ||nanos(final_metadata.modified().map_err(|_|invalid())?)?!=self.fact.mark().modified_nanos{return Err(invalid());}
        self.parent.recheck()
    }
}

pub(in crate::settings) struct CreatedLeaf { path:PathBuf, parent:Directory, file:File, fact:SourceFile }
// Pins every original ancestor during the actual create/sync/capture span. A
// checked pathname is not a capability to create under a renamed parent.
struct CreationAncestry { held:Vec<(Directory,File)> }
impl CreationAncestry {
    fn capture(parent:&Path)->Result<Self> {
        if !parent.is_absolute() {return Err(invalid());}
        let mut held=Vec::new();
        for path in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
            let directory=Directory::capture(path)?;
            let mut options=OpenOptions::new();options.read(true);
            #[cfg(windows)] {
                use std::os::windows::fs::OpenOptionsExt;
                options.custom_flags(0x02000000|0x00200000).share_mode(1);
            }
            let file=options.open(path).map_err(|_|invalid())?;
            if file_id(&file)?!=*directory.id() {return Err(invalid());}
            directory.recheck()?;held.push((directory,file));
        }
        let value=Self {held};value.current()?;Ok(value)
    }
    fn current(&self)->Result<()> {
        for(directory,file)in &self.held {
            if file_id(file)?!=*directory.id() {return Err(invalid());}directory.recheck()?;
        }
        Ok(())
    }
}
impl CreatedLeaf {
    pub(in crate::settings) fn create(parent:&Directory,path:&Path, bytes:&[u8], maximum:u64) -> Result<Self> {
        if path.parent()!=Some(parent.path()) {return Err(invalid());}
        parent.recheck()?;
        let parents=CreationAncestry::capture(path.parent().ok_or_else(invalid)?)?;
        if parents.held.last().is_none_or(|(held,_)|held.id()!=parent.id()) {return Err(invalid());}
        parent.recheck()?;
        path_check(path)?; absent(path)?;
        let mut options=OpenOptions::new(); options.read(true).write(true).create_new(true);
        #[cfg(windows)] {
            use std::os::windows::fs::OpenOptionsExt;
            // DELETE is required for same-handle disposition of our pending marker.
            options.access_mode(0x80000000|0x40000000|0x00010000).share_mode(1|2|4);
        }
        let mut file=options.open(path).map_err(|_|invalid())?;
        use std::io::Write;
        file.write_all(bytes).and_then(|_|file.sync_all()).map_err(|_|invalid())?;
        let fact=SourceFile::capture(path,maximum)?.ok_or_else(invalid)?;
        if file_id(&file)?!=fact.mark().id {return Err(invalid());}
        let value=Self {path:path.into(),parent:parent.clone(),file,fact}; value.current()?;parents.current()?; Ok(value)
    }
    pub(in crate::settings) fn mark(&self)->&FileMark {self.fact.mark()}
    pub(in crate::settings) fn identity(&self)->FileId {self.fact.mark().id.clone()}
    pub(in crate::settings) fn modified_nanos(&self)->String {self.fact.mark().modified_nanos.to_string()}
    /// Fill our own newly-created record under the pending fence. Its actual
    /// native ID and original native timestamp are now knowable before bytes.
    pub(in crate::settings) fn fill_owned(mut self,bytes:&[u8],maximum:u64)->Result<Self> {
        self.current()?;
        let parents=CreationAncestry::capture(self.path.parent().ok_or_else(invalid)?)?;
        if parents.held.last().is_none_or(|(held,_)|held.id()!=self.parent.id()) {return Err(invalid());}
        self.parent.recheck()?;
        let original=self.file.metadata().map_err(|_|invalid())?.modified().map_err(|_|invalid())?;
        use std::io::Write;
        self.file.seek(SeekFrom::Start(0)).map_err(|_|invalid())?;
        self.file.set_len(0).map_err(|_|invalid())?;
        self.file.write_all(bytes).map_err(|_|invalid())?;
        self.file.set_times(fs::FileTimes::new().set_modified(original)).map_err(|_|invalid())?;
        self.file.sync_all().map_err(|_|invalid())?;
        let fact=SourceFile::capture(&self.path,maximum)?.ok_or_else(invalid)?;
        if file_id(&self.file)?!=fact.mark().id || fact.mark().id!=self.fact.mark().id
            || fact.mark().modified_nanos!=self.fact.mark().modified_nanos {return Err(invalid());}
        self.fact=fact;self.current()?;parents.current()?;Ok(self)
    }
    pub(in crate::settings) fn current(&self)->Result<()> {
        self.parent.recheck()?;
        if file_id(&self.file)?!=self.fact.mark().id {return Err(invalid());}
        self.fact.recheck()?;self.parent.recheck()
    }
    /// Never deletes a path found after creation. A failure leaves the marker.
    pub(in crate::settings) fn remove_owned(self)->Result<()> {
        self.current()?;
        #[cfg(windows)] {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{SetFileInformationByHandle,FileDispositionInfo,FILE_DISPOSITION_INFO};
            let mut disposition=FILE_DISPOSITION_INFO {DeleteFile:true};
            let result=unsafe {SetFileInformationByHandle(self.file.as_raw_handle(),FileDispositionInfo,
                (&mut disposition as *mut FILE_DISPOSITION_INFO).cast(),std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32)};
            if result==0 {return Err(invalid());}
            // All source handles for this marker belong to this value.
            let path=self.path.clone(); drop(self); absent(&path)
        }
        #[cfg(not(windows))] {
            // Current task is Windows. No path-based unlink is substituted for
            // the owned Windows handle; this operation fails closed elsewhere.
            Err("Owned source initialization disposition is unavailable on this platform".into())
        }
    }
}

/// Update/replacement observes a source namespace without initializing it.
pub(crate) struct ReplacementNamespace {inner:ReplacementInner}
enum ReplacementInner { Absent(Directory), Present(super::ExclusiveLegacyCustody) }
impl ReplacementNamespace {
    pub(crate) fn capture(folder:&Path)->Result<Self> {
        let directory=Directory::capture(folder)?;
        let path=folder.join("unattended.lock");
        let inner=if SourceFile::capture(&path,MAX_CARETAKER_LOCK)?.is_some() {
            ReplacementInner::Present(super::ExclusiveLegacyCustody::capture_existing(folder)?)
        } else { absent(&path)?; ReplacementInner::Absent(directory) };
        let value=Self {inner};
        value.current()?; Ok(value)
    }
    /// Only the already-held Present owner can satisfy a certificate's lock.
    /// Absence is observation, never authority to create or adopt that leaf.
    pub(in crate::settings) fn current_for_mark(&self,source:&Path,expected:&FileMark)->Result<()> {
        match &self.inner {
            ReplacementInner::Present(value)=>value.current_for_mark(source,expected),
            ReplacementInner::Absent(_)=>Err(invalid()),
        }
    }
    pub(crate) fn current(&self)->Result<()> {
        match &self.inner {
            ReplacementInner::Present(value)=>value.current(),
            ReplacementInner::Absent(directory)=> {directory.recheck()?;absent(&directory.path().join("unattended.lock"))?;directory.recheck()}
        }
    }
}

#[cfg(all(test,windows))]
mod replacement_owned_mark_tests {
    use super::*;

    #[test]
    fn replacement_owned_mark_reads_original_nonempty_bytes_through_retained_exclusive_handle() {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("source");fs::create_dir(&source).unwrap();
        let path=source.join("unattended.lock");let bytes=b"original nonempty replacement lock";fs::write(&path,bytes).unwrap();
        let fact=SourceFile::capture(&path,MAX_CARETAKER_LOCK).unwrap().unwrap();let mark=fact.mark().clone();
        let owner=ReplacementNamespace::capture(&source).unwrap();
        owner.current_for_mark(&source,&mark).unwrap();owner.current().unwrap();owner.current_for_mark(&source,&mark).unwrap();
        let competing=OpenOptions::new().read(true).write(true).open(&path).unwrap();
        assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());
        assert!(owner.current_for_mark(root.path(),&mark).is_err());
        assert!(owner.current_for_mark(&source,&mark.at_nanos(mark.modified_nanos+1)).is_err());
        let other=root.path().join("other.lock");fs::write(&other,bytes).unwrap();
        let other_file=OpenOptions::new().write(true).open(&other).unwrap();
        other_file.set_times(fs::FileTimes::new().set_modified(fs::metadata(&path).unwrap().modified().unwrap())).unwrap();
        let other_fact=SourceFile::capture(&other,MAX_CARETAKER_LOCK).unwrap().unwrap();
        assert_eq!(other_fact.mark().bytes,mark.bytes);assert_eq!(other_fact.mark().modified_nanos,mark.modified_nanos);assert_eq!(other_fact.mark().hash(),mark.hash());
        assert_ne!(other_fact.mark().id,mark.id);assert!(owner.current_for_mark(&source,other_fact.mark()).is_err());
        owner.current_for_mark(&source,&mark).unwrap();assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());
        drop(owner);fs2::FileExt::try_lock_exclusive(&competing).unwrap();fs2::FileExt::unlock(&competing).unwrap();
        fact.recheck().unwrap();assert_eq!(fs::read(path).unwrap(),bytes);
        // The blackshop role lock uses the same held-handle rule. Ordinary
        // SourceFile still refuses a second-handle byte read while it is held.
        for fault in ["none","mtime","equal-replacement"]{
            let root=tempfile::tempdir().unwrap();let path=root.path().join("original-role.lock");let bytes=b"original full nonempty role lock";
            fs::write(&path,bytes).unwrap();let ordinary=SourceFile::capture(&path,4096).unwrap().unwrap();
            let owner=ExclusiveSourceFile::capture(&path,4096).unwrap();owner.recheck().unwrap();owner.recheck().unwrap();
            assert!(ordinary.recheck().is_err());
            let competing=OpenOptions::new().read(true).write(true).open(&path).unwrap();
            assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());assert!(ExclusiveSourceFile::capture(&path,4096).is_err());
            let other=root.path().join("other-role.lock");fs::write(&other,b"0").unwrap();let other_owner=ExclusiveSourceFile::capture(&other,4096).unwrap();other_owner.recheck().unwrap();
            let modified=fs::metadata(&path).unwrap().modified().unwrap();
            if fault=="mtime"{competing.set_times(fs::FileTimes::new().set_modified(modified+std::time::Duration::from_secs(2))).unwrap();}
            if fault=="equal-replacement"{
                fs::rename(&path,root.path().join("held-original-role.lock")).unwrap();fs::write(&path,bytes).unwrap();
                let replacement=OpenOptions::new().write(true).open(&path).unwrap();replacement.set_times(fs::FileTimes::new().set_modified(modified)).unwrap();
                assert_ne!(file_id(&replacement).unwrap(),owner.fact.mark().id);
            }
            if fault=="none"{owner.recheck().unwrap();}else{assert!(owner.recheck().is_err());}
            assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());
            drop(owner);fs2::FileExt::try_lock_exclusive(&competing).unwrap();fs2::FileExt::unlock(&competing).unwrap();
            assert_eq!(fs::read(&path).unwrap(),bytes);drop(other_owner);
        }
    }

    #[test]
    fn replacement_owned_mark_absence_never_creates_or_adopts_a_present_certificate_leaf() {
        let root=tempfile::tempdir().unwrap();let original=root.path().join("original");let absent_source=root.path().join("absent");
        fs::create_dir(&original).unwrap();fs::create_dir(&absent_source).unwrap();
        let original_path=original.join("unattended.lock");fs::write(&original_path,b"").unwrap();
        let fact=SourceFile::capture(&original_path,MAX_CARETAKER_LOCK).unwrap().unwrap();
        let owner=ReplacementNamespace::capture(&absent_source).unwrap();owner.current().unwrap();
        assert!(owner.current_for_mark(&absent_source,fact.mark()).is_err());assert!(!absent_source.join("unattended.lock").exists());
        fs::write(absent_source.join("unattended.lock"),b"").unwrap();
        assert!(owner.current_for_mark(&absent_source,fact.mark()).is_err());assert!(owner.current().is_err());
        assert_eq!(fs::read(absent_source.join("unattended.lock")).unwrap(),b"");fact.recheck().unwrap();
    }
}
