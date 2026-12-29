//! Private historical evidence after an authenticated device transfer.
//! This module cannot create an account guard, source owner or gameplay permit.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::{BTreeMap, BTreeSet}, fs::{File, OpenOptions}, io::{Read, Write, Seek, SeekFrom}, path::{Path, PathBuf}, sync::Arc};
use zeroize::{Zeroize, Zeroizing};

const LEAF:&str="transfer-lineage-v1.protected";
const LIMIT:usize=64*1024*1024;
const MAX_RECORDS:usize=100000;
#[path="migration_legacy_aux.rs"]
mod legacy_aux;
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"迁移历史来源校验失败，原记录保留".into()}
fn digest(raw:&[u8])->String{format!("{:x}",Sha256::digest(raw))}
fn valid_digest(value:&str)->bool{value.len()==64&&value.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}

#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum Database { Spending, Free }
impl Database{fn leaf(self)->&'static str{match self{Self::Spending=>"diamond_spending.sqlite3",Self::Free=>"free-rewards-v1.sqlite3"}}}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Cipher{original:String,plain_base64:String}
impl Drop for Cipher{fn drop(&mut self){self.original.zeroize();self.plain_base64.zeroize();}}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Record{database:Database,sha256:String,paths:BTreeSet<String>,ciphers:BTreeSet<String>}
#[derive(Default,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Portable{records:Vec<Record>,ciphers:BTreeMap<String,Cipher>,runtime:BTreeSet<String>,runtime_source:Option<String>}
#[derive(Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct FileId{volume:u64,index:u64}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Installed{schema:u8,generation:PathBuf,generation_id:FileId,legacy:PathBuf,payload:Portable,runtime_current:Option<String>,bound_files:BTreeMap<String,FileId>}

/// Source capture is called only while the parent owns its quiescent transfer gate.
/// No plaintext from this object may enter public IPC, logs or a temporary file.
pub(crate) struct Capture{payload:Portable,total:usize}
impl Capture{
    pub(crate) fn new()->Self{Self{payload:Portable::default(),total:0}}
    fn cipher(&mut self,encoded:&str)->Result<String>{
        if encoded.len()>4*1024*1024+65536{return Err(bad());}
        let key=digest(encoded.as_bytes());
        if self.payload.ciphers.contains_key(&key){return Ok(key);}
        let plain=historical_unprotect(encoded).map_err(|_|bad())?;
        self.total=self.total.checked_add(plain.len()).and_then(|n|n.checked_add(encoded.len())).ok_or_else(bad)?;
        if self.total>LIMIT{return Err(bad());}
        self.payload.ciphers.insert(key.clone(),Cipher{original:encoded.into(),plain_base64:STANDARD.encode(plain.as_slice())});Ok(key)
    }
    fn visit(&mut self,value:&serde_json::Value,field:Option<&str>,paths:&mut BTreeSet<String>,ciphers:&mut BTreeSet<String>,depth:usize)->Result<()>{
        if depth>128{return Err(bad());}
        match value{
            serde_json::Value::Object(rows)=>for(key,value)in rows{self.visit(value,Some(key),paths,ciphers,depth+1)?;},
            serde_json::Value::Array(rows)=>for value in rows{self.visit(value,None,paths,ciphers,depth+1)?;},
            serde_json::Value::String(text)=>{
                if matches!(field,Some("settingsPath"|"settings_path"|"accountSource"|"source"|"path"|"legacySource"|"importedSource"|"journal"))&&portable_absolute(text){paths.insert(text.clone());}
                if protected(text){ciphers.insert(self.cipher(text)?);}
                else if matches!(field,Some("protected"|"raw_protected_base64"))&&text.len()<=8*1024*1024{
                    if let Ok(raw)=STANDARD.decode(text){if let Ok(encoded)=std::str::from_utf8(&raw){if protected(encoded){ciphers.insert(self.cipher(encoded)?);}}}
                }
                // Strict source snapshots contain canonical JSON text rather than nested values.
                if matches!(field,Some("document"|"document_json"|"original_json")){
                    let nested:serde_json::Value=serde_json::from_str(text).map_err(|_|bad())?;
                    self.visit(&nested,None,paths,ciphers,depth+1)?;
                }
            },_=>{}
        }Ok(())
    }
    /// Capture one exact canonical receipt string from the real SQLite row.
    /// The caller still runs the existing owning receipt verifier before export.
    pub(crate) fn record(&mut self,database:Database,raw:&str)->Result<()>{
        if raw.len()>LIMIT||self.payload.records.len()>=MAX_RECORDS{return Err(bad());}
        let sha256=digest(raw.as_bytes());
        if self.payload.records.iter().any(|r|r.database==database&&r.sha256==sha256){return Ok(());}
        let value:serde_json::Value=serde_json::from_str(raw).map_err(|_|bad())?;
        let(mut paths,mut ciphers)=(BTreeSet::new(),BTreeSet::new());self.visit(&value,None,&mut paths,&mut ciphers,0)?;
        self.payload.records.push(Record{database,sha256,paths,ciphers});Ok(())
    }
    /// Enumerate the actual original JSON evidence fields, preserving row bytes.
    /// Parent separately runs semantic owning verifiers and holds the read snapshot.
    pub(crate) fn database(&mut self,db:&Connection,database:Database)->Result<()>{
        if db.is_autocommit(){return Err("迁移来源数据库须处于同一读取事务".into());}
        let mut tables=db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").map_err(|_|bad())?;
        let names=tables.query_map([],|r|r.get::<_,String>(0)).map_err(|_|bad())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|bad())?;
        if names.len()>512{return Err(bad());}
        for name in names{
            if name.is_empty()||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'){return Err(bad());}
            let mut columns=db.prepare(&format!("PRAGMA table_info({name})")).map_err(|_|bad())?;
            let fields=columns.query_map([],|r|r.get::<_,String>(1)).map_err(|_|bad())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|bad())?;
            for field in ["record_json","before_json","target_json"]{if !fields.iter().any(|f|f==field){continue;}
                let mut statement=db.prepare(&format!("SELECT {field} FROM {name} WHERE {field} IS NOT NULL ORDER BY rowid")).map_err(|_|bad())?;
                let mut rows=statement.query([]).map_err(|_|bad())?;
                while let Some(row)=rows.next().map_err(|_|bad())?{let raw:String=row.get(0).map_err(|_|bad())?;with_record(db,&raw,||self.record(database,&raw),|e|e)?;}
            }
        }Ok(())
    }
    /// Only after runtime_store::journal has verified the complete source chain.
    pub(crate) fn runtime_cipher(&mut self,encoded:&str)->Result<()>{let key=self.cipher(encoded)?;self.payload.runtime.insert(key);Ok(())}
    pub(crate) fn runtime_base(&mut self,raw:Option<&[u8]>)->Result<()>{
        self.payload.runtime_source=raw.map(digest);
        if let Some(raw)=raw{self.runtime_cipher(std::str::from_utf8(raw).map_err(|_|bad())?)?;}Ok(())
    }
    pub(crate) fn runtime_origin_source(&mut self,source:Option<&str>)->Result<()>{if source.is_some_and(|s|!valid_digest(s)){return Err(bad());}self.payload.runtime_source=source.map(str::to_owned);Ok(())}
    pub(crate) fn finish(self)->Result<Zeroizing<Vec<u8>>>{
        let raw=Zeroizing::new(serde_json::to_vec(&self.payload).map_err(|_|bad())?);if raw.len()>LIMIT{return Err(bad());}Ok(raw)
    }
}
fn protected(text:&str)->bool{text.starts_with("dpapi-user-v1:")||text.starts_with("android-keystore-aesgcm-v1:")}
fn checked_portable(raw:&[u8])->Result<Portable>{
    if raw.len()>LIMIT{return Err(bad());}let value:Portable=serde_json::from_slice(raw).map_err(|_|bad())?;
    if value.records.len()>MAX_RECORDS||value.ciphers.len()>MAX_RECORDS||value.runtime.len()>MAX_RECORDS||value.runtime_source.as_deref().is_some_and(|v|!valid_digest(v)){return Err(bad());}
    let mut rows=BTreeSet::new();
    for record in &value.records{if !valid_digest(&record.sha256)||!rows.insert((record.database,record.sha256.as_str()))||record.paths.iter().any(|p|!portable_absolute(p))||record.ciphers.iter().any(|k|!value.ciphers.contains_key(k)){return Err(bad());}}
    for(key,cipher)in &value.ciphers{if *key!=digest(cipher.original.as_bytes())||!protected(&cipher.original)||cipher.plain_base64.len()>8*1024*1024{return Err(bad());}let plain=Zeroizing::new(STANDARD.decode(&cipher.plain_base64).map_err(|_|bad())?);if plain.len()>4*1024*1024||STANDARD.encode(plain.as_slice())!=cipher.plain_base64{return Err(bad());}}
    if value.runtime.iter().any(|k|!value.ciphers.contains_key(k)){return Err(bad());}Ok(value)
}

