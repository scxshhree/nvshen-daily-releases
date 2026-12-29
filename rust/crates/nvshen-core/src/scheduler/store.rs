use super::model::{self,Edit,Profile,Target};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use fs2::FileExt;
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf}};
const LIMIT:usize=8*1024*1024;
#[derive(Clone)]
pub struct Store{path:PathBuf}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Snapshot{pub revision:Option<String>,pub rows:Vec<Profile>,pub imported:bool}
#[derive(Serialize,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Document{schema:u8,offset_seconds:i32,legacy_archive:Option<Value>,rows:Vec<Value>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]removed_plans:Vec<Value>}
pub struct Reservation{pub id:String,pub attempt:String,before:Value,pub(crate) targets:Vec<Target>,trigger:&'static str}
#[derive(Clone,Copy)]
pub enum Finish{Started,Unknown,NotStarted}
fn bad()->String{"定时记录不可用或已变化，原文件未重置".into()}
fn digest(raw:&[u8])->String{use sha2::Digest;format!("{:x}",sha2::Sha256::digest(raw))}
fn read(path:&Path)->Result<Option<Vec<u8>>,String>{
    crate::accounts::no_redirect(path).map_err(|_|bad())?;
    let file=match File::open(path){Ok(file)=>file,Err(error)if error.kind()==std::io::ErrorKind::NotFound=>return Ok(None),Err(_)=>return Err(bad())};
    if !file.metadata().map_err(|_|bad())?.is_file(){return Err(bad());}
    let mut raw=Vec::new();file.take((LIMIT+1)as u64).read_to_end(&mut raw).map_err(|_|bad())?;
    if raw.len()>LIMIT{return Err(bad());}Ok(Some(raw))
}
fn decode(raw:Option<&[u8]>,offset:i32)->Result<Document,String>{
    match raw{None=>Ok(Document{schema:1,offset_seconds:offset,legacy_archive:None,rows:vec![],removed_plans:vec![]}),Some(raw)=>{
        let value:Document=serde_json::from_slice(raw).map_err(|_|bad())?;
        if value.schema!=1||value.rows.len()>512||chrono::FixedOffset::east_opt(value.offset_seconds).is_none(){return Err(bad());}Ok(value)
    }}
}
fn broken(row:&Value,index:usize,reason:String,offset:i32)->Profile{
    Profile{id:model::id(row).unwrap_or_else(|_|format!("unresolved-{index}")),name:row["name"].as_str().unwrap_or("原计划待检查").into(),enabled:row["enabled"].as_bool().unwrap_or(false),mode:row["mode"].as_str().unwrap_or("daily").into(),time:row["time"].as_str().unwrap_or("08:00").into(),interval_min:row["interval_min"].as_u64().and_then(|v|u32::try_from(v).ok()).unwrap_or(0),days:row.get("days").and_then(|v|serde_json::from_value(v.clone()).ok()).unwrap_or_default(),tasks:row.get("tasks").and_then(|v|serde_json::from_value(v.clone()).ok()).unwrap_or_default(),account_ids:row.get("native_account_ids").and_then(|v|serde_json::from_value(v.clone()).ok()).unwrap_or_default(),legacy_accounts:row.get("accounts").and_then(|v|serde_json::from_value(v.clone()).ok()).unwrap_or_default(),follows_foreground:false,timezone_offset_seconds:offset,catch_up:row["catch_up"].as_bool().unwrap_or(false),last_run:row["last_run"].as_f64().unwrap_or(0.0),last_date:row["last_date"].as_str().unwrap_or("").into(),run_count:row["run_count"].as_u64().unwrap_or(0),dispatch_state:match row["dispatch_state"].as_str(){None=>"".into(),Some(value)if ["","reserved","unknown","started","not_started"].contains(&value)=>value.into(),_=>"unknown".into()},next_at:None,due:false,error:Some(reason),targets:row.get("native_targets").and_then(|v|serde_json::from_value(v.clone()).ok()).unwrap_or_default(),last_result:row["native_last_result"].as_str().unwrap_or("").into(),last_detail:row["native_last_detail"].as_str().unwrap_or("").into(),last_runs:vec![],last_trigger:None}
}
fn snapshot(document:&Document,revision:Option<String>,now:i64)->Snapshot{
    let mut id_counts=std::collections::BTreeMap::new();for row in &document.rows{if let Ok(id)=model::id(row){*id_counts.entry(id).or_insert(0usize)+=1;}}
    let legacy_ids:std::collections::BTreeSet<_>=document.legacy_archive.as_ref()
        .and_then(|archive|archive.as_array().or_else(||archive["schedules"].as_array()))
        .into_iter().flatten().filter_map(|row|model::legacy_id(row).ok()).collect();
    let rows=document.rows.iter().enumerate().map(|(index,row)|{
        let mut profile=model::parse(row,document.offset_seconds,now).unwrap_or_else(|error|broken(row,index,error,document.offset_seconds));
        profile.follows_foreground=profile.account_ids.is_empty()&&legacy_ids.contains(&profile.id);
        if id_counts.get(&profile.id).copied().unwrap_or(0)>1{profile.error=Some("原定时任务身份重复，未自动执行".into());profile.due=false;profile.next_at=None;}
        if row.get("native_import_error").is_some(){profile.error=Some("原定时任务身份无效或重复，原内容已保留".into());profile.due=false;profile.next_at=None;}
        profile
    }).collect();Snapshot{revision,rows,imported:document.legacy_archive.is_some()}
}
impl Store{
    pub fn new(path:PathBuf)->Self{Self{path}}
    pub fn snapshot(&self,now:i64)->Result<Snapshot,String>{let raw=read(&self.path)?;let doc=decode(raw.as_deref(),chrono::Local::now().offset().local_minus_utc())?;Ok(snapshot(&doc,raw.as_ref().map(|raw|digest(raw)),now))}

