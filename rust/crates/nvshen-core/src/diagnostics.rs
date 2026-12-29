//! Offline, redacted diagnostic archives. Never export a raw database, credential file or source filename.
use crate::{accounts::{DiagnosticCredentialContext,Store},diagnostic_redaction::Redactor,legacy_history::full_casefold};
use chrono::{DateTime,Local,NaiveDate};
use flate2::read::MultiGzDecoder;
use serde::Deserialize;
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},fs,io::{self,Cursor,Read,Write},path::{Path,PathBuf},time::SystemTime};
use zeroize::Zeroizing;
use zip::{CompressionMethod,ZipArchive,ZipWriter,write::SimpleFileOptions};
mod native;

const CONFIGS:[&str;4]=["task_params.json","unattended_settings.json","whitelist.json","desktop_settings.json"];
const HIST:usize=8_000_000;
pub const ARCHIVE_LIMIT:usize=12_000_000;
const RESERVE:usize=48_000;
const DIRECTORY_LIMIT:usize=4096;
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"排错资料不可读取，未写入导出文件".into()}
fn big()->String{"排错包超过大小上限".into()}
#[derive(Default,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct Filter{pub label:String,pub date_from:String,pub date_to:String}
pub struct Package{pub bytes:Vec<u8>,pub settings:usize,pub history:usize,pub logs:usize,pub skipped:Vec<String>,context:DiagnosticCredentialContext}
impl Package{
    pub fn current(&self)->Result<()>{self.context.current().map_err(|_|bad())}
}
struct Range{label:String,from:Option<NaiveDate>,to:Option<NaiveDate>}
impl Range{
    fn new(f:&Filter)->Result<Self>{
        fn date(s:&str)->Result<Option<NaiveDate>>{
            if s.is_empty(){return Ok(None);}let d=NaiveDate::parse_from_str(s,"%Y-%m-%d").map_err(|_|"排错日期无效")?;
            if s.len()!=10||d.format("%Y-%m-%d").to_string()!=s{return Err("排错日期无效".into());}Ok(Some(d))
        }
        let from=date(&f.date_from)?;let to=date(&f.date_to)?;
        if from.zip(to).is_some_and(|(a,b)|a>b)||f.label.len()>512||f.label.chars().any(char::is_control){return Err("排错筛选范围无效".into());}
        Ok(Self{label:full_casefold(&f.label).map_err(|_|bad())?,from,to})
    }
    fn day(&self,d:NaiveDate)->bool{self.from.is_none_or(|a|a<=d)&&self.to.is_none_or(|b|d<=b)}
    fn record(&self,label:&str,at:&str)->Result<bool>{
        let d=DateTime::parse_from_rfc3339(at).map_err(|_|bad())?.date_naive();
        Ok(self.day(d)&&(self.label.is_empty()||full_casefold(label).map_err(|_|bad())?.contains(&self.label)))
    }
}
struct Bounded{v:Vec<u8>,max:usize}
impl Write for Bounded{
    fn write(&mut self,b:&[u8])->io::Result<usize>{
        if b.len()>self.max-self.v.len(){return Err(io::Error::other("size"));}
        self.v.extend_from_slice(b);Ok(b.len())
    }
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
fn json_bytes(value:&Value,limit:usize)->Result<Vec<u8>>{
    let mut out=Bounded{v:vec![],max:limit};serde_json::to_writer(&mut out,value).map_err(|_|big())?;Ok(out.v)
}
struct Bundle{files:BTreeMap<String,Vec<u8>>,skip:BTreeSet<&'static str>,size:usize,settings:usize,history:usize,logs:usize}
impl Bundle{
    fn new()->Self{Self{files:BTreeMap::new(),skip:BTreeSet::new(),size:0,settings:0,history:0,logs:0}}
    fn left(&self)->usize{(ARCHIVE_LIMIT-RESERVE).saturating_sub(self.size)}
    fn add(&mut self,name:String,body:Vec<u8>)->Result<()>{
        if body.len()>self.left(){return Err(big());}
        self.size+=body.len();if self.files.insert(name,body).is_some(){return Err(bad());}Ok(())
    }
    fn finish(mut self,red:Redactor,f:&Filter)->Result<Package>{
        let skipped:Vec<String>=self.skip.into_iter().map(str::to_owned).collect();
        let env=json!({"schema":1,"version":red.checked_text(env!("CARGO_PKG_VERSION"))?,"build":red.checked_text(env!("CARGO_PKG_NAME"))?,"executableHash":null,
            "platform":red.checked_text(std::env::consts::OS)?,"label":red.checked_text(&f.label)?,
            "dateFrom":red.checked_text(&f.date_from)?,"dateTo":red.checked_text(&f.date_to)?,
            "settings":self.settings,"history":self.history,"logs":self.logs,"skipped":skipped});
        self.files.insert("environment.json".into(),json_bytes(&env,12_000)?);
        let hashes:BTreeMap<_,_>=self.files.iter().map(|(k,v)|(k.clone(),format!("{:x}",Sha256::digest(v)))).collect();
        let manifest=json!({"schema":1,"kind":"redacted-diagnostics","at":chrono::Utc::now().to_rfc3339(),"files":hashes});
        self.files.insert("manifest.json".into(),json_bytes(&manifest,16_000)?);
        let mut zip=ZipWriter::new(Cursor::new(Vec::new()));
        let opt=SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).unix_permissions(0o600);
        for (name,body) in &self.files{zip.start_file(name,opt).map_err(|_|bad())?;zip.write_all(body).map_err(|_|bad())?;}
        let bytes=zip.finish().map_err(|_|bad())?.into_inner();
        if bytes.len()>ARCHIVE_LIMIT{return Err(big());}
        let mut check=ZipArchive::new(Cursor::new(&bytes)).map_err(|_|bad())?;
        if check.len()!=self.files.len(){return Err(bad());}
        let manifest_bytes=&self.files["manifest.json"];
        let manifest_digest=format!("{:x}",Sha256::digest(manifest_bytes));
        for (name,expected) in hashes.into_iter().chain(std::iter::once(("manifest.json".into(),manifest_digest))){
            let mut file=check.by_name(&name).map_err(|_|bad())?;
            let size=self.files[&name].len();
            if file.size()!=size as u64{return Err(bad());}
            let mut sha=Sha256::new();let count=io::copy(&mut file.by_ref().take(size as u64+1),&mut sha).map_err(|_|bad())?;
            if count!=size as u64||format!("{:x}",sha.finalize())!=expected{return Err(bad());}
        }
        red.current()?;
        Ok(Package{bytes,settings:self.settings,history:self.history,logs:self.logs,skipped,context:red.into_context()})
    }
}

fn dir(path:&Path)->Result<bool>{
    crate::accounts::no_redirect(path).map_err(|_|bad())?;
    match fs::metadata(path){Ok(m)if m.is_dir()=>Ok(true),Err(e)if e.kind()==io::ErrorKind::NotFound=>Ok(false),_=>Err(bad())}
}
struct Candidate{path:PathBuf,name:String,modified:SystemTime,size:u64}
fn candidates(folder:&Path,accept:impl Fn(&str)->bool,budget:&mut usize)->Result<Vec<Candidate>>{
    let mut out=vec![];if !dir(folder)?{return Ok(out);}
    for entry in fs::read_dir(folder).map_err(|_|bad())?{
        *budget=budget.checked_sub(1).ok_or_else(||"排错目录文件太多，无法确认筛选范围".to_string())?;
        let entry=entry.map_err(|_|bad())?;let name=entry.file_name();
        let Some(name)=name.to_str() else{continue;};
        if !accept(name){continue;}
        let path=entry.path();crate::accounts::no_redirect(&path).map_err(|_|bad())?;
        let meta=fs::symlink_metadata(&path).map_err(|_|bad())?;
        if !meta.is_file(){return Err(bad());}
        out.push(Candidate{path,name:name.into(),modified:meta.modified().map_err(|_|bad())?,size:meta.len()});
    }
    if !dir(folder)?{return Err(bad());}Ok(out)
}
fn log_name(name:&str)->bool{
    name.strip_prefix("gui_").and_then(|s|s.split_once(".log")).is_some_and(|(base,ext)|
        !base.is_empty()&&base.len()<=200&&base.chars().all(|c|c.is_ascii_alphanumeric()||matches!(c,'-'|'_'))&&
        (ext.is_empty()||ext.strip_prefix('.').is_some_and(|s|!s.is_empty()&&s.len()<=5&&s.bytes().all(|b|b.is_ascii_digit()))))
}
fn native_log_name(name:&str)->bool{
    let Some(stem)=name.strip_prefix("gui_").and_then(|name|name.strip_suffix(".log")) else{return false;};
    let mut parts=stem.split('_');
    let (Some(time),Some(pid),Some(id),Some(part),None)=(parts.next(),parts.next(),parts.next(),parts.next(),parts.next())else{return false;};
    time.parse::<u64>().is_ok()&&pid.parse::<u32>().is_ok()
        &&id.len()==36&&uuid::Uuid::parse_str(id).is_ok()
        &&part.len()>=4&&part.parse::<u64>().is_ok()
}
fn read_history(path:&Path,gz:bool)->Result<Value>{
    let raw=crate::settings::diagnostic_file(path,HIST as u64)?.ok_or_else(bad)?;
    let plain=if gz{
        let mut data=Zeroizing::new(Vec::new());
        MultiGzDecoder::new(raw.as_slice()).take(HIST as u64+1).read_to_end(&mut data).map_err(|_|bad())?;
        if data.len()>HIST{return Err(big());}data
    }else{raw};
    let value=crate::settings::diagnostic_object(&plain).map_err(|_|bad())?;
    if value["schema"].as_u64()!=Some(1)||!value["result"].is_object()||!value["logs"].is_array()
        ||["at","label","kind"].iter().any(|k|!value[*k].is_string()){return Err(bad());}
    Ok(value)
}
fn legacy_files(base:&Path,filter:&Range,red:&Redactor,bundle:&mut Bundle)->Result<()>{
    for name in CONFIGS{
        let Some(raw)=crate::settings::diagnostic_file(&base.join(name),2_000_000).map_err(|_|bad())? else{continue;};
        let json=crate::settings::diagnostic_object(&raw).map_err(|_|bad())?;
        let body=json_bytes(&red.value(&json)?,bundle.left())?;
        bundle.add(format!("settings/{name}"),body)?;bundle.settings+=1;
    }
    let folder=base.join("result_history");let mut budget=DIRECTORY_LIMIT;
    let mut rows=candidates(&folder,|n|n.ends_with(".json"),&mut budget)?;
    rows.extend(candidates(&folder.join("archive"),|n|n.ends_with(".json.gz"),&mut budget)?);
    // Rotation can briefly leave both copies; use the current JSON before its archived twin.
    fn basename(n:&str)->&str{n.strip_suffix(".gz").unwrap_or(n)}
    rows.sort_by(|a,b|basename(&b.name).cmp(basename(&a.name)).then(a.name.cmp(&b.name)));
    if rows.len()>1000{bundle.skip.insert("history-scan-limit");}
    let mut seen=BTreeSet::new();
    for c in rows.into_iter().take(1000){
        if bundle.history>=50{bundle.skip.insert("history-count-limit");break;}
        if c.size>HIST as u64{bundle.skip.insert("unreadable-history");continue;}
        let value=match read_history(&c.path,c.name.ends_with(".gz")){Ok(v)=>v,Err(_)=>{bundle.skip.insert("unreadable-history");continue;}};
        match filter.record(value["label"].as_str().unwrap(),value["at"].as_str().unwrap()){
            Ok(true)=>{},Ok(false)=>continue,Err(_)=>{bundle.skip.insert("unreadable-history");continue;}
        }
        let key=basename(&c.name);
        if seen.contains(key){bundle.skip.insert("duplicate-history");continue;}
        let Ok(safe)=red.value(&value)else{bundle.skip.insert("unreadable-history");continue;};
        let Ok(body)=json_bytes(&safe,bundle.left())else{bundle.skip.insert("history-size-limit");break;};
        bundle.add(format!("history/legacy-{:03}.json",bundle.history+1),body)?;bundle.history+=1;seen.insert(key.to_owned());
    }
    Ok(())
}
fn session_logs(root:&Path,legacy:Option<&Path>,filter:&Range,red:&Redactor,bundle:&mut Bundle)->Result<()>{
    if !filter.label.is_empty(){bundle.skip.insert("shared-logs-omitted");return Ok(());}
    let mut budget=DIRECTORY_LIMIT;
    let mut logs=candidates(&root.join("session-logs-v1"),native_log_name,&mut budget)?;
    if let Some(base)=legacy{
        logs.extend(candidates(&base.join("logs"),log_name,&mut budget)?);
    }
    logs.retain(|c|filter.day(DateTime::<Local>::from(c.modified).date_naive()));
    logs.sort_by(|a,b|b.modified.cmp(&a.modified).then_with(||a.name.cmp(&b.name)));
    if logs.len()>3{bundle.skip.insert("log-count-limit");}
    for c in logs.into_iter().take(3){
        let Ok(Some(raw))=crate::settings::diagnostic_file(&c.path,2_100_000)else{bundle.skip.insert("unreadable-log");continue;};
        // Do not attribute a replaced/edited log to the earlier date filter.
        let meta=fs::metadata(&c.path).map_err(|_|bad())?;
        if meta.modified().map_err(|_|bad())?!=c.modified||meta.len()!=c.size{return Err(bad());}
        let Ok(text)=red.checked_text(&String::from_utf8_lossy(&raw))else{bundle.skip.insert("unreadable-log");continue;};
        if text.is_empty()&&!raw.is_empty(){bundle.skip.insert("unreadable-log");continue;}
        if text.len()>bundle.left(){bundle.skip.insert("log-size-limit");continue;}
        bundle.add(format!("logs/gui-{:03}.log",bundle.logs+1),text.into_bytes())?;bundle.logs+=1;
    }
    Ok(())
}
pub struct PreparedSessionRows<T> {
    pub rendered:T,
    context:DiagnosticCredentialContext,
}
impl<T> PreparedSessionRows<T> {
    pub fn current(&self)->Result<()>{self.context.current().map_err(|_|bad())}
}

/// Produce redacted log lines without exposing stored credentials to the host.
pub fn prepare_session_rows<T>(
    accounts:&Store, legacy:Option<&Path>, render:impl FnOnce(&mut dyn FnMut(&str)->String)->Result<T>,
)->Result<PreparedSessionRows<T>>{
    let red=Redactor::for_sources(accounts,legacy)?;
    let rendered=render(&mut |field| red.text(field))?;
    red.current()?;
    Ok(PreparedSessionRows{rendered,context:red.into_context()})
}
/// Prepare a single execution record for the clipboard.
pub fn prepare_history_copy(
    accounts: &Store, legacy: Option<&Path>, mut record: crate::history::Record,
) -> Result<PreparedSessionRows<crate::history::Record>> {
    let red=Redactor::for_history_copy(accounts,legacy)?;
    let mask_unknown_task = |task: &mut String| {
        if red.omits_free_text() && !crate::tasks::ENABLED.contains(&task.as_str())
            && !matches!(task.as_str(), "guildrace" | "holy_refine" | "labyrinth_merchant")
        {
            *task = "unknown_task".into();
        }
    };
    let text = |raw: &str| {
        let redacted = red.text(raw);
        if !raw.is_empty() && redacted.is_empty() { "[已省略敏感内容]".into() } else { redacted }
    };
    record.role.name = text(&record.role.name);
    record.stop_reason = record.stop_reason.map(|reason| text(&reason));
    for step in &mut record.steps {
        mask_unknown_task(&mut step.task);
        step.detail = text(&step.detail);
    }
    for outcome in &mut record.results {
        mask_unknown_task(&mut outcome.task);
        outcome.detail = text(&outcome.detail);
        for observation in &mut outcome.observations {
            observation.label = text(&observation.label);
            observation.detail = text(&observation.detail);
        }
    }
    for task in &mut record.remaining {
        mask_unknown_task(task);
    }
    for verification in &mut record.verification {
        mask_unknown_task(&mut verification.task);
    }
    red.current()?;
    Ok(PreparedSessionRows{rendered:record,context:red.into_context()})
}
pub fn redact_session_rows<T>(
    accounts:&Store, legacy:Option<&Path>, render:impl FnOnce(&mut dyn FnMut(&str)->String)->T,
)->Result<T>{
    Ok(prepare_session_rows(accounts,legacy,|redact|Ok(render(redact)))?.rendered)
}

pub fn build(root:&Path,legacy:Option<&Path>,accounts:&Store,filter:&Filter)->Result<Package>{
    build_with_session_logs(root,root,legacy,accounts,filter)
}

pub fn build_with_session_logs(
    root:&Path,session_root:&Path,legacy:Option<&Path>,accounts:&Store,filter:&Filter,
)->Result<Package>{
    let range=Range::new(filter)?;
    if !root.is_absolute()||!session_root.is_absolute()||!dir(root)?||!dir(session_root)?{return Err(bad());}
    if let Some(base)=legacy{if !base.is_absolute()||!dir(base)?{return Err(bad());}}
    let red=Redactor::for_sources(accounts,legacy)?;
    let mut bundle=Bundle::new();
    if let Some(base)=legacy{legacy_files(base,&range,&red,&mut bundle)?;}else{bundle.skip.insert("legacy-source-not-bound");}
    native::collect(root,legacy.is_none(),&range,&red,&mut bundle)?;
    session_logs(session_root,legacy,&range,&red,&mut bundle)?;
    bundle.finish(red,filter)
}

#[cfg(test)]
mod tests{
    use super::*;
    use flate2::{Compression,write::GzEncoder};
    fn fixture()->(tempfile::TempDir,PathBuf,Store){
        let d=tempfile::tempdir().unwrap();let old=d.path().join("old");fs::create_dir_all(old.join("result_history/archive")).unwrap();
        fs::create_dir(old.join("logs")).unwrap();let store=Store::new(d.path().join("accounts.protected"));(d,old,store)
    }
    fn row(label:&str,day:&str,detail:&str)->Vec<u8>{
        serde_json::to_vec(&json!({"schema":1,"at":format!("{day}T23:30:00-07:00"),"label":label,"kind":"run",
            "result":{"details":detail,"state":"ok","token":"structured-token-value"},"logs":["retain-me","source-pass-value"]})).unwrap()
    }
    fn gz(data:&[u8])->Vec<u8>{let mut z=GzEncoder::new(Vec::new(),Compression::fast());z.write_all(data).unwrap();z.finish().unwrap()}
    fn entries(p:&Package)->BTreeMap<String,Vec<u8>>{
        let mut z=ZipArchive::new(Cursor::new(&p.bytes)).unwrap();let mut out=BTreeMap::new();
        for i in 0..z.len(){
            let mut f=z.by_index(i).unwrap();let mut data=vec![];f.read_to_end(&mut data).unwrap();
            assert!(out.insert(f.name().to_owned(),data).is_none());
        }
        let manifest:Value=serde_json::from_slice(&out["manifest.json"]).unwrap();
        assert_eq!(manifest["kind"],"redacted-diagnostics");
        let hashes=manifest["files"].as_object().unwrap();assert_eq!(hashes.len()+1,out.len());
        for(n,v)in hashes{assert_eq!(v.as_str().unwrap(),format!("{:x}",Sha256::digest(&out[n])));}
        out
    }
    #[test]
    fn diagnostic140_reads_shared_session_logs_from_the_app_root_not_the_data_generation(){
        let (temp,old,accounts)=fixture();
        let root=temp.path();
        let generation=root.join("active");
        let folder=root.join("session-logs-v1");
        fs::create_dir_all(generation.join("session-logs-v1")).unwrap();
        fs::create_dir(&folder).unwrap();
        let prefix="gui_100_2_4778435d-c5b1-4289-84a4-5e5650b4e7fd";
        let name=format!("{prefix}_0000.log");
        let data=b"native log retained\nAuthorization: Basic opaque-session-token";
        fs::write(folder.join(&name),data).unwrap();
        fs::write(folder.join("private.log"),b"not a managed file").unwrap();
        fs::write(generation.join("session-logs-v1").join(name),b"wrong generation").unwrap();
        let export=|filter:&Filter|build_with_session_logs(&generation,root,Some(&old),&accounts,filter).unwrap();
        let package=export(&Filter::default());
        let entries=entries(&package);
        assert_eq!(package.logs,1);
        let log=std::str::from_utf8(&entries["logs/gui-001.log"]).unwrap();
        assert!(log.contains("native log retained")&&!log.contains("opaque-session-token"));
        assert!(!entries.keys().any(|key|key.contains(prefix)));
        assert_eq!(export(&Filter{label:"Fixture".into(),..Filter::default()}).logs,0);
        assert_eq!(export(&Filter{date_to:"2000-01-01".into(),..Filter::default()}).logs,0);
        for index in 1..4{
            fs::write(old.join("logs").join(format!("gui_fixture_{index}.log")),b"other valid log").unwrap();
        }
        let package=export(&Filter::default());
        assert_eq!(package.logs,3);
        assert!(package.skipped.iter().any(|item|item=="log-count-limit"));
        assert_eq!(fs::read(folder.join(format!("{prefix}_0000.log"))).unwrap(),data);
    }
    fn snapshot(dir:&Path)->BTreeMap<PathBuf,Vec<u8>>{
        let mut data=BTreeMap::new();
        for e in fs::read_dir(dir).unwrap(){let p=e.unwrap().path();if p.is_dir(){data.extend(snapshot(&p));}else{data.insert(p.clone(),fs::read(p).unwrap());}}
        data
    }
    #[test]
    fn diagnostics116_selects_casefold_dates_hot_and_gzip_without_shared_logs_or_source_names(){
        let(d,old,store)=fixture();let hist=old.join("result_history");
        fs::write(old.join("accounts_saved.json"),br#"[{"account":"fixture-account","password":"source-pass-value"}]"#).unwrap();
        fs::write(old.join("whitelist.json"),br#"{"present":true,"note":"prefix source-pass-value","token":"structured-token-value"}"#).unwrap();
        fs::write(hist.join("private-filename.json"),row("Straße","2026-11-01","current copy")).unwrap();
        fs::write(hist.join("archive/private-filename.json.gz"),gz(&row("Straße","2026-11-01","older copy"))).unwrap();
        fs::write(hist.join("archive/older-filename.json.gz"),gz(&row("Die Straße","2026-11-02","archived result"))).unwrap();
        let mut collision:Value=serde_json::from_slice(&row("Straße","2026-11-01","unrenderable")).unwrap();
        collision["result"]["source-pass-value"]=json!("one");collision["result"]["[redacted]"]=json!("two");
        fs::write(hist.join("conflict.json"),serde_json::to_vec(&collision).unwrap()).unwrap();
        fs::write(hist.join("archive/conflict.json.gz"),gz(&row("Straße","2026-11-01","usable archive"))).unwrap();
        fs::write(hist.join("private-different-role.json"),row("unrelated","2026-11-02","another role")).unwrap();
        fs::write(hist.join("private-outside-range.json"),row("Straße","2026-11-03","another day")).unwrap();
        fs::write(old.join("logs/gui_host_secret.log.1"),b"shared-line info\nAuthorization: Basic opaque-value").unwrap();
        let before=snapshot(d.path());
        let filter=Filter{label:"STRASSE".into(),date_from:"2026-11-01".into(),date_to:"2026-11-02".into()};
        let p=build(d.path(),Some(&old),&store,&filter).unwrap();let bodies=entries(&p);
        assert_eq!((p.settings,p.history,p.logs),(1,3,0));
        for key in ["duplicate-history","shared-logs-omitted","unreadable-history"]{assert!(p.skipped.iter().any(|s|s==key));}
        let text=bodies.iter().map(|(k,v)|format!("{k} {}",String::from_utf8_lossy(v))).collect::<String>();
        for wanted in ["current copy","archived result","usable archive","retain-me","[redacted]","2026-11-01","STRASSE"]{assert!(text.contains(wanted),"{wanted}");}
        for absent in ["older copy","unrenderable","another role","another day","shared-line","source-pass-value","structured-token-value","private-filename","fixture-account","gui_host_secret"]{assert!(!text.contains(absent),"{absent}");}
        assert!(crate::settings_backup::decode(&p.bytes).is_err());p.current().unwrap();assert_eq!(snapshot(d.path()),before);
        fs::write(old.join("accounts_saved.json"),b"[]").unwrap();assert!(p.current().is_err());
    }
    #[test]
    fn diagnostics116_shared_logs_redact_secrets_and_skip_broken_large_or_unowned_inputs(){
        let(d,old,store)=fixture();let logs=old.join("logs");let hist=old.join("result_history");
        fs::write(logs.join("gui_session.log"),b"plain event\nAuthorization: Basic private-header-value\nend").unwrap();
        fs::write(logs.join("gui_session.log.2"),b"refresh_token=private-field-value").unwrap();
        fs::write(logs.join("gui_oversize.log"),vec![b'x';2_100_001]).unwrap();
        fs::write(logs.join("gui_session.log.bak"),b"foreign-secret").unwrap();
        for n in 1..=10{fs::write(hist.join(format!("archive/zzz-broken-{n}.json.gz")),b"invalid gzip").unwrap();}
        fs::write(hist.join("archive/expansion.json.gz"),gz(&vec![b' ';HIST+1])).unwrap();
        fs::write(hist.join("small.json"),row("one","2026-11-03","keep detail")).unwrap();
        let before=snapshot(d.path());let p=build(d.path(),Some(&old),&store,&Filter::default()).unwrap();let bodies=entries(&p);
        assert_eq!((p.settings,p.history,p.logs),(0,1,2));assert!(p.skipped.iter().any(|s|s=="unreadable-history")&&p.skipped.iter().any(|s|s=="unreadable-log"));
        let text=bodies.iter().map(|(k,v)|format!("{k} {}",String::from_utf8_lossy(v))).collect::<String>();
        for absent in ["private-header-value","private-field-value","foreign-secret","gui_session.log"]{assert!(!text.contains(absent));}
        assert!(text.contains("plain event")&&text.contains("keep detail")&&text.contains("[redacted]"));assert_eq!(snapshot(d.path()),before);
    }
    #[test]
    fn diagnostics116_ignores_linked_files_and_checks_record_count_and_parse_budget(){
        let(d,old,store)=fixture();let hist=old.join("result_history");
        let foreign=d.path().join("foreign-file");fs::write(&foreign,row("linked","2026-11-03","forbidden")).unwrap();
        fs::hard_link(&foreign,hist.join("zzz-linked.json")).unwrap();
        let nodes=vec![0;75_000];let mut deep:Value=serde_json::from_slice(&row("large","2026-11-03","forbidden")).unwrap();
        deep["logs"]=json!([nodes,nodes]);fs::write(hist.join("zzz-deep.json"),serde_json::to_vec(&deep).unwrap()).unwrap();
        for n in 0..51{fs::write(hist.join(format!("i-{n:02}.json")),row("valid","2026-11-03",&format!("row-{n:02}"))).unwrap();}
        let p=build(d.path(),Some(&old),&store,&Filter::default()).unwrap();assert_eq!(p.history,50);
        assert!(p.skipped.iter().any(|s|s=="unreadable-history")&&p.skipped.iter().any(|s|s=="history-count-limit"));
        let text=entries(&p).into_values().map(|v|String::from_utf8(v).unwrap()).collect::<String>();
        assert!(!text.contains("forbidden")&&!text.contains("row-00")&&text.contains("row-50")&&text.contains("row-01"));
    }
    #[test]
    fn diagnostics116_empty_sources_no_matches_and_invalid_dates_are_explicit(){
        let(d,old,store)=fixture();
        let filter=Filter{label:"absent".into(),..Filter::default()};let p=build(d.path(),Some(&old),&store,&filter).unwrap();
        assert_eq!((p.settings,p.history,p.logs),(0,0,0));assert_eq!(entries(&p).len(),2);
        for date in ["2026-2-01","2026-02-29","2026-01-01T12:00:00Z"]{
            assert!(build(d.path(),Some(&old),&store,&Filter{date_from:date.into(),..Default::default()}).is_err());
        }
        assert!(build(d.path(),Some(&old),&store,&Filter{date_from:"2026-11-02".into(),date_to:"2026-11-01".into(),..Default::default()}).is_err());
        assert!(build(d.path(),Some(&old.join("unbound")),&store,&filter).is_err());
        assert!(!d.path().join("accounts.protected").exists());
        fs::write(old.join("accounts_saved.json"),b"[]").unwrap();assert!(p.current().is_err());
    }
    #[cfg(any(windows,unix))]
    #[test]
    fn diagnostics116_rejects_redirected_history_before_reading_its_contents(){
        let(d,old,store)=fixture();let target=d.path().join("other");fs::create_dir(&target).unwrap();
        let archive=old.join("result_history/archive");fs::remove_dir(&archive).unwrap();
        #[cfg(windows)]{
            let out=std::process::Command::new("powershell").args(["-NoProfile","-NonInteractive","-Command",
                "New-Item -ItemType Junction -Path $env:NVSHEN_DIAG_LINK -Target $env:NVSHEN_DIAG_TARGET -ErrorAction Stop | Out-Null"])
                .env("NVSHEN_DIAG_LINK",&archive).env("NVSHEN_DIAG_TARGET",&target).output().unwrap();
            assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
        }
        #[cfg(unix)]std::os::unix::fs::symlink(&target,&archive).unwrap();
        assert!(build(d.path(),Some(&old),&store,&Filter::default()).is_err());assert_eq!(fs::read_dir(target).unwrap().count(),0);
    }
}