/// Writes only the new, still inactive private generation. Parent owns publication.
/// `current_runtime` is the exact newly reprotected caretaker base file, if present.
pub(crate) fn install(generation:&Path,legacy:&Path,portable:&[u8],current_runtime:Option<&[u8]>)->Result<()>{
    crate::accounts::no_redirect(generation).map_err(|_|bad())?;crate::accounts::no_redirect(legacy).map_err(|_|bad())?;
    let generation=generation.canonicalize().map_err(|_|bad())?;let legacy=legacy.canonicalize().map_err(|_|bad())?;
    if legacy!=generation.join("legacy"){return Err(bad());}
    let held=open_directory(&generation)?;let generation_id=file_id(&held)?;
    let payload=checked_portable(portable)?;
    if payload.runtime_source.is_some()!=current_runtime.is_some(){return Err(bad());}
    let mut bound_files=BTreeMap::new();
    for relative in ["legacy/diamond_spending.sqlite3","free-rewards-v1.sqlite3","caretaker-events.sqlite3","caretaker-journal.protected"]{
        let path=generation.join(relative);crate::accounts::no_redirect(&path).map_err(|_|bad())?;
        match File::open(&path){Ok(file)=>{if !file.metadata().map_err(|_|bad())?.is_file(){return Err(bad());}bound_files.insert(relative.into(),file_id(&file)?);},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},Err(_)=>return Err(bad())}
    }
    for record in &payload.records{let key=match record.database{Database::Spending=>"legacy/diamond_spending.sqlite3",Database::Free=>"free-rewards-v1.sqlite3"};if !bound_files.contains_key(key){return Err(bad());}}
    let installed=Installed{schema:1,generation:generation.clone(),generation_id,legacy,payload,runtime_current:current_runtime.map(digest),bound_files};
    let plain=Zeroizing::new(serde_json::to_vec(&installed).map_err(|_|bad())?);
    // credentials itself bounds protection payloads at 4 MiB; reject larger lineage,
    // rather than splitting an unauthenticated or incomplete mapping.
    let encoded=Zeroizing::new(crate::credentials::protect(&plain).map_err(|_|bad())?);
    let target=generation.join(LEAF);crate::accounts::no_redirect(&target).map_err(|_|bad())?;
    let mut file=OpenOptions::new().write(true).create_new(true).open(&target).map_err(|_|bad())?;
    file.write_all(encoded.as_bytes()).and_then(|_|file.sync_all()).map_err(|_|bad())?;
    if file_id(&held)?!=installed.generation_id||file_id(&open_directory(&generation)?)?!=installed.generation_id{return Err(bad());}Ok(())
}
fn open_directory(path:&Path)->Result<File>{let mut opts=OpenOptions::new();opts.read(true);#[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;opts.custom_flags(0x02000000);}let file=opts.open(path).map_err(|_|bad())?;if !file.metadata().map_err(|_|bad())?.is_dir(){return Err(bad());}Ok(file)}
#[cfg(windows)]
fn file_id(file:&File)->Result<FileId>{use std::os::windows::io::AsRawHandle;use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};let mut info=BY_HANDLE_FILE_INFORMATION::default();if unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0{return Err(bad());}Ok(FileId{volume:u64::from(info.dwVolumeSerialNumber),index:(u64::from(info.nFileIndexHigh)<<32)|u64::from(info.nFileIndexLow)})}
#[cfg(unix)]
fn file_id(file:&File)->Result<FileId>{use std::os::unix::fs::MetadataExt;let m=file.metadata().map_err(|_|bad())?;Ok(FileId{volume:m.dev(),index:m.ino()})}
#[cfg(not(any(unix,windows)))]fn file_id(_file:&File)->Result<FileId>{Err(bad())}