    pub(crate) fn probe_update(&self) -> Result<Option<String>, String> {
        let Some(raw) = read(&self.path)? else { return Ok(None); };
        let document = decode(Some(&raw), 0)?;
        let now = chrono::Utc::now().timestamp();
        let view = snapshot(&document, None, now);
        for (row, profile) in document.rows.iter().zip(&view.rows) {
            let held = model::holds_role(row["dispatch_state"].as_str(), row["native_last_result"].as_str());
            if held && (!profile.holds_role() || profile.due || profile.next_at.is_some()) {
                return Err(bad());
            }
            // Legacy imports can contain quarantined rows, but a fallback view
            // must not stand in for reading native settings or dispatch data.
            if profile.error.is_none() {
                continue;
            }
            let native_settings_or_dispatch = [
                "native_account_ids", "native_timezone_offset_seconds",
                "native_attempt", "native_run_id", "native_last_result", "native_last_detail",
                "native_last_runs", "native_last_trigger",
            ].iter().any(|field| row.get(*field).is_some());
            let unreadable_import_target = row.get("native_targets").is_some()
                && (row["native_import_error"].as_bool() != Some(true)
                    || model::parse(row, document.offset_seconds, now).is_err());
            if document.legacy_archive.is_none() || native_settings_or_dispatch || unreadable_import_target {
                return Err(bad());
            }
        }
        Ok(Some(digest(&raw)))
    }

