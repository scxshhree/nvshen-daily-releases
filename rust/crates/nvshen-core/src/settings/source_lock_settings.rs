//! Bridge from a sealed original execution request to local source provenance.
use super::*;
use source_files::{Directory,SourceFile};
use std::sync::Arc;

pub(crate) struct ExecutionLease {
    directory:Directory, lock:SourceFile, protected:SourceFile,
    initialized:Option<stonedun::InitializedSourceLock>,
}
impl ExecutionLease {
    pub(crate) fn current(&self)->Result<()> {
        self.directory.recheck()?;self.lock.recheck()?;self.protected.recheck()?;
        if let Some(initialized)=&self.initialized {initialized.current()?;}
        self.protected.recheck()?;self.lock.recheck()?;self.directory.recheck()
    }
}
impl Store {
    pub(crate) fn check_source_initialization_record(&self,expected:Option<&str>)->Result<()> {
        stonedun::check_record_for_loading(self,expected)
    }
    /// Existing original Present or a fully verified completion needs no
    /// creator request. It still acquires the same complete execution lease.
    pub(crate) fn existing_source_execution(&self,expected:Option<&str>)->Result<Option<Arc<ExecutionLease>>> {
        if stonedun::source_lock_needs_initialization(self,expected)? {return Ok(None);}
        self.capture_source_execution(expected).map(Some)
    }
    fn capture_source_execution(&self,expected:Option<&str>)->Result<Arc<ExecutionLease>> {
        let path=std::path::absolute(&self.path).map_err(|_|storage_error())?;
        let parent=Directory::capture(path.parent().ok_or_else(storage_error)?)?;
        let lock_path=path.with_extension("lock");no_redirect(&lock_path).map_err(|_|storage_error())?;
        let lock=SourceFile::capture(&lock_path,4096)?.ok_or_else(storage_error)?;
        lock.hold_shared_lock()?;
        let protected=SourceFile::capture(&path,MAX_BYTES as u64)?.ok_or_else(storage_error)?;
        if Some(digest(protected.raw())).as_deref()!=expected {return Err(storage_error());}
        let initialized=stonedun::capture_initialized_source_lock(self,expected)?;
        let value=Arc::new(ExecutionLease {directory:parent,lock,protected,initialized});value.current()?;Ok(value)
    }
    #[cfg(all(test,windows))]
    pub(crate) fn source_initialization_strict_previous_for_test(&self,expected:Option<&str>)->Result<()> {
        stonedun::capture_previous(self,expected).map(|_|())
    }
    pub(crate) fn prepare_source_lock(
        &self,expected:Option<&str>,request:&crate::economic_callers::source_initialization::Request,
    )->Result<Arc<ExecutionLease>> {
        request.current()?;
        let path=std::path::absolute(&self.path).map_err(|_|storage_error())?;
        let parent=Directory::capture(path.parent().ok_or_else(storage_error)?)?;
        let lock_path=path.with_extension("lock");no_redirect(&lock_path).map_err(|_|storage_error())?;
        let needs=stonedun::source_lock_needs_initialization(self,expected)?;
        if needs {
            // The same companion lock used by every Store update/import. No
            // active initialized execution can be silently rebound underneath.
            let exclusive=OpenOptions::new().read(true).write(true).open(&lock_path).map_err(|_|storage_error())?;
            exclusive.try_lock_exclusive().map_err(|_|"原设置仍有执行或保存拥有者，未初始化来源")?;
            request.current()?;parent.recheck()?;
            stonedun::initialize_source_lock(self,expected,request)?;
            request.current()?;parent.recheck()?;drop(exclusive);
        }
        let value=self.capture_source_execution(expected)?;
        request.current()?;value.current()?;Ok(value)
    }
}