struct Verified{data:Installed,_held:File,_manifest:File,manifest_sha256:String}
impl Verified{fn current(&self)->Result<()>{let root=&self.data.generation;crate::accounts::no_redirect(root).map_err(|_|bad())?;crate::accounts::no_redirect(&root.join(LEAF)).map_err(|_|bad())?;let mut current=File::open(root.join(LEAF)).map_err(|_|bad())?;if file_id(&self._held)?!=self.data.generation_id||file_id(&open_directory(root)?)?!=self.data.generation_id||file_id(&current)?!=file_id(&self._manifest)?{return Err(bad());}let mut raw=Zeroizing::new(Vec::new());Read::by_ref(&mut current).take((8*1024*1024+1)as u64).read_to_end(&mut raw).map_err(|_|bad())?;if raw.len()>8*1024*1024||digest(&raw)!=self.manifest_sha256{return Err(bad());}Ok(())}}
fn load(root:&Path)->Result<Option<Arc<Verified>>>{
    let path=root.join(LEAF);crate::accounts::no_redirect(&path).map_err(|_|bad())?;
    let mut file=match File::open(&path){Ok(f)=>f,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),Err(_)=>return Err(bad())};
    if !file.metadata().map_err(|_|bad())?.is_file(){return Err(bad());}
    let mut raw=Zeroizing::new(String::new());Read::by_ref(&mut file).take((8*1024*1024+1)as u64).read_to_string(&mut raw).map_err(|_|bad())?;if raw.len()>8*1024*1024{return Err(bad());}
    let plain=crate::credentials::unprotect(&raw).map_err(|_|bad())?;let data:Installed=serde_json::from_slice(&plain).map_err(|_|bad())?;
    let actual=root.canonicalize().map_err(|_|bad())?;
    if data.schema!=1||data.generation!=actual||data.legacy!=actual.join("legacy")||data.runtime_current.as_deref().is_some_and(|v|!valid_digest(v))||data.bound_files.keys().any(|p|!matches!(p.as_str(),"legacy/diamond_spending.sqlite3"|"free-rewards-v1.sqlite3"|"caretaker-events.sqlite3"|"caretaker-journal.protected")){return Err(bad());}
    // Reuse the full portable shape validator without exposing decrypted fields.
    checked_portable(&Zeroizing::new(serde_json::to_vec(&data.payload).map_err(|_|bad())?))?;
    let held=open_directory(&actual)?;let verified=Arc::new(Verified{data,_held:held,_manifest:file,manifest_sha256:digest(raw.as_bytes())});verified.current()?;Ok(Some(verified))
}
struct Active{owner:Arc<Verified>,record:Option<usize>,runtime:bool}
thread_local!{static ACTIVE:RefCell<Vec<Active>>=const{RefCell::new(Vec::new())};}
struct Scope;
impl Drop for Scope{fn drop(&mut self){ACTIVE.with(|v|{v.borrow_mut().pop();});}}
pub(crate) fn active()->bool{ACTIVE.with(|v|!v.borrow().is_empty())}
fn scoped<T,E>(owner:Arc<Verified>,record:Option<usize>,runtime:bool,operation:impl FnOnce()->std::result::Result<T,E>,error:impl Fn(String)->E)->std::result::Result<T,E>{
    owner.current().map_err(&error)?;ACTIVE.with(|v|v.borrow_mut().push(Active{owner:owner.clone(),record,runtime}));let scope=Scope;let result=operation();drop(scope);owner.current().map_err(error)?;result
}
/// It receives the real Connection and exact original canonical row, never IPC data.
pub(crate) fn with_record<T,E>(db:&Connection,raw:&str,operation:impl FnOnce()->std::result::Result<T,E>,error:impl Fn(String)->E)->std::result::Result<T,E>{
    with_record_at(db,"main",raw,operation,error)
}
pub(crate) fn with_record_at<T,E>(db:&Connection,namespace:&str,raw:&str,operation:impl FnOnce()->std::result::Result<T,E>,error:impl Fn(String)->E)->std::result::Result<T,E>{
    if !matches!(namespace,"main"|"guildsecret_economic"|"interstellar_economic"){return Err(error(bad()));}
    let name:String=db.query_row("SELECT file FROM pragma_database_list WHERE name=?",[namespace],|r|r.get(0)).map_err(|_|error(bad()))?;
    let path=Path::new(&name);
    let kind=match path.file_name().and_then(|s|s.to_str()){Some("diamond_spending.sqlite3")=>Database::Spending,Some("free-rewards-v1.sqlite3")=>Database::Free,_=>return operation()};
    let Some(parent)=path.parent()else{return operation();};
    let root=if kind==Database::Spending{parent.parent().filter(|_|parent.file_name().and_then(|s|s.to_str())==Some("legacy"))}else{Some(parent)};
    let Some(root)=root else{return operation();};let Some(owner)=load(root).map_err(&error)?else{return operation();};
    let actual=path.canonicalize().map_err(|_|error(bad()))?;let expected=match kind{Database::Spending=>owner.data.legacy.join(kind.leaf()),Database::Free=>owner.data.generation.join(kind.leaf())};
    if actual!=expected{return Err(error(bad()));}
    let hash=digest(raw.as_bytes());let index=owner.data.payload.records.iter().position(|r|r.database==kind&&r.sha256==hash);
    let key=match kind{Database::Spending=>"legacy/diamond_spending.sqlite3",Database::Free=>"free-rewards-v1.sqlite3"};
    let held=if let Some(id)=owner.data.bound_files.get(key){crate::accounts::no_redirect(&actual).map_err(|_|error(bad()))?;let held=File::open(&actual).map_err(|_|error(bad()))?;if &file_id(&held).map_err(&error)?!=id{return Err(error(bad()));}Some(held)}else{if index.is_some(){return Err(error(bad()));}None};
    // Even new rows enter an empty scope so a nested success cache cannot borrow
    // an old authenticated source from a preceding transferred row in this scan.
    let result=scoped(owner.clone(),index,false,operation,&error);
    if let Some(held)=held{crate::accounts::no_redirect(&actual).map_err(|_|error(bad()))?;if file_id(&held).map_err(&error)?!=file_id(&File::open(&actual).map_err(|_|error(bad()))?).map_err(&error)?{return Err(error(bad()));}}
    result
}
pub(crate) fn with_runtime<T>(base:&Path,operation:impl FnOnce()->Result<T>)->Result<T>{let root=base.parent().ok_or_else(bad)?;let Some(owner)=load(root)?else{return operation();};if base.file_name().and_then(|s|s.to_str())!=Some("caretaker.protected"){return Err(bad());}let mut held=vec![];for key in ["caretaker-events.sqlite3","caretaker-journal.protected"]{if let Some(id)=owner.data.bound_files.get(key){let path=owner.data.generation.join(key);crate::accounts::no_redirect(&path).map_err(|_|bad())?;let file=File::open(&path).map_err(|_|bad())?;if &file_id(&file)?!=id{return Err(bad());}held.push((path,file));}}let result=scoped(owner,None,true,operation,|e|e);for(path,file)in held{crate::accounts::no_redirect(&path).map_err(|_|bad())?;if file_id(&file)?!=file_id(&File::open(&path).map_err(|_|bad())?)?{return Err(bad());}}result}

