//! Original physical pair custody. Contents remain mutable; identity never does.
use super::*;
use std::sync::Mutex;
struct Leaf{path:PathBuf,directory:Directory,held:Mutex<Option<ReceiptJournalCustody>>}
// Restrict conversion to the same local absolute disk namespaces accepted by
// the owning Directory reader. A device/UNC prefix is never URI filename data.
#[cfg(windows)]
pub(super) fn local_disk(path:&Path)->Result<PathBuf>{
 use std::path::{Component,Prefix};let mut parts=path.components();
 let drive=match parts.next(){Some(Component::Prefix(prefix))=>match prefix.kind(){Prefix::Disk(drive)|Prefix::VerbatimDisk(drive)=>drive,_=>return Err(invalid())},_=>return Err(invalid())};
 if !drive.is_ascii_alphabetic()||parts.next()!=Some(Component::RootDir){return Err(invalid());}
 let mut plain=PathBuf::from(format!("{}:\\",char::from(drive.to_ascii_uppercase())));
 for part in parts{match part{Component::Normal(name) if name!="."&&name!=".."=>plain.push(name),_=>return Err(invalid())}}
 if !plain.is_absolute(){return Err(invalid());}Ok(plain)
}
#[cfg(unix)]
pub(super) fn local_disk(path: &Path) -> Result<PathBuf> {
    use std::{os::unix::ffi::OsStrExt, path::Component};
    let bytes = path.as_os_str().as_bytes();
    if !bytes.starts_with(b"/") || bytes.starts_with(b"//") || bytes.contains(&0) {
        return Err(invalid());
    }
    let mut parts = path.components();
    if parts.next() != Some(Component::RootDir) { return Err(invalid()); }
    let mut local = PathBuf::from("/");
    for part in parts {
        match part {
            Component::Normal(name) => local.push(name),
            _ => return Err(invalid()),
        }
    }
    Ok(local)
}
#[cfg(not(any(windows, unix)))]
pub(super) fn local_disk(_: &Path) -> Result<PathBuf> { Err(invalid()) }

