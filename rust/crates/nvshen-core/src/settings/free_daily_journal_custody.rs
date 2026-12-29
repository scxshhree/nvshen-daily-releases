//! Fixed free-rewards journal file ownership for complete DAILY.
use super::*;
/// Mutable SQLite contents may change, but the original file and parent may not.
#[derive(Clone)]
pub(crate) struct FreeMutableJournalCustody {
    path:PathBuf, directory:Directory, held:Arc<File>, id:FileId,
}
impl FreeMutableJournalCustody {
    pub(crate) fn capture(path:&Path)->Result<Self> {Self::capture_mode(path,true)}
    pub(crate) fn capture_existing(path:&Path)->Result<Self> {Self::capture_mode(path,false)}
    fn capture_mode(path:&Path,create:bool)->Result<Self> {
        if !path.is_absolute() || path.file_name().and_then(|name|name.to_str())!=Some("free-rewards-v1.sqlite3") {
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
        self.original()?;self.directory.recheck()?;path_check(&self.path)?;
        let current=OpenOptions::new().read(true).write(true).open(&self.path).map_err(|_|invalid())?;
        if file_id(&current)?!=self.id {return Err(invalid());}
        for suffix in ["-journal","-wal","-shm"] {
            let mut sibling=self.path.as_os_str().to_owned();sibling.push(suffix);
            path_check(Path::new(&sibling))?;
        }
        self.directory.recheck()?;self.original()
    }
}

/// Same fixed reward journal and original lazy-create ownership.
pub(crate) struct FreeJournalCustody {
    path:PathBuf,directory:Directory,held:std::sync::OnceLock<FreeMutableJournalCustody>,
}
impl FreeJournalCustody {
    pub(crate) fn existed_originally(&self)->bool {self.held.get().is_some()}
    pub(crate) fn capture(path:&Path)->Result<Self> {
        if !path.is_absolute()||path.file_name().and_then(|name|name.to_str())!=Some("free-rewards-v1.sqlite3") {return Err(invalid());}
        path_check(path)?;
        let directory=Directory::capture(path.parent().ok_or_else(invalid)?)?;
        let held=std::sync::OnceLock::new();
        if path.try_exists().map_err(|_|invalid())? {
            let file=OpenOptions::new().read(true).write(true).open(path).map_err(|_|invalid())?;
            if !file.metadata().map_err(|_|invalid())?.is_file() {return Err(invalid());}
            let value=FreeMutableJournalCustody {path:path.into(),directory:directory.clone(),id:file_id(&file)?,held:Arc::new(file)};
            value.current()?;held.set(value).map_err(|_|invalid())?;
        }
        let value=Self {path:path.into(),directory,held};value.current()?;Ok(value)
    }
    pub(crate) fn path(&self)->&Path {&self.path}
    pub(crate) fn physical_identity(&self)->Result<Value>{
        self.current()?;let value=if let Some(held)=self.held.get(){held.physical_identity()?}else{json!({"exists":false,"path":self.path,"parent":self.directory.id()})};self.current()?;Ok(value)
    }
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
        let value=FreeMutableJournalCustody {path:self.path.clone(),directory:self.directory.clone(),id:file_id(&file)?,held:Arc::new(file)};
        value.current()?;self.held.set(value).map_err(|_|invalid())?;self.current()
    }
}


/// Generic ordinary free receipt sender: mutable bytes, exact parent and leaf.
pub(crate) struct ReceiptJournalCustody{path:PathBuf,directory:Directory,held:Arc<File>,id:FileId}
impl ReceiptJournalCustody{
    /// SQLite may report ordinary or canonical VerbatimDisk spelling. It must
    /// still name the original physical file AND original parent directory.
    pub(crate) fn require_same_file(&self,path:&Path)->Result<()>{
        self.current()?;if !path.is_absolute(){return Err(invalid());}path_check(path)?;
        let directory=Directory::capture(path.parent().ok_or_else(invalid)?)?;
        if directory.id()!=self.directory.id(){return Err(invalid());}
        let leaf=OpenOptions::new().read(true).write(true).open(path).map_err(|_|invalid())?;
        if !leaf.metadata().map_err(|_|invalid())?.is_file()||file_id(&leaf)?!=self.id||file_id(&self.held)?!=self.id{return Err(invalid());}
        directory.recheck()?;self.current()
    }

    pub(crate) fn capture_existing(path:&Path)->Result<Self>{
        if !path.is_absolute(){return Err(invalid());}path_check(path)?;let directory=Directory::capture(path.parent().ok_or_else(invalid)?)?;
        let held=OpenOptions::new().read(true).write(true).open(path).map_err(|_|invalid())?;if !held.metadata().map_err(|_|invalid())?.is_file(){return Err(invalid());}
        let value=Self{path:path.into(),directory,id:file_id(&held)?,held:Arc::new(held)};value.current()?;Ok(value)
    }
    pub(crate) fn current(&self)->Result<()>{self.directory.recheck()?;path_check(&self.path)?;let leaf=OpenOptions::new().read(true).write(true).open(&self.path).map_err(|_|invalid())?;
        if file_id(&leaf)?!=self.id||file_id(&self.held)?!=self.id{return Err(invalid());}self.directory.recheck()
    }
}