/// Local absolute paths retain their original behavior. Only exact captured paths
/// in an authenticated active receipt may use another platform's spelling.
pub(crate) fn historical_absolute(path:&Path)->bool{if path.is_absolute(){return true;}let Some(raw)=path.to_str()else{return false;};ACTIVE.with(|v|v.borrow().last().is_some_and(|a|a.record.is_some_and(|i|a.owner.data.payload.records[i].paths.contains(raw))&&portable_absolute(raw)))}
pub(crate) fn historical_join(source:&Path,parts:&[&str])->Option<PathBuf>{
    if parts.iter().any(|s|s.is_empty()||s.contains(['\\','/',':','\0'])||*s=="."||*s==".."){return None;}
    if source.is_absolute(){return Some(parts.iter().fold(source.to_path_buf(),|p,s|p.join(s)));}
    if !historical_absolute(source){return None;}let raw=source.to_str()?;let separator=if windows_absolute(raw){'\\'}else{'/'};
    Some(PathBuf::from(format!("{}{}{}",raw.trim_end_matches(['\\','/']),separator,parts.join(&separator.to_string()))))
}
pub(crate) fn historical_file_name(path:&Path)->Option<&str>{
    if path.is_absolute(){return path.file_name()?.to_str();}
    if !historical_absolute(path){return None;}let raw=path.to_str()?;raw.rsplit(['\\','/']).next().filter(|s|!s.is_empty())
}
pub(crate) fn historical_unprotect(encoded:&str)->std::result::Result<Zeroizing<Vec<u8>>,crate::credentials::Error>{
    historical_unprotect_with(encoded,crate::credentials::unprotect)
}
fn historical_unprotect_with(encoded:&str,native:impl FnOnce(&str)->std::result::Result<Zeroizing<Vec<u8>>,crate::credentials::Error>)->std::result::Result<Zeroizing<Vec<u8>>,crate::credentials::Error>{
    if let Ok(plain)=native(encoded){return Ok(plain);}
    let hash=digest(encoded.as_bytes());ACTIVE.with(|v|{
        let held=v.borrow();let a=held.last().ok_or(crate::credentials::Error::Protection)?;
        a.owner.current().map_err(|_|crate::credentials::Error::Protection)?;
        let allowed=if a.runtime{a.owner.data.payload.runtime.contains(&hash)}else{a.record.is_some_and(|i|a.owner.data.payload.records[i].ciphers.contains(&hash))};
        if !allowed{return Err(crate::credentials::Error::Protection);}let cipher=a.owner.data.payload.ciphers.get(&hash).filter(|c|c.original==encoded).ok_or(crate::credentials::Error::Protection)?;
        Ok(Zeroizing::new(STANDARD.decode(&cipher.plain_base64).map_err(|_|crate::credentials::Error::Protection)?))
    })
}
pub(crate) fn runtime_source_matches(base:&Path,current:Option<&[u8]>,historical:Option<&str>)->bool{
    if current.map(digest).as_deref()==historical{return true;}
    ACTIVE.with(|v|v.borrow().last().is_some_and(|a|a.runtime&&base.file_name().and_then(|s|s.to_str())==Some("caretaker.protected")&&base.parent().and_then(|p|p.canonicalize().ok()).as_ref()==Some(&a.owner.data.generation)&&a.owner.data.runtime_current==current.map(digest)&&a.owner.data.payload.runtime_source.as_deref()==historical&&a.owner.current().is_ok()))
}
fn portable_absolute(raw:&str)->bool{!raw.is_empty()&&!raw.chars().any(char::is_control)&&(windows_absolute(raw)||(raw.starts_with('/')&&!raw.starts_with("//")&&raw.split('/').skip(1).all(|s|!matches!(s,"."|".."))))}
fn windows_absolute(raw:&str)->bool{
    if raw.chars().any(|c|c.is_control()||matches!(c,'<'|'>'|'"'|'|'|'*')){return false;}
    let normalized=raw.replace('/',"\\");let text=normalized.strip_prefix("\\\\?\\").unwrap_or(&normalized);
    let rest=if text.as_bytes().get(0).is_some_and(u8::is_ascii_alphabetic)&&text.as_bytes().get(1)==Some(&b':')&&text.as_bytes().get(2)==Some(&b'\\'){&text[3..]}
        else if let Some(rest)=text.strip_prefix("UNC\\").or_else(||text.strip_prefix("\\\\")){let mut items=rest.split('\\');if items.next().is_none_or(|s|!valid_windows_part(s))||items.next().is_none_or(|s|!valid_windows_part(s)){return false;}return items.all(valid_windows_part);}
        else{return false;};rest.is_empty()||rest.split('\\').all(valid_windows_part)
}
fn valid_windows_part(raw:&str)->bool{!raw.is_empty()&&!matches!(raw,"."|"..")&&!raw.contains([':', '?'])}