pub(super) fn sqlite_disk_uri(path:&Path)->Result<String>{
 let plain=local_disk(path)?;
 let raw=plain.to_str().ok_or_else(invalid)?;
 #[cfg(windows)]
 let raw=raw.replace('\\',"/");
 let mut uri=String::from(if cfg!(windows) {"file:///"} else {"file://"});
 for byte in raw.bytes(){if byte.is_ascii_alphanumeric()||b"/:._-~".contains(&byte){uri.push(byte as char);}else{uri.push_str(&format!("%{byte:02X}"));}}uri.push_str("?mode=rw");Ok(uri)
}
impl Leaf{
 fn capture(path:&Path)->Result<Self>{path_check(path)?;let directory=Directory::capture(path.parent().ok_or_else(invalid)?)?;
  let held=if path.try_exists().map_err(|_|invalid())?{Some(ReceiptJournalCustody::capture_existing(path)?)}else{None};
  let value=Self{path:path.into(),directory,held:Mutex::new(held)};value.current()?;Ok(value)}
 fn current(&self)->Result<()>{self.directory.recheck()?;path_check(&self.path)?;
  if let Some(held)=self.held.lock().map_err(|_|invalid())?.as_ref(){held.current()?;}else{absent(&self.path)?;
   for suffix in["-journal","-wal","-shm"]{let mut p=self.path.as_os_str().to_owned();p.push(suffix);absent(Path::new(&p))?;}}
  self.directory.recheck()}
 fn require_sqlite_path(&self,path:&Path)->Result<()>{
  self.current()?;local_disk(&self.path)?;local_disk(path)?;
  let expected=self.path.canonicalize().map_err(|_|invalid())?;let actual=path.canonicalize().map_err(|_|invalid())?;
  if local_disk(&expected)?!=local_disk(&actual)?{return Err(invalid());}
  self.held.lock().map_err(|_|invalid())?.as_ref().ok_or_else(invalid)?.require_same_file(path)?;self.current()
 }
 fn present(&self)->Result<bool>{self.current()?;Ok(self.held.lock().map_err(|_|invalid())?.is_some())}
 // Only an original producer, while owning the common pair lock, can bind
 // its own just-created physical file. Its own custody is checked at both ends.
 fn adopt(&self,mut original:impl FnMut()->Result<()>)->Result<()>{self.directory.recheck()?;original()?;
  let mut held=self.held.lock().map_err(|_|invalid())?;
  if let Some(value)=held.as_ref(){value.current()?;}else{*held=Some(ReceiptJournalCustody::capture_existing(&self.path)?);}
  drop(held);original()?;self.current()}
}
pub(crate) struct GuildsecretCrossOrigin{economic:Leaf,receipts:Leaf,lock_path:PathBuf}
pub(crate) struct GuildsecretCrossLock{origin:Arc<GuildsecretCrossOrigin>,file:File,custody:ReceiptJournalCustody,started:std::time::Instant}
impl GuildsecretCrossOrigin{
 pub(crate) fn capture(economic:&Path,receipts:&Path)->Result<Arc<Self>>{
  if !economic.is_absolute()||!receipts.is_absolute()||economic==receipts
   ||economic.file_name().and_then(|s|s.to_str())!=Some("diamond_spending.sqlite3")
   ||receipts.file_name().and_then(|s|s.to_str())!=Some("free-rewards-v1.sqlite3"){return Err(invalid());}
  let value=Arc::new(Self{economic:Leaf::capture(economic)?,receipts:Leaf::capture(receipts)?,lock_path:economic.with_extension("guildsecret-free.lock")});value.current()?;Ok(value)
 }
 pub(crate) fn current(&self)->Result<()>{self.economic.current()?;self.receipts.current()}
 pub(crate) fn economic_path(&self)->&Path{&self.economic.path}
 pub(crate) fn receipts_path(&self)->&Path{&self.receipts.path}
 pub(crate) fn lock(self:&Arc<Self>)->Result<GuildsecretCrossLock>{
  self.current()?;path_check(&self.lock_path)?;
  let file=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&self.lock_path).map_err(|_|invalid())?;
  let custody=ReceiptJournalCustody::capture_existing(&self.lock_path)?;custody.current()?;
  // Every supported creator/sender takes this exact physical pair lock BEFORE
  // either SQLite writer lock, so opposite main/ATTACH orientations cannot invert.
  let started=std::time::Instant::now();loop{match fs2::FileExt::try_lock_exclusive(&file){Ok(())=>break,Err(error)=>{
   if error.raw_os_error()!=fs2::lock_contended_error().raw_os_error()||started.elapsed()>=std::time::Duration::from_secs(5){return Err(invalid());}
   std::thread::sleep(std::time::Duration::from_millis(1));
  }}}
  let value=GuildsecretCrossLock{origin:self.clone(),file,custody,started};value.current()?;Ok(value)
 }
}
impl GuildsecretCrossLock{
 pub(crate) fn remaining_sql(&self)->Result<std::time::Duration>{std::time::Duration::from_secs(5).checked_sub(self.started.elapsed()).filter(|left|!left.is_zero()).ok_or_else(invalid)}
 pub(crate) fn current(&self)->Result<()>{self.custody.current()?;let current=OpenOptions::new().read(true).write(true).open(&self.origin.lock_path).map_err(|_|invalid())?;if file_id(&current)?!=file_id(&self.file)?{return Err(invalid());}self.origin.current()?;self.custody.current()}
 pub(crate) fn has_bound_receipts(&self)->Result<bool>{Ok(self.origin.receipts.held.lock().map_err(|_|invalid())?.is_some())}
 pub(crate) fn adopt_economic_after_original_create(&self,original:&DeferredJournalCustody)->Result<()>{
  if original.path()!=self.origin.economic_path(){return Err(invalid());}
  self.custody.current()?;self.origin.receipts.current()?;
  self.origin.economic.adopt(||original.current())?;self.current()
 }
 pub(crate) fn adopt_receipts_after_original_create(&self,mut original:impl FnMut()->Result<()>)->Result<()>{
  self.custody.current()?;self.origin.economic.current()?;self.origin.receipts.adopt(&mut original)?;self.current()
 }
 pub(crate) fn prepare_ordinary_receipts(&self)->Result<()>{
  self.current()?;if !self.origin.receipts.present()?{
   // Explicit original ordinary lazy creation; ATTACH itself always uses mode=rw.
   let file=OpenOptions::new().read(true).write(true).create_new(true).open(self.origin.receipts_path()).map_err(|_|invalid())?;
   let id=file_id(&file)?;self.origin.receipts.adopt(||{
    let current=OpenOptions::new().read(true).write(true).open(self.origin.receipts_path()).map_err(|_|invalid())?;
    if file_id(&current)?!=id||file_id(&file)?!=id{return Err(invalid());}Ok(())})?;
  }self.current()
 }
 pub(crate) fn attach(&self,db:&rusqlite::Connection,main_economic:bool)->Result<bool>{
  self.current()?;if !db.is_autocommit(){return Err(invalid());}
  let other=if main_economic{&self.origin.receipts}else{&self.origin.economic};
  let wanted=if main_economic{&self.origin.economic}else{&self.origin.receipts};
  let actual:PathBuf=db.query_row("SELECT file FROM pragma_database_list WHERE name='main'",[],|r|r.get::<_,String>(0)).map(PathBuf::from).map_err(|_|invalid())?;
  wanted.require_sqlite_path(&actual)?;
  if !other.present()?{self.current()?;return Ok(false);}
  let name=if main_economic{"guildsecret_receipts"}else{"guildsecret_economic"};
  let uri=sqlite_disk_uri(&other.path)?;
  db.execute(&format!("ATTACH DATABASE ? AS {name}"),[uri]).map_err(|_|invalid())?;
  let actual:PathBuf=db.query_row("SELECT file FROM pragma_database_list WHERE name=?",[name],|r|r.get::<_,String>(0)).map(PathBuf::from).map_err(|_|invalid())?;
  other.require_sqlite_path(&actual)?;self.current()?;Ok(true)
 }
 pub(crate) fn origin(&self)->&Arc<GuildsecretCrossOrigin>{&self.origin}
}
impl Drop for GuildsecretCrossLock{fn drop(&mut self){let _=fs2::FileExt::unlock(&self.file);}}
#[cfg(all(test,windows))]
mod uri_tests{
 use super::*;
 #[test]fn guildsecret_r3_windows_disk_and_verbatim_use_identical_absolute_rw_uri_with_utf8_percent_encoding(){
  for path in[r"C:\原始 来源 % 空格\diamond_spending.sqlite3",r"\\?\C:\原始 来源 % 空格\diamond_spending.sqlite3"]{
   assert_eq!(sqlite_disk_uri(Path::new(path)).unwrap(),"file:///C:/%E5%8E%9F%E5%A7%8B%20%E6%9D%A5%E6%BA%90%20%25%20%E7%A9%BA%E6%A0%BC/diamond_spending.sqlite3?mode=rw");
  }
  for path in[r"C:relative.sqlite3",r"relative.sqlite3",r"\\server\share\diamond_spending.sqlite3",r"\\?\GLOBALROOT\Device\HarddiskVolume1\diamond_spending.sqlite3"]{assert!(sqlite_disk_uri(Path::new(path)).is_err());}
 }
}

