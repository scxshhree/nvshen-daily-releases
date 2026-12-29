//! Original Python schema-1 files, under the same RID/server digest and lock.
use super::{bad,Result,state};
use crate::settings::account_source::Custody;
use fs2::FileExt;
use serde_json::{json,Value};
use std::{collections::BTreeMap,fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},sync::Mutex};
use crate::stargod::receipts::{FileId,file_id,open_directory,replace,unique_value};
const MAX_FILE:u64=4*1024*1024;
pub(crate) struct Store{root:PathBuf,directory:File,directory_id:FileId,lock:File,lock_id:FileId,expected:Mutex<BTreeMap<String,Custody>>}
fn storage()->String{"戰體洗練原收据目录已变化或正在使用，原记录保留".into()}
fn checked(path:&Path)->Result<()> {crate::accounts::no_redirect(path).map_err(|_|storage())}
fn receipt_name(name:&str)->bool{name.rsplit_once('.').is_some_and(|(_,extension)|extension.eq_ignore_ascii_case("json"))}
fn parse(path:&Path)->Result<Value>{
 checked(path)?;let file=File::open(path).map_err(|_|storage())?;let meta=file.metadata().map_err(|_|storage())?;
 if !meta.is_file()||meta.len()>MAX_FILE{return Err(storage());}let mut raw=Vec::new();file.take(MAX_FILE+1).read_to_end(&mut raw).map_err(|_|storage())?;
 let value=unique_value(&raw).map_err(|_|storage())?;
 if value["schema"]!=1||!matches!(value["status"].as_str(),Some("pending"|"finished"))||!matches!(value["action"].as_str(),Some("roll"|"save"))
  ||value["partner"].as_u64().is_none_or(|n|n==0)||value["item"].as_u64().is_none_or(|n|n==0){return Err(bad());}
 state(&value["before"])?;Ok(value)
}
impl Store{
 pub(crate) fn acquire(source:&Path,rid:u32,server:&str)->Result<std::sync::Arc<Self>>{
  let base=source.join("holy_refine_receipts");checked(&base)?;fs::create_dir_all(&base).map_err(|_|storage())?;
  let root=base.join(crate::legacy_giftcode::role_digest(rid,server)?);checked(&root)?;fs::create_dir_all(&root).map_err(|_|storage())?;
  let directory=open_directory(&root).map_err(|_|storage())?;let directory_id=file_id(&directory).map_err(|_|storage())?;
  let lockpath=root.join("operation.lock");checked(&lockpath)?;let mut options=OpenOptions::new();options.read(true).write(true).create(true).truncate(false);
  #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;options.share_mode(3);}
  let mut lock=options.open(lockpath).map_err(|_|storage())?;lock.try_lock_exclusive().map_err(|_|storage())?;
  if lock.metadata().map_err(|_|storage())?.len()==0{lock.write_all(&[0]).map_err(|_|storage())?;lock.sync_all().map_err(|_|storage())?;}
  let lock_id=file_id(&lock).map_err(|_|storage())?;let mut expected=BTreeMap::new();
  let mut total=0u64;
  for entry in fs::read_dir(&root).map_err(|_|storage())?{let entry=entry.map_err(|_|storage())?;checked(&entry.path())?;
   let name=entry.file_name().into_string().map_err(|_|storage())?;if !receipt_name(&name){continue;}
   total=total.checked_add(entry.metadata().map_err(|_|storage())?.len()).ok_or_else(storage)?;
   if expected.len()>=10000||total>64*1024*1024{return Err(storage());}let custody=Custody::capture(&entry.path(),MAX_FILE)?;let value=parse(&entry.path())?;
   if value["status"]=="pending"{return Err("此角色有原戰體洗練待核实操作，跨日或切换账号均未重发".into());}
   expected.insert(name,custody);
  }
  let store=std::sync::Arc::new(Self{root,directory,directory_id,lock,lock_id,expected:Mutex::new(expected)});store.current()?;Ok(store)
 }
 pub(crate) fn current(&self)->Result<()>{
  if file_id(&self.directory).map_err(|_|storage())?!=self.directory_id||file_id(&open_directory(&self.root).map_err(|_|storage())?).map_err(|_|storage())?!=self.directory_id{return Err(storage());}
  let lockpath=self.root.join("operation.lock");checked(&lockpath)?;let lock=OpenOptions::new().read(true).write(true).open(lockpath).map_err(|_|storage())?;
  if file_id(&lock).map_err(|_|storage())?!=self.lock_id||file_id(&self.lock).map_err(|_|storage())?!=self.lock_id{return Err(storage());}
  let expected=self.expected.lock().map_err(|_|storage())?;let mut names=Vec::new();for entry in fs::read_dir(&self.root).map_err(|_|storage())?{let entry=entry.map_err(|_|storage())?;checked(&entry.path())?;let name=entry.file_name().into_string().map_err(|_|storage())?;if receipt_name(&name){names.push(name);}}
  names.sort();if names!=expected.keys().cloned().collect::<Vec<_>>(){return Err(storage());}for value in expected.values(){value.check_current()?;}Ok(())
 }
 pub(crate) fn prepare(&self,partner:u32,item:u32,action:&str,locks:&[u8],before:&Value,assets:Option<&Value>,cost:u32)->Result<String>{
  let name=format!("{}-{}.json",chrono::Local::now().format("%Y%m%d-%H%M%S-%6f"),&uuid::Uuid::new_v4().simple().to_string()[..8]);
  let value=json!({"schema":1,"status":"pending","partner":partner,"item":item,"action":action,"locks":locks,"before":before,"assets":assets,"cost":cost});self.write(&name,&value,false)?;Ok(name)
 }
 pub(crate) fn finish(&self,name:&str,after:Option<&Value>,not_sent:bool)->Result<()>{
  self.current()?;let path=self.path(name)?;let mut value=parse(&path)?;if value["status"]!="pending"{return Err(bad());}
  value["status"]=json!("finished");if let Some(after)=after{value["after"]=after.clone();}if not_sent{value["native_not_sent"]=json!(true);}
  self.write(name,&value,true)
 }
 fn path(&self,name:&str)->Result<PathBuf>{if name.len()>128||!name.ends_with(".json")||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-".contains(&b)){return Err(bad());}let p=self.root.join(name);checked(&p)?;Ok(p)}
 fn write(&self,name:&str,value:&Value,existing:bool)->Result<()>{
  self.current().map_err(|cause|format!("{cause}（收据写入前）"))?;let path=self.path(name)?;if path.exists()!=existing{return Err(storage());}let raw=serde_json::to_vec_pretty(value).map_err(|_|bad())?;if raw.len() as u64>MAX_FILE{return Err(bad());}
  if !existing{let mut file=OpenOptions::new().create_new(true).write(true).open(&path).map_err(|_|storage())?;
   file.write_all(&raw).map_err(|_|storage())?;file.sync_all().map_err(|_|storage())?;drop(file);
   let custody=Custody::capture(&path,MAX_FILE)?;if parse(&path)?!=*value{return Err(storage());}self.expected.lock().map_err(|_|storage())?.insert(name.into(),custody);
   #[cfg(unix)]self.directory.sync_all().map_err(|_|storage())?;
   return self.current();
  }
  let temporary=self.root.join(format!(".{}.tmp",uuid::Uuid::new_v4()));let mut file=OpenOptions::new().create_new(true).write(true).open(&temporary).map_err(|_|storage())?;
  file.write_all(&raw).map_err(|_|storage())?;file.sync_all().map_err(|_|storage())?;drop(file);self.current().map_err(|cause|format!("{cause}（收据替换前）"))?;checked(&path)?;
  // This is only this call's own pending file: acquire refuses any original
  // pending before a Store is returned. Windows MoveFileEx cannot replace the
  // destination while its retained SourceFile handle is still open. Keep the
  // role lock and expected-map mutex, check the complete original once more,
  // then release only that leaf handle for the single atomic replacement.
  let mut expected=self.expected.lock().map_err(|_|storage())?;
  let previous=expected.get(name).ok_or_else(storage)?;previous.check_current()?;let previous_hash=previous.sha256().to_owned();
  let previous_id=file_id(&File::open(&path).map_err(|_|storage())?).map_err(|_|storage())?;
  drop(expected.remove(name).ok_or_else(storage)?);
  if replace(&temporary,&path).is_err(){
   let code=std::io::Error::last_os_error().raw_os_error();
   // A failed replacement never grants a new expected record. Retain the
   // original only when its exact physical file and full original bytes remain.
   if let Ok(original)=Custody::capture(&path,MAX_FILE){if original.sha256()==previous_hash&&File::open(&path).ok().and_then(|file|file_id(&file).ok())==Some(previous_id){expected.insert(name.into(),original);}}
   return Err(format!("{}（收据原子替换，系统错误 {code:?}）",storage()));
  }
  let custody=Custody::capture(&path,MAX_FILE).map_err(|cause|format!("{cause}（新收据读取）"))?;let loaded=parse(&path)?;if loaded!=*value{return Err(storage());}
  expected.insert(name.into(),custody);drop(expected);
  #[cfg(unix)]self.directory.sync_all().map_err(|_|storage())?;
  self.current()
 }
}
