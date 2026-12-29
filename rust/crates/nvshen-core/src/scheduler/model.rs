use chrono::{Datelike,TimeZone,Timelike};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::BTreeSet;

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct Target{pub account_id:String,pub rid:u32,pub server_id:String}
#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct LastRun {
    pub account_id:String,pub rid:u32,pub server_id:String,pub status:String,
    pub history_id:Option<String>,pub resources_queried:usize,
}
pub(super) fn validate_last_runs(runs:&[LastRun],targets:&[Target])->Result<(),String>{
    if targets.is_empty()||targets.len()>1000||runs.len()!=targets.len(){return Err("定时执行明细未覆盖全部原预约账号".into());}
    let mut seen=BTreeSet::new();
    let mut histories=BTreeSet::new();
    for run in runs {
        if run.account_id.is_empty()||run.rid==0||!crate::login::directory::valid_server_id(&run.server_id)
            ||!seen.insert(&run.account_id)||targets.iter().filter(|t|t.account_id==run.account_id&&t.rid==run.rid&&t.server_id==run.server_id).count()!=1
            ||!matches!(run.status.as_str(),"queued"|"connecting"|"running"|"connected"|"completed"|"incomplete"|"pending"|"failed"|"cancelled"|"disconnected")
            ||run.history_id.as_ref().is_some_and(|id|uuid::Uuid::parse_str(id).map_or(true,|u|u.is_nil())||!histories.insert(id)) {
            return Err("定时结果与原账号、角色或执行记录不匹配".into());
        }
    }
    Ok(())
}
#[derive(Clone,Deserialize,Serialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct Edit{
    pub id:Option<String>,pub name:String,pub enabled:bool,pub mode:String,pub time:String,
    pub interval_min:u32,pub days:Vec<u8>,pub tasks:Vec<String>,pub account_ids:Vec<String>,
    pub timezone_offset_seconds:i32,pub catch_up:bool,
}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Profile{
    pub id:String,pub name:String,pub enabled:bool,pub mode:String,pub time:String,
    pub interval_min:u32,pub days:Vec<u8>,pub tasks:Vec<String>,pub account_ids:Vec<String>,
    pub legacy_accounts:Vec<String>,pub follows_foreground:bool,pub timezone_offset_seconds:i32,pub catch_up:bool,
    pub last_run:f64,pub last_date:String,pub run_count:u64,pub dispatch_state:String,
    pub next_at:Option<i64>,pub due:bool,pub error:Option<String>,pub targets:Vec<Target>,pub last_result:String,pub last_detail:String,
    pub last_runs:Vec<LastRun>,pub last_trigger:Option<String>,
}
fn text(row:&Value,key:&str,default:&str)->Result<String,String>{match row.get(key){None=>Ok(default.into()),Some(Value::String(value))=>Ok(value.clone()),_=>Err(format!("定时任务 {key} 格式无效"))}}
fn flag(row:&Value,key:&str,default:bool)->Result<bool,String>{match row.get(key){None=>Ok(default),Some(Value::Bool(value))=>Ok(*value),_=>Err(format!("定时任务 {key} 必须为布尔值"))}}
fn strings(row:&Value,key:&str)->Result<Vec<String>,String>{let Some(raw)=row.get(key)else{return Ok(vec![]);};let values:Vec<String>=serde_json::from_value(raw.clone()).map_err(|_|format!("定时任务 {key} 必须为字符串列表"))?;if values.len()>1000||values.iter().any(|v|v.is_empty()||v.len()>512)||values.iter().collect::<BTreeSet<_>>().len()!=values.len(){return Err(format!("定时任务 {key} 无效或重复"));}Ok(values)}
fn natural(row:&Value,key:&str,default:u64)->Result<u64,String>{match row.get(key){None=>Ok(default),Some(value)=>value.as_u64().ok_or_else(||format!("定时任务 {key} 必须为非负整数"))}}
pub(super) fn id(row:&Value)->Result<String,String>{
    if let Some(id)=row.get("native_id").and_then(Value::as_str){if !id.is_empty()&&id.len()<=128{return Ok(id.into());}}
    legacy_id(row)
}
pub(super) fn legacy_id(row:&Value)->Result<String,String>{
    match row.get("id"){Some(Value::String(id))if !id.is_empty()&&id.len()<=128=>Ok(id.clone()),Some(Value::Number(id))=>Ok(format!("legacy-integer:{id}")),_=>Err("定时任务身份缺失或无效".into())}
}
pub(super) fn parse(row:&Value,offset:i32,now:i64)->Result<Profile,String>{
    if !row.is_object(){return Err("原定时任务不是对象，原记录保留".into());}
    let native_offset=row.get("native_timezone_offset_seconds").map(|v|v.as_i64().and_then(|n|i32::try_from(n).ok()).ok_or("原定时任务时区无效".to_owned())).transpose()?.unwrap_or(offset);
    let dispatch_state=text(row,"dispatch_state","")?;
    let last_trigger=match row.get("native_last_trigger"){
        None=>None,
        Some(value) if matches!(dispatch_state.as_str(),"reserved"|"unknown"|"started")=>{
            let trigger=value.as_str().filter(|s|matches!(*s,"manual"|"due")).ok_or("定时派发来源无效")?;
            if row["native_attempt"].as_str().and_then(|id|uuid::Uuid::parse_str(id).ok()).is_none_or(|id|id.is_nil()){return Err("定时派发来源没有原始预约".into());}
            Some(trigger.to_owned())
        }
        _=>return Err("定时派发来源与原始预约不符".into()),
    };
    let last_run=match row.get("last_run"){None=>0.0,Some(value)=>value.as_f64().filter(|n|n.is_finite()&&*n>=0.0).ok_or("原定时任务上次时间无效")?};
    let days:Vec<u8>=match row.get("days"){None=>vec![0,1,2,3,4,5,6],Some(raw)=>serde_json::from_value(raw.clone()).map_err(|_|"定时星期格式无效")?};
    let targets:Vec<Target>=match row.get("native_targets"){None=>vec![],Some(raw)=>serde_json::from_value(raw.clone()).map_err(|_|"原定时角色预约无效")?};
    let last_runs=row.get("native_last_runs").map(|v|serde_json::from_value::<Vec<LastRun>>(v.clone()).map_err(|_|"定时执行明细格式无效")).transpose()?.unwrap_or_default();
    if row.get("native_last_runs").is_some() && (dispatch_state!="started" || !matches!(row["native_last_result"].as_str(),Some("completed"|"incomplete"|"pending"|"failed"|"cancelled"))
        || row["native_run_id"].as_str().and_then(|id|uuid::Uuid::parse_str(id).ok()).is_none_or(|id|id.is_nil())){return Err("原定时执行明细缺少已结束的所属批次".into());}
    if row.get("native_last_runs").is_some(){validate_last_runs(&last_runs,&targets)?;}
    let mut profile=Profile{id:id(row)?,name:text(row,"name","新定时任务")?,enabled:flag(row,"enabled",false)?,mode:text(row,"mode","daily")?,time:text(row,"time","08:00")?,interval_min:u32::try_from(natural(row,"interval_min",120)?).map_err(|_|"定时间隔过大")?,days,tasks:strings(row,"tasks")?,account_ids:strings(row,"native_account_ids")?,legacy_accounts:strings(row,"accounts")?,follows_foreground:false,timezone_offset_seconds:native_offset,catch_up:flag(row,"catch_up",true)?,last_run,last_date:text(row,"last_date","")?,run_count:natural(row,"run_count",0)?,dispatch_state,next_at:None,due:false,error:None,targets,last_result:text(row,"native_last_result","")?,last_detail:text(row,"native_last_detail","")?,last_runs,last_trigger};
    validate(&profile)?;
    // Python's schedule uses the importing machine's local wall clock. Capture
    // that offset once; foreign unknown timezone/next-at fields stay untouched
    // rather than changing their original ignored-field semantics.
    profile.due=due(&profile,now);profile.next_at=next_at(&profile,now);Ok(profile)
}
pub fn validate(p:&Profile)->Result<(),String>{
    if p.name.trim().is_empty()||p.name.len()>256||!matches!(p.mode.as_str(),"daily"|"interval")||!matches!(p.dispatch_state.as_str(),""|"reserved"|"unknown"|"started"|"not_started")||chrono::FixedOffset::east_opt(p.timezone_offset_seconds).is_none()||!p.last_run.is_finite(){return Err("定时计划参数或原派发状态无效，原记录保留".into());}
    let bytes=p.time.as_bytes();if bytes.len()!=5||bytes[2]!=b':'||!bytes[..2].iter().chain(&bytes[3..]).all(u8::is_ascii_digit)||p.time[..2].parse::<u32>().map_or(true,|n|n>23)||p.time[3..].parse::<u32>().map_or(true,|n|n>59){return Err("定时时间须为有效 HH:MM".into());}
    if p.mode=="interval"&&!(1..=525600).contains(&p.interval_min){return Err("定时间隔须为1至525600分钟；原来的零值未改写".into());}
    if p.days.iter().any(|n|*n>6)||p.days.iter().collect::<BTreeSet<_>>().len()!=p.days.len(){return Err("定时星期无效或重复".into());}Ok(())
}
fn local(p:&Profile,now:i64)->Option<chrono::DateTime<chrono::FixedOffset>>{Some(chrono::Utc.timestamp_opt(now,0).single()?.with_timezone(&chrono::FixedOffset::east_opt(p.timezone_offset_seconds)?))}
pub(super) fn holds_role(dispatch:Option<&str>,result:Option<&str>)->bool{
    matches!(dispatch,Some("reserved"|"unknown")) || (dispatch==Some("started")&&matches!(result,Some("running"|"pending")))
}
impl Profile {
    pub(super) fn holds_role(&self)->bool{holds_role(Some(&self.dispatch_state),Some(&self.last_result))}
}
pub fn due(p:&Profile,now:i64)->bool{
    if !p.enabled||p.error.is_some()||p.holds_role(){return false;}
    if p.mode=="interval"{return (now as f64)-p.last_run>=f64::from(p.interval_min)*60.0;}
    let Some(at)=local(p,now)else{return false;};if !p.days.contains(&(at.weekday().num_days_from_monday()as u8))||p.last_date==at.format("%Y-%m-%d").to_string(){return false;}
    let target=p.time[..2].parse::<i64>().unwrap()*3600+p.time[3..].parse::<i64>().unwrap()*60;
    let delta=i64::from(at.num_seconds_from_midnight())-target;
    delta>=0&&(delta/60<=1||p.catch_up&&delta/60<=180)
}
pub fn next_at(p:&Profile,now:i64)->Option<i64>{
    if !p.enabled||p.error.is_some()||p.holds_role(){return None;}
    if p.mode=="interval"{let next=(p.last_run+f64::from(p.interval_min)*60.0).ceil();return (next<=i64::MAX as f64).then_some((next as i64).max(now));}
    let at=local(p,now)?;let hour=p.time[..2].parse::<u32>().ok()?;let minute=p.time[3..].parse::<u32>().ok()?;
    for offset in 0..8{let date=at.date_naive().checked_add_signed(chrono::Duration::days(offset))?;if !p.days.contains(&(date.weekday().num_days_from_monday()as u8)){continue;}
        let target=date.and_hms_opt(hour,minute,0)?;let target=at.timezone().from_local_datetime(&target).single()?.timestamp();
        if target>now&&(offset!=0||p.last_date!=date.format("%Y-%m-%d").to_string()){return Some(target);}
    }None
}
pub(super) fn apply(row:&mut Value,edit:&Edit)->Result<(),String>{
    if !row.is_object(){return Err("定时计划原记录无效".into());}
    // Imported account names are still the selection until explicitly replaced.
    if !edit.account_ids.is_empty() || row.get("accounts").is_none() { row["accounts"]=json!([]); }
    for(key,value)in[("name",json!(edit.name.trim())),("enabled",json!(edit.enabled)),("mode",json!(edit.mode)),("time",json!(edit.time)),("interval_min",json!(edit.interval_min)),("days",json!(edit.days)),("tasks",json!(edit.tasks)),("native_account_ids",json!(edit.account_ids)),("native_timezone_offset_seconds",json!(edit.timezone_offset_seconds)),("catch_up",json!(edit.catch_up))]{row[key]=value;}
    Ok(())
}
pub(super) fn local_date(p:&Profile,now:i64)->Result<String,String>{local(p,now).map(|at|at.format("%Y-%m-%d").to_string()).ok_or("定时日期超出范围".into())}