#[cfg(all(test, unix))]
mod unix_uri_tests {
    use super::*;
    use crate::settings::source_files::interstellar_cross_files::InterstellarCrossOrigin;
    use rusqlite::{Connection, OpenFlags};

    #[test]
    fn original_journal_attach_uses_exact_unix_path_and_refuses_creation() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let suffix = "logs \\%?#";
        let folder = root.join(suffix);
        std::fs::create_dir(&folder).unwrap();
        let economic = folder.join("diamond_spending.sqlite3");
        let receipts = folder.join("free-rewards-v1.sqlite3");
        let uri = sqlite_disk_uri(&economic).unwrap();
        assert!(uri.ends_with("/logs%20%5C%25%3F%23/diamond_spending.sqlite3?mode=rw"));
        for path in ["relative.sqlite3", "//remote/file", "/dir/../file", "/nul\0file"] {
            assert!(sqlite_disk_uri(Path::new(path)).is_err());
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_URI;
        assert!(Connection::open_with_flags(&uri, flags).is_err());
        assert!(!economic.exists());
        Connection::open(&economic).unwrap().execute_batch(
            "CREATE TABLE fixture (state TEXT); INSERT INTO fixture VALUES ('attempted');"
        ).unwrap();
        Connection::open(&receipts).unwrap().execute_batch(
            "CREATE TABLE fixture (state TEXT); INSERT INTO fixture VALUES ('confirmed');"
        ).unwrap();
        let guild = GuildsecretCrossOrigin::capture(&economic, &receipts).unwrap();
        let star = InterstellarCrossOrigin::capture(&economic, &receipts).unwrap();
        for (main, main_economic, kind, expected) in [
            (&receipts, false, "economic", "attempted"),
            (&economic, true, "receipts", "confirmed"),
        ] {
            for family in ["guildsecret", "interstellar"] {
                let db = Connection::open_with_flags(main, flags).unwrap();
                let sql = format!("SELECT state FROM {family}_{kind}.fixture");
                let read = || db.query_row(&sql, [], |row| row.get::<_, String>(0)).unwrap();
                if family == "guildsecret" {
                    let pair = guild.lock().unwrap();
                    assert!(pair.attach(&db, main_economic).unwrap());
                    assert_eq!(read(), expected);
                    pair.current().unwrap();
                } else {
                    let pair = star.lock().unwrap();
                    assert!(pair.attach(&db, main_economic).unwrap());
                    assert_eq!(read(), expected);
                    pair.current().unwrap();
                }
            }
        }
    }
}
