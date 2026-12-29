//! One authenticated pointer selects a complete app-private generation.
use super::{hash,invalid,storage};
use super::transfer::phase;
use fs2::FileExt;
use serde::{Deserialize,Serialize};
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf}};
use zeroize::Zeroizing;
const POINTER:&str="transfer-active.protected";
const STATE:&str="transfer-state.protected";
const ROOTS:&str="data-generations";
const CHECKPOINT:&str="transfer-checkpoint.protected";
const HOLD:&str="transfer-source-hold.protected";

#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct Pointer {schema:u8,id:String,root:String}
#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct State {schema:u8,root:String,ancestors:Vec<String>}
#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {schema:u8,root:String,fingerprint:String}
#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct Hold {schema:u8,root:String,paused:bool}
pub(crate) fn read_small(path:&Path)->Result<Option<Zeroizing<Vec<u8>>>,String>{
    crate::accounts::no_redirect(path).map_err(|_|storage())?;
    let file=match File::open(path){Ok(file)=>file,Err(error)if error.kind()==std::io::ErrorKind::NotFound=>return Ok(None),Err(_)=>return Err(storage())};
    if !file.metadata().map_err(|_|storage())?.is_file(){return Err(storage());}
    let mut raw=Zeroizing::new(Vec::new());file.take(64*1024+1).read_to_end(&mut raw).map_err(|_|storage())?;
    if raw.len()>64*1024{return Err(invalid());}Ok(Some(raw))
}
fn root_name(root:&Path)->Result<String,String>{
    crate::accounts::no_redirect(root).map_err(|_|storage())?;
    let absolute=std::path::absolute(root).map_err(|_|storage())?;
    absolute.to_str().map(str::to_owned).ok_or_else(storage)
}
fn pointer(root:&Path)->Result<Option<Pointer>,String>{
    let Some(raw)=read_small(&root.join(POINTER))? else{return Ok(None);};
    let cipher=std::str::from_utf8(&raw).map_err(|_|invalid())?;
    let plain=crate::credentials::unprotect(cipher).map_err(|_|invalid())?;
    let value:Pointer=serde_json::from_slice(&plain).map_err(|_|invalid())?;
    if value.schema!=1||uuid::Uuid::parse_str(&value.id).is_err()||value.root!=root_name(root)?{return Err(invalid());}
    Ok(Some(value))
}
pub fn folder(root:&Path)->Result<PathBuf,String>{
    let Some(pointer)=pointer(root)? else{return Ok(root.to_owned());};
    let path=root.join(ROOTS).join(pointer.id);
    crate::accounts::no_redirect(&path).map_err(|_|storage())?;
    if !path.is_dir(){return Err(invalid());}Ok(path)
}