    fn update(&self,expected:Option<&str>,now:i64,apply:impl FnOnce(&mut Document)->Result<(),String>)->Result<Snapshot,String>{
        let _generation=crate::migration::generation::write_lease(&self.path)?;
        let parent=self.path.parent().ok_or_else(bad)?;crate::accounts::no_redirect(parent).map_err(|_|bad())?;fs::create_dir_all(parent).map_err(|_|bad())?;
        let lock_path=self.path.with_extension("lock");crate::accounts::no_redirect(&lock_path).map_err(|_|bad())?;
        let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock_path).map_err(|_|bad())?;lock.try_lock_exclusive().map_err(|_|"定时记录正在保存或执行，请稍后重试".to_owned())?;
        let raw=read(&self.path)?;if raw.as_ref().map(|raw|digest(raw)).as_deref()!=expected{return Err("定时记录已变化，请重新读取".into());}
        let mut document=decode(raw.as_deref(),chrono::Local::now().offset().local_minus_utc())?;apply(&mut document)?;
        let encoded=serde_json::to_vec(&document).map_err(|_|bad())?;if encoded.len()>LIMIT{return Err(bad());}
        if read(&self.path)?!=raw{return Err(bad());}
        let mut temporary=tempfile::NamedTempFile::new_in(parent).map_err(|_|bad())?;
        temporary.write_all(&encoded).and_then(|_|temporary.as_file().sync_all()).map_err(|_|bad())?;
        crate::accounts::no_redirect(&self.path).map_err(|_|bad())?;
        temporary.persist(&self.path).map_err(|_|bad())?;
        if read(&self.path)?.as_deref()!=Some(encoded.as_slice()){return Err(bad());}
        Ok(snapshot(&document,Some(digest(&encoded)),now))
    }
    pub fn import_legacy(&self,expected:Option<&str>,source:&Path,now:i64,offset_seconds:i32)->Result<Snapshot,String>{self.import_legacy_resolved(expected,source,now,offset_seconds,|_|vec![])}
    pub(crate) fn import_legacy_resolved(&self,expected:Option<&str>,source:&Path,now:i64,offset_seconds:i32,resolve:impl Fn(&Profile)->Vec<Target>)->Result<Snapshot,String>{
        self.import_legacy_checked(expected,source,now,offset_seconds,|profile|Ok(resolve(profile)),||Ok(()))
    }
    pub(super) fn import_legacy_checked(&self,expected:Option<&str>,source:&Path,now:i64,offset_seconds:i32,
        resolve:impl Fn(&Profile)->Result<Vec<Target>,String>,recheck:impl FnOnce()->Result<(),String>)->Result<Snapshot,String>{
        if source.file_name().and_then(|v|v.to_str())!=Some("schedule.json"){return Err("定时导入必须使用原设置来源的 schedule.json".into());}
        let raw=read(source)?.ok_or("原来源没有 schedule.json；未创建替代文件")?;
        let bytes=raw.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&raw);
        let original:Value=serde_json::from_slice(bytes).map_err(|_|"原 schedule.json 已损坏，未导入为空计划")?;
        let schedules=if let Some(rows)=original.as_array(){rows.clone()}else{original.get("schedules").and_then(Value::as_array).cloned().ok_or("原 schedule.json 计划列表无效")?};
        if schedules.len()>512||chrono::FixedOffset::east_opt(offset_seconds).is_none(){return Err(bad());}
        let mut id_counts=std::collections::BTreeMap::new();for row in &schedules{if let Ok(id)=model::id(row){*id_counts.entry(id).or_insert(0usize)+=1;}}
        let mut ids=std::collections::BTreeSet::new();let mut rows=Vec::new();
        for mut row in schedules{
            if !row.is_object(){row=json!({"native_original_invalid":row,"native_import_error":true});}
            // Foreign fields cannot supply our native reservation/binding authority.
            // Their exact original values remain in legacy_archive and schedule.json.
            let mut foreign=false;for key in ["native_id","native_targets","native_attempt","native_timezone_offset_seconds","native_account_ids","native_run_id","native_last_result","native_last_detail","native_last_runs","native_last_trigger"]{if row.as_object_mut().ok_or_else(bad)?.remove(key).is_some(){foreign=true;}}
            if foreign{row["native_import_error"]=json!(true);}
            let identity=model::id(&row);
            match identity{Ok(id)if id_counts.get(&id)==Some(&1)&&ids.insert(id.clone())=>{},_=>{row["native_id"]=json!(format!("unresolved-{}",uuid::Uuid::new_v4()));row["native_import_error"]=json!(true);}}
            if let Ok(profile)=model::parse(&row,offset_seconds,now){if matches!(profile.dispatch_state.as_str(),"reserved"|"unknown"){let targets=resolve(&profile)?;if !targets.is_empty(){row["native_targets"]=json!(targets);}}}
            rows.push(row);
        }
        self.update(expected,now,move|document|{
            if !document.rows.is_empty()||document.legacy_archive.is_some(){return Err("已有原生定时计划，未覆盖；原文件保持不变".into());}
            if read(source)?.as_deref()!=Some(raw.as_slice()){return Err("原定时文件在导入时变化，未继续".into());}
            recheck()?;
            document.offset_seconds=offset_seconds;document.legacy_archive=Some(original);document.rows=rows;Ok(())
        })
    }
    pub fn save(&self,expected:Option<&str>,edit:Edit,now:i64)->Result<Snapshot,String>{
        self.save_selection(expected,edit,now,false)
    }
    pub(super) fn save_selection(&self,expected:Option<&str>,edit:Edit,now:i64,use_current_accounts:bool)->Result<Snapshot,String>{
        if use_current_accounts && !edit.account_ids.is_empty(){return Err("不能同时跟随当前账号和指定固定账号".into());}
        self.update(expected,now,move|document|{
            let index=if let Some(id)=&edit.id{Some(document.rows.iter().position(|row|model::id(row).ok().as_ref()==Some(id)).ok_or("定时计划不存在")?)}else{None};
            if let Some(index)=index{
                let old=&document.rows[index];if model::holds_role(old["dispatch_state"].as_str(),old["native_last_result"].as_str()){return Err("原定时派发尚未结束，只能停用，不能改换任务或账号重发".into());}
            }
            let mut row=index.map(|index|document.rows[index].clone()).unwrap_or_else(||json!({"id":uuid::Uuid::new_v4().simple().to_string(),"last_run":0,"last_date":"","run_count":0,"dispatch_state":""}));
            if use_current_accounts {row["accounts"]=json!([]);}
            model::apply(&mut row,&edit)?;row.as_object_mut().ok_or_else(bad)?.remove("native_import_error");let profile=model::parse(&row,document.offset_seconds,now)?;if profile.error.is_some(){return Err(profile.error.unwrap());}
            if let Some(index)=index{document.rows[index]=row;}else{if document.rows.len()>=512{return Err("定时计划最多512项".into());}document.rows.push(row);}Ok(())
        })
    }
    pub(super) fn remove(&self, expected: Option<&str>, id: &str, now: i64) -> Result<Snapshot, String> {
        self.update(expected, now, |document| {
            let mut matches = document.rows.iter().enumerate().filter(|(_, row)| model::id(row).ok().as_deref()==Some(id));
            let (index, row) = matches.next().ok_or("定时计划不存在")?;
            if matches.next().is_some() { return Err("定时计划身份重复，未移除".into()); }
            let removable = match row.get("dispatch_state") {
                None => true,
                Some(state) => match state.as_str() {
                    Some("" | "not_started") => true,
                    Some("started") => matches!(row["native_last_result"].as_str(), Some("completed" | "incomplete" | "cancelled" | "failed")),
                    _ => false,
                },
            };
            if !removable { return Err("原定时派发仍在运行或结果待核实，未移除".into()); }
            let old = document.rows.remove(index);
            document.removed_plans.push(old);
            Ok(())
        })
    }
    pub fn set_enabled(&self,expected:Option<&str>,id:&str,enabled:bool,now:i64)->Result<Snapshot,String>{self.update(expected,now,|document|{
        let row=document.rows.iter_mut().find(|row|model::id(row).ok().as_deref()==Some(id)).ok_or("定时计划不存在")?;
        if enabled&&model::holds_role(row["dispatch_state"].as_str(),row["native_last_result"].as_str()){return Err("原定时派发尚未结束，未重新启用".into());}row["enabled"]=json!(enabled);Ok(())
    })}
    pub fn reserve(&self,expected:Option<&str>,id:&str,targets:Vec<Target>,now:i64,manual:bool)->Result<Reservation,String>{
        if targets.is_empty()||targets.len()>1000||targets.iter().any(|target|target.rid==0||!crate::login::directory::valid_server_id(&target.server_id)){return Err("定时角色范围无效".into());}
        let attempt=uuid::Uuid::new_v4().to_string();let trigger=if manual{"manual"}else{"due"};let mut before=None;
        self.update(expected,now,|document|{
            for row in &document.rows{
                if model::holds_role(row["dispatch_state"].as_str(),row["native_last_result"].as_str()){
                    let held:Vec<Target>=row.get("native_targets").map(|raw|serde_json::from_value(raw.clone()).map_err(|_|bad())).transpose()?.unwrap_or_default();
                    if held.is_empty(){return Err("原定时派发没有可验证的角色绑定，未重新派发".into());}
                    if held.iter().any(|old|targets.iter().any(|target|old.rid==target.rid&&old.server_id==target.server_id)){return Err("同一角色有原定时派发待核实，未通过别名重复启动".into());}
                }
            }
            let profile=snapshot(document,None,now).rows.into_iter().find(|row|row.id==id).ok_or("定时计划不存在")?;
            if profile.error.is_some()||profile.holds_role()||!manual&&!model::due(&profile,now){return Err("定时计划未到点、已派发或原结果待核实".into());}
            let row=document.rows.iter_mut().find(|row|model::id(row).ok().as_deref()==Some(id)).ok_or("定时计划不存在")?;
            before=Some(row.clone());row["last_run"]=json!(now);row["last_date"]=json!(model::local_date(&profile,now)?);row["run_count"]=json!(profile.run_count.checked_add(1).ok_or("定时运行次数溢出")?);
            for key in ["native_run_id","native_last_result","native_last_detail","native_last_runs"] {row.as_object_mut().ok_or_else(bad)?.remove(key);}
            row["dispatch_state"]=json!("reserved");row["native_attempt"]=json!(attempt);row["native_targets"]=json!(targets);row["native_last_trigger"]=json!(trigger);Ok(())
        })?;Ok(Reservation{id:id.into(),attempt,before:before.ok_or_else(bad)?,targets,trigger})
    }
    pub(crate) fn accepted(&self,reservation:&Reservation,run_id:&str,now:i64)->Result<Snapshot,String>{
        if uuid::Uuid::parse_str(run_id).is_err(){return Err("原定时批次身份无效".into());}
        let current=self.snapshot(now)?;
        self.update(current.revision.as_deref(),now,|document|{
            let row=document.rows.iter_mut().find(|row|model::id(row).ok().as_deref()==Some(reservation.id.as_str())).ok_or("原定时计划缺失")?;
            if row["native_attempt"].as_str()!=Some(&reservation.attempt)||row["native_last_trigger"]!=reservation.trigger||row["dispatch_state"]!="reserved"{return Err("原定时派发预约已变化，未宣称启动成功".into());}
            // Acceptance is not settlement. Original task receipts remain the
            // only authority to retry/reconcile any individual game operation.
            row["dispatch_state"]=json!("started");row["native_run_id"]=json!(run_id);row["native_last_result"]=json!("running");row["native_last_detail"]=json!("原保存账号批次已接受派发");Ok(())
        })
    }
    #[cfg(test)]
    pub(crate) fn record_result(&self,reservation:&Reservation,run_id:&str,result:&str,detail:&str,now:i64)->Result<Snapshot,String>{
        self.finish_batch(reservation,run_id,result,detail,None,now)
    }
    pub(super) fn record_batch(&self,reservation:&Reservation,run_id:&str,result:&str,detail:&str,state:&crate::batch::Snapshot,now:i64)->Result<Snapshot,String>{
        if state.active||state.run_id.as_deref()!=Some(run_id)||state.mode!=Some(crate::batch::Mode::Tasks){return Err(bad());}
        let runs=state.rows.iter().map(|row|->Result<_,String>{Ok(model::LastRun{
            account_id:row.id.clone(),rid:row.role.rid,server_id:row.role.server_id.clone(),
            status:serde_json::to_value(row.status).map_err(|_|bad())?.as_str().ok_or_else(bad)?.into(),
            history_id:row.history_id.clone().filter(|_|row.history_error.is_none()),resources_queried:row.resources_queried,
        })}).collect::<Result<Vec<_>,_>>()?;
        model::validate_last_runs(&runs,&reservation.targets)?;
        self.finish_batch(reservation,run_id,result,detail,Some(&runs),now)
    }
    fn finish_batch(&self,reservation:&Reservation,run_id:&str,result:&str,detail:&str,runs:Option<&[model::LastRun]>,now:i64)->Result<Snapshot,String>{
        if !["completed","incomplete","pending","failed","cancelled"].contains(&result){return Err(bad());}
        let current=self.snapshot(now)?;self.update(current.revision.as_deref(),now,|document|{
            let row=document.rows.iter_mut().find(|row|model::id(row).ok().as_deref()==Some(reservation.id.as_str())).ok_or("原定时计划缺失")?;
            if row["native_attempt"].as_str()!=Some(&reservation.attempt)||row["native_last_trigger"]!=reservation.trigger||row["native_run_id"].as_str()!=Some(run_id)||row["dispatch_state"]!="started"{return Err("原定时结果拥有者已变化，未改写记录".into());}
            if row["native_targets"]!=json!(reservation.targets){return Err("原定时角色预约已变化，未写入执行明细".into());}
            if row["native_last_result"]!="running"{return Err("原批次已有结果，未覆盖或解除角色占用".into());}
            if let Some(runs)=runs {row["native_last_runs"]=json!(runs);}
            row["native_last_result"]=json!(result);row["native_last_detail"]=json!(detail.chars().take(2048).collect::<String>());Ok(())
        })
    }
    pub fn finish(&self,reservation:&Reservation,outcome:Finish,now:i64)->Result<Snapshot,String>{
        let current=self.snapshot(now)?;
        self.update(current.revision.as_deref(),now,|document|{
            let row=document.rows.iter_mut().find(|row|model::id(row).ok().as_deref()==Some(reservation.id.as_str())).ok_or("原定时计划缺失")?;
            if row["native_attempt"].as_str()!=Some(&reservation.attempt)||row["native_last_trigger"]!=reservation.trigger||row["dispatch_state"]!="reserved"{return Err("原定时预约已变化，未重写结果".into());}
            match outcome{
                Finish::Started=>row["dispatch_state"]=json!("started"),
                Finish::Unknown=>row["dispatch_state"]=json!("unknown"),
                Finish::NotStarted=>{for key in ["last_run","last_date","run_count","dispatch_state","native_attempt","native_targets","native_run_id","native_last_result","native_last_detail","native_last_runs","native_last_trigger"]{
                    if let Some(value)=reservation.before.get(key){row[key]=value.clone();}else{row.as_object_mut().ok_or_else(bad)?.remove(key);}
                }}
            }Ok(())
        })
    }
}