const SPENDING_TABLES:&[&str]=&["additional_play_attempts_v1","arena_attempts235_v1","arena_controls_v1","arena_team_attempts_v1","battlepass_runs","blackshop_attempts_v1","bossrealm_attempts_v1","crossarena_attempts_v1","crossladder_attempts_v1","economic_actions","element_attempts_v1","elitematch_attempts_v1","endless2_attempts_v1","entries","equipment_daily_selected_v1","gemrealm_attempts_v1","guild_modes_attempts_v1","guildboss_attempts_v1","guildbox_attempts_v1","guildsecret_attempts_v1","heaven_attempts_v1","helper_attempts_v1","home_progression_attempts_v1","interstellar_attempts_v1","labyrinth_attempts_v1","practise_primus_attempts_v1","pyramid_attempts_v1","quickbattle_actions","recruit_cleanup_attempts_v1","recruit_draw_attempts_v1","shop_purchase_attempts_v1","stargod_draw_attempts_v1","stonedun_attempts_v1","story_sweep_attempts_v1","tower_first_buys","tower_funding_links","tower_sweeps","trial_training_attempts_v1","usegift_attempts_v1"];
const FREE_TABLES:&[&str]=&["free_reward_receipts","formation_receipts_v1","free_reward_resolution","dispatch_claim_receipts_v1","guildwar_box_receipts","hotel_date_runs","hotel_date_steps","giftcode_lifetime_outcomes_v1","giftcode_attempt_mirrors_v1"];
fn identities(db:&Connection,allowed:&[&str],legacy_spending:bool)->Result<Vec<String>>{
    let mut schema=db.prepare("SELECT name,type FROM sqlite_master WHERE type IN ('table','view','trigger') AND name NOT LIKE 'sqlite_%' ORDER BY name").map_err(|_|bad())?;
    let objects=schema.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(|_|bad())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|bad())?;
    let mut result=BTreeSet::new();for(name,kind)in objects{
        let spending_aux=legacy_spending&&["dispatch_rewards","dispatch_debit_proofs_v1","resolution_audit","blocked_send_reconciliation","local_guard_reconciliations","operation_settlement_audit","recruit_daily_observations_v1",crate::spending::entry_roles::TABLE].contains(&name.as_str());
        if kind!="table"||!allowed.contains(&name.as_str())&&!spending_aux{return Err(format!("迁移数据库包含未支持结构 {name}，原文件保留"));}
        let mut statement=db.prepare(&format!("PRAGMA table_info({name})")).map_err(|_|bad())?;let columns=statement.query_map([],|r|r.get::<_,String>(1)).map_err(|_|bad())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|bad())?;
        if columns.iter().any(|c|c=="identity"){
            let mut query=db.prepare(&format!("SELECT DISTINCT identity FROM {name}")).map_err(|_|bad())?;let mut rows=query.query([]).map_err(|_|bad())?;
            while let Some(row)=rows.next().map_err(|_|bad())?{let identity:String=row.get(0).map_err(|_|bad())?;if !valid_digest(&identity)||result.len()>=MAX_RECORDS{return Err(bad());}result.insert(identity);}
        }
    }Ok(result.into_iter().collect())
}
fn file_hash(file:&File)->Result<String>{let mut file=file.try_clone().map_err(|_|bad())?;file.seek(SeekFrom::Start(0)).map_err(|_|bad())?;let mut hash=Sha256::new();let mut buffer=[0u8;65536];let mut total=0u64;loop{let n=file.read(&mut buffer).map_err(|_|bad())?;if n==0{break;}total=total.checked_add(n as u64).ok_or_else(bad)?;if total>512*1024*1024{return Err(bad());}hash.update(&buffer[..n]);}Ok(format!("{:x}",hash.finalize()))}
fn database_phase(phase: &str, error: String) -> String {
    format!("{phase}：{error}")
}
fn sqlite_phase(phase: &str, error: rusqlite::Error) -> String {
    match error.sqlite_error() {
        Some(code) => format!("{phase}（SQLite {}）：{}", code.extended_code, bad()),
        None => database_phase(phase, bad()),
    }
}
fn validate_spending(db:&Connection)->Result<()>{
    let ids=identities(db,SPENDING_TABLES,true).map_err(|error|database_phase("检查消费表结构",error))?;
    legacy_aux::validate(db)?;
    crate::spending::entry_roles::validate_transfer(db).map_err(|_|database_phase("核对消费角色绑定",bad()))?;
    crate::economic::validate_transfer_database(db,&ids)
}
fn database_checked(path:&Path,kind:Database,capture:Option<&mut Capture>,replacement:bool)->Result<()>{
    crate::accounts::no_redirect(path).map_err(|_|database_phase("核对文件路径", bad()))?;
    let mut options=OpenOptions::new();options.read(true);
    #[cfg(windows)]{
        use std::os::windows::fs::OpenOptionsExt;
        // The update helper already holds the SQLite writer reservation.
        options.share_mode(if replacement { 3 } else { 1 });
    }
    let mut held=match options.open(path){Ok(file)=>file,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),Err(error)=>return Err(database_phase(&format!("打开账本文件（{:?}）",error.kind()),bad()))};
    let metadata=held.metadata().map_err(|_|database_phase("核对文件属性",bad()))?;if !metadata.is_file(){return Err(database_phase("核对文件类型",bad()));}let identity=file_id(&held).map_err(|error|database_phase("核对文件标识",error))?;let before=file_hash(&held).map_err(|error|database_phase("读取文件摘要",error))?;
    // SQLite legitimately creates a zero-byte database before its first table.
    let mut wal=false;
    if metadata.len()!=0{held.seek(SeekFrom::Start(0)).map_err(|_|database_phase("读取 SQLite 文件头",bad()))?;let mut header=[0u8;20];held.read_exact(&mut header).map_err(|_|database_phase("读取 SQLite 文件头",bad()))?;
        wal=replacement&&header[18..20]==[2,2];
        if &header[..16]!=b"SQLite format 3\0"||!wal&&header[18..20]!=[1,1]{return Err("迁移数据库须为已停止写入的 SQLite rollback 格式，原文件保留".into());}
    }
    for suffix in ["-journal","-wal","-shm"] {
        let mut name=path.as_os_str().to_owned();name.push(suffix);let side=Path::new(&name);
        crate::accounts::no_redirect(side).map_err(|_|database_phase("核对 SQLite 日志路径",bad()))?;
        let metadata=std::fs::symlink_metadata(side);
        // In WAL mode the live helper owns both sidecars. Do not open a
        // quiescent WAL without them, since SQLite could create them.
        let expected=if wal&&suffix!="-journal" {
            matches!(metadata, Ok(m) if m.is_file())
        } else {
            matches!(metadata, Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        };
        if !expected{return Err("数据库 SQLite 日志不符合只读核对条件，原文件保留".into());}
    }
    let mut db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY|rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|error|sqlite_phase("打开只读连接",error))?;
    db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|error|sqlite_phase("设置等待上限",error))?;db.execute_batch("PRAGMA query_only=ON").map_err(|error|sqlite_phase("启用仅查询模式",error))?;
    let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred).map_err(|error|sqlite_phase("开始只读事务",error))?;
    let integrity:String=tx.query_row("PRAGMA quick_check(1)",[],|r|r.get(0)).map_err(|error|sqlite_phase("检查 SQLite 完整性",error))?;if integrity!="ok"{return Err(database_phase("检查 SQLite 完整性",bad()));}
    let checked=(||->Result<()>{match kind{
        Database::Spending=>validate_spending(&tx)?,
        Database::Free=>{identities(&tx,FREE_TABLES,false).map_err(|error|database_phase("检查奖励表结构",error))?;crate::formation::receipts::validate_transfer(&tx)?;crate::receipts::validate_transfer_database(&tx)?;validate_resolution(&tx).map_err(|error|database_phase("核对奖励确认记录",error))?;}
    }Ok(())})();
    checked.map_err(|error|database_phase("核对账目内容",error))?;
    if let Some(capture)=capture{capture.database(&tx,kind).map_err(|error|database_phase("采集原账目证明",error))?;}
    tx.commit().map_err(|error|sqlite_phase("结束只读事务",error))?;drop(db);
    let recheck = |error| database_phase("复查账本文件",error);
    crate::accounts::no_redirect(path).map_err(|_|recheck(bad()))?;
    if file_id(&held).map_err(recheck)?!=identity||file_id(&File::open(path).map_err(|_|recheck(bad()))?).map_err(recheck)?!=identity||file_hash(&held).map_err(recheck)?!=before{return Err("迁移读取期间数据库已变化，原文件保留".into());}Ok(())
}
fn validate_resolution(db:&Connection)->Result<()>{let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_resolution')",[],|r|r.get(0)).map_err(|_|bad())?;if !exists{return Ok(());}let mut s=db.prepare("SELECT entry_id,original_state,proof,created FROM free_reward_resolution").map_err(|_|bad())?;let mut rows=s.query([]).map_err(|_|bad())?;let mut count=0;while let Some(row)=rows.next().map_err(|_|bad())?{count+=1;if count>MAX_RECORDS{return Err(bad());}let id:String=row.get(0).map_err(|_|bad())?;let state:String=row.get(1).map_err(|_|bad())?;let proof:String=row.get(2).map_err(|_|bad())?;let created:i64=row.get(3).map_err(|_|bad())?;let original:(String,String,String)=db.query_row("SELECT task,state,after_json FROM free_reward_receipts WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|_|bad())?;if state!="attempted"||created<=0||original!=("goldtouch".into(),"confirmed".into(),proof.clone())||!serde_json::from_str::<serde_json::Value>(&proof).map_err(|_|bad())?.is_object(){return Err(bad());}}Ok(())}
/// Collect spending lineage from the read transaction that supplied the packaged bytes.
pub(crate) fn capture_database_snapshot(snapshot:&crate::migration::Captured,data:&Path,legacy:Option<&Path>,capture:&mut Capture)->Result<()>{
    if let Some(legacy)=legacy{
        let path=legacy.join(Database::Spending.leaf());
        (||{
            let Some(db)=snapshot.database(&path) else {
                return if path.try_exists().map_err(|_|bad())?{Err(bad())}else{Ok(())};
            };
            validate_spending(db).map_err(|error|database_phase("核对账目内容",error))?;
            capture.database(db,Database::Spending).map_err(|error|database_phase("采集原账目证明",error))
        })().map_err(|error|format!("钻石账本：{error}"))?;
    }
    database_checked(&data.join(Database::Free.leaf()),Database::Free,Some(capture),false)
        .map_err(|error| format!("奖励账本：{error}"))
}
#[cfg(test)]
pub(crate) fn capture_databases(data:&Path,legacy:Option<&Path>,capture:&mut Capture)->Result<()>{
    let snapshot=crate::migration::Captured::load_for_export(data,legacy)?;
    capture_database_snapshot(&snapshot,data,legacy,capture)
}
pub(crate) fn verify_databases(data:&Path,legacy:Option<&Path>)->Result<()>{
    if let Some(legacy)=legacy{
        database_checked(&legacy.join(Database::Spending.leaf()),Database::Spending,None,false)
            .map_err(|error|database_phase("钻石账本",error))?;
    }
    database_checked(&data.join(Database::Free.leaf()),Database::Free,None,false)
        .map_err(|error|database_phase("奖励账本",error))
}

pub(crate) fn probe_update_journals(data:&Path,spending:&Path)->Result<()>{
    database_checked(spending,Database::Spending,None,true)?;
    database_checked(&data.join(Database::Free.leaf()),Database::Free,None,true)
}

#[cfg(all(test,windows))]
#[path="migration_lineage_tests.rs"]
mod tests;