/// Repair missing Store companions left by older authenticated imports.
pub fn initialize_active_store_locks(root: &Path) -> Result<(), String> {
    let data = folder(root)?;
    if data == root {
        return Ok(());
    }
    let account = data.join("accounts-v1.json");
    let settings = data.join("settings-v1.protected");
    let account_lock = account.with_extension("lock");
    let settings_lock = settings.with_extension("lock");
    let needs_lock = |document: &Path, lock: &Path| -> Result<bool, String> {
        crate::accounts::no_redirect(lock).map_err(|_| storage())?;
        match fs::metadata(lock) {
            Ok(metadata) if metadata.is_file() => Ok(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                crate::accounts::no_redirect(document).map_err(|_| storage())?;
                document.try_exists().map_err(|_| storage())
            }
            _ => Err(storage()),
        }
    };
    let repair_account = needs_lock(&account, &account_lock)?;
    let repair_settings = needs_lock(&settings, &settings_lock)?;
    if !repair_account && !repair_settings || source_hold(root)? {
        return Ok(());
    }
    let _lease = write_lease(&account)?;
    if repair_account {
        crate::accounts::Store::new(account).snapshot().map_err(|_| invalid())?;
    }
    if repair_settings {
        crate::settings::Store::new(settings).snapshot().map_err(|_| invalid())?;
    }
    for (required, lock) in [(repair_account, account_lock), (repair_settings, settings_lock)] {
        if required {
            let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
                .open(&lock).map_err(|_| storage())?;
            crate::accounts::no_redirect(&lock).map_err(|_| storage())?;
            if !file.metadata().map_err(|_| storage())?.is_file() {
                return Err(storage());
            }
        }
    }
    Ok(())
}
pub(crate) fn ancestors(root:&Path)->Result<Vec<String>,String>{
    let folder=folder(root)?;let Some(raw)=read_small(&folder.join(STATE))?else{return Ok(vec![]);};
    let plain=crate::credentials::unprotect(std::str::from_utf8(&raw).map_err(|_|invalid())?).map_err(|_|invalid())?;
    let state:State=serde_json::from_slice(&plain).map_err(|_|invalid())?;
    if state.schema!=1||state.root!=root_name(root)?||state.ancestors.len()>32||state.ancestors.iter().any(|v|v.len()!=64||!v.bytes().all(|b|b.is_ascii_hexdigit())){return Err(invalid());}
    Ok(state.ancestors)
}
pub struct Exclusive {pub(crate) root:PathBuf,_lock:File}
impl Exclusive {
    pub fn acquire(root:&Path)->Result<Self,String>{
        crate::accounts::no_redirect(root).map_err(|_|storage())?;
        fs::create_dir_all(root).map_err(|_|storage())?;
        let lock_path=root.join(".transfer.lock");crate::accounts::no_redirect(&lock_path).map_err(|_|storage())?;
        let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path).map_err(|_|storage())?;
        lock.try_lock_exclusive().map_err(|_|storage())?;
        Ok(Self{root:root.to_owned(),_lock:lock})
    }
}
/// Held by each owning Store mutation; stale pre-import Store objects cannot publish.
pub fn write_lease(path:&Path)->Result<Option<File>,String>{
    let folder=path.parent().ok_or_else(storage)?;
    let root=if folder.parent().and_then(Path::file_name).and_then(|n|n.to_str())==Some(ROOTS){
        folder.parent().and_then(Path::parent).ok_or_else(storage)?
    }else{folder};
    crate::accounts::no_redirect(root).map_err(|_|storage())?;
    let lock_path=root.join(".transfer.lock");crate::accounts::no_redirect(&lock_path).map_err(|_|storage())?;
    if folder==root&&!lock_path.try_exists().map_err(|_|storage())?&&pointer(root)?.is_none(){
        require_writable(root)?;
        return Ok(None);
    }
    let lock=OpenOptions::new().read(true).write(true).open(lock_path).map_err(|_|storage())?;
    FileExt::try_lock_shared(&lock).map_err(|_|storage())?;
    let actual=std::path::absolute(folder).map_err(|_|storage())?;
    let expected=std::path::absolute(self::folder(root)?).map_err(|_|storage())?;
    if actual!=expected{return Err("数据已迁移到新一代目录，请重新读取后操作".into());}
    require_writable(root)?;
    Ok(Some(lock))
}
fn require_writable(root:&Path)->Result<(),String>{
    #[cfg(windows)]
    crate::legacy_attach::require_ready(root)?;
    if source_hold(root)?{return Err("本机处于迁移暂停，原数据未修改".into());}
    Ok(())
}
pub(crate) struct Staged {root:PathBuf,id:String,path:PathBuf,committed:bool}
impl Staged {
    pub(crate) fn new(lease:&Exclusive)->Result<Self,String>{
        let roots=lease.root.join(ROOTS);crate::accounts::no_redirect(&roots).map_err(|_|storage())?;
        fs::create_dir_all(&roots).map_err(|_|storage())?;let id=uuid::Uuid::new_v4().to_string();let path=roots.join(&id);
        fs::create_dir(&path).map_err(|_|storage())?;fs::create_dir(path.join("legacy")).map_err(|_|storage())?;
        Ok(Self{root:lease.root.clone(),id,path,committed:false})
    }
    pub(crate) fn path(&self)->&Path{&self.path}
    pub(crate) fn write(&self,relative:&str,bytes:&[u8])->Result<(),String>{
        if !super::files::valid_path(relative)||!(relative.starts_with("data/")||relative.starts_with("legacy/")){return Err(invalid());}
        let local=relative.strip_prefix("data/").unwrap_or(relative);
        let destination=self.path.join(local);crate::accounts::no_redirect(&destination).map_err(|_|storage())?;
        fs::create_dir_all(destination.parent().ok_or_else(storage)?).map_err(|_|storage())?;
        let mut file=OpenOptions::new().write(true).create_new(true).open(&destination).map_err(|_|storage())?;
        file.write_all(bytes).and_then(|_|file.sync_all()).map_err(|_|storage())
    }
    pub(crate) fn commit<G>(
        mut self,ancestors:Vec<String>,guard:impl FnOnce()->Result<G,String>,
    )->Result<(),String>{
        let root=root_name(&self.root).map_err(|error|phase("核对迁入工作区位置",error))?;
        let state=State{schema:1,root:root.clone(),ancestors};
        let raw=Zeroizing::new(serde_json::to_vec(&state).map_err(|_|invalid())?);
        let cipher=crate::credentials::protect(&raw).map_err(|_|phase("保护迁移来源索引",storage()))?;
        self.write(&format!("data/{STATE}"),cipher.as_bytes()).map_err(|error|phase("写入迁移来源索引",error))?;
        let value=Pointer{schema:1,id:self.id.clone(),root};
        let raw=Zeroizing::new(serde_json::to_vec(&value).map_err(|_|invalid())?);
        let cipher=crate::credentials::protect(&raw).map_err(|_|phase("保护新工作区索引",storage()))?;
        let mut temporary=tempfile::NamedTempFile::new_in(&self.root).map_err(|_|phase("创建临时工作区索引",storage()))?;
        temporary.write_all(cipher.as_bytes()).and_then(|_|temporary.as_file().sync_all())
            .map_err(|_|phase("保存临时工作区索引",storage()))?;
        let destination=self.root.join(POINTER);
        crate::accounts::no_redirect(&destination).map_err(|_|phase("核对新工作区索引路径",storage()))?;
        let _foreground=guard()?;
        atomic_replace(temporary.path(),&destination).map_err(|error|phase("切换工作区索引",error))?;
        // Nothing after the pointer commit may report failure or remove this generation.
        self.committed=true;Ok(())
    }
}
impl Drop for Staged {
    fn drop(&mut self){
        if !self.committed {
            // The target is the exact UUID directory created above under this app's private root.
            if self.path.parent()==Some(self.root.join(ROOTS).as_path())&&self.path.file_name().and_then(|n|n.to_str())==Some(self.id.as_str())
                &&crate::accounts::no_redirect(&self.path).is_ok(){
                if let(Ok(target),Ok(parent))=(self.path.canonicalize(),self.root.join(ROOTS).canonicalize()){
                    if target.parent()==Some(parent.as_path())&&target.file_name()==self.path.file_name(){let _=fs::remove_dir_all(&target);}
                }
            }
        }
    }
}
#[cfg(windows)]
pub(crate) fn atomic_replace(source:&Path,destination:&Path)->Result<(),String>{
    move_file(source,destination,true)
}
#[cfg(windows)]
pub(crate) fn atomic_create(source:&Path,destination:&Path)->Result<(),String>{
    move_file(source,destination,false)
}
#[cfg(windows)]
fn move_file(source:&Path,destination:&Path,replace:bool)->Result<(),String>{
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_REPLACE_EXISTING,MOVEFILE_WRITE_THROUGH};
    let source:Vec<u16>=source.as_os_str().encode_wide().chain(Some(0)).collect();let destination:Vec<u16>=destination.as_os_str().encode_wide().chain(Some(0)).collect();
    let flags=MOVEFILE_WRITE_THROUGH|if replace{MOVEFILE_REPLACE_EXISTING}else{0};
    if unsafe{MoveFileExW(source.as_ptr(),destination.as_ptr(),flags)}==0{return Err(storage());}Ok(())
}
#[cfg(not(windows))]
fn atomic_replace(source:&Path,destination:&Path)->Result<(),String>{
    fs::rename(source,destination).map_err(|_|storage())?;
    // The rename has committed. A directory fsync failure cannot truthfully be reported as an untouched destination.
    if let Some(parent)=destination.parent(){if let Ok(directory)=File::open(parent){let _=directory.sync_all();}}Ok(())
}
pub(crate) fn pointer_revision(root:&Path)->Result<Option<String>,String>{Ok(read_small(&root.join(POINTER))?.map(|raw|hash(&raw)))}
pub(super) fn has_transfer_state(root: &Path) -> Result<bool, String> {
    for leaf in [STATE, CHECKPOINT, HOLD, "transfer-lineage-v1.protected"] {
        let path = root.join(leaf);
        crate::accounts::no_redirect(&path).map_err(|_| storage())?;
        if path.try_exists().map_err(|_| storage())? {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn has_retained_generation(root: &Path) -> Result<bool, String> {
    let generations = root.join(ROOTS);
    crate::accounts::no_redirect(&generations).map_err(|_| storage())?;
    match fs::read_dir(generations) {
        Ok(mut dirs) => Ok(dirs.next().transpose().map_err(|_| storage())?.is_some()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(storage()),
    }
}
pub(crate) fn checkpoint_matches(root:&Path,fingerprint:&str)->Result<bool,String>{
    let Some(raw)=read_small(&root.join(CHECKPOINT))?else{return Ok(false);};
    let plain=crate::credentials::unprotect(std::str::from_utf8(&raw).map_err(|_|invalid())?).map_err(|_|invalid())?;
    let checkpoint:Checkpoint=serde_json::from_slice(&plain).map_err(|_|invalid())?;
    if checkpoint.schema!=1||checkpoint.root!=root_name(root)?{return Err(invalid());}Ok(checkpoint.fingerprint==fingerprint)
}
pub(crate) fn save_checkpoint(root:&Path,fingerprint:String)->Result<(),String>{
    let checkpoint=Checkpoint{schema:1,root:root_name(root)?,fingerprint};
    let plain=Zeroizing::new(serde_json::to_vec(&checkpoint).map_err(|_|invalid())?);
    let cipher=crate::credentials::protect(&plain).map_err(|_|storage())?;
    let target=root.join(CHECKPOINT);crate::accounts::no_redirect(&target).map_err(|_|storage())?;
    let mut temporary=tempfile::NamedTempFile::new_in(root).map_err(|_|storage())?;
    temporary.write_all(cipher.as_bytes()).and_then(|_|temporary.as_file().sync_all()).map_err(|_|storage())?;
    atomic_replace(temporary.path(),&target)
}
/// Authenticated source pause survives restarting the exporting process.
/// It does not assert ownership on another device or settle any pending action.
pub fn source_hold(root:&Path)->Result<bool,String>{
    let Some(raw)=read_small(&root.join(HOLD))?else{return Ok(false);};
    let plain=crate::credentials::unprotect(std::str::from_utf8(&raw).map_err(|_|invalid())?).map_err(|_|invalid())?;
    let hold:Hold=serde_json::from_slice(&plain).map_err(|_|invalid())?;
    if hold.schema!=1||hold.root!=root_name(root)?{return Err(invalid());}Ok(hold.paused)
}
fn write_hold(root:&Path,paused:bool)->Result<(),String>{
    let hold=Hold{schema:1,root:root_name(root)?,paused};
    let plain=Zeroizing::new(serde_json::to_vec(&hold).map_err(|_|invalid())?);
    let cipher=crate::credentials::protect(&plain).map_err(|_|storage())?;
    let target=root.join(HOLD);crate::accounts::no_redirect(&target).map_err(|_|storage())?;
    let mut temporary=tempfile::NamedTempFile::new_in(root).map_err(|_|storage())?;
    temporary.write_all(cipher.as_bytes()).and_then(|_|temporary.as_file().sync_all()).map_err(|_|storage())?;
    atomic_replace(temporary.path(),&target)
}
pub(crate) fn set_source_hold(lease:&Exclusive)->Result<(),String>{write_hold(&lease.root,true)}
/// Native host invokes this only for an explicit user request to resume this device.
pub fn clear_source_hold(root:&Path)->Result<(),String>{
    let _lease=Exclusive::acquire(root)?;source_hold(root)?;write_hold(root,false)
}
