//! Dedicated original exploration reader; generic legacy Projection omits it.
//! This preserves original bytes and can never mark an old exploration done.
use super::*;
use super::source_files::{Directory,SourceFile};
use fs2::FileExt;
use std::collections::BTreeSet;

fn failed()->String{"旧星際開拓记录待核实或来源已变化，未查询或重发".into()}
fn checked<T>(result:std::result::Result<T,impl std::fmt::Display>)->Result<T>{result.map_err(|_|failed())}
pub(crate) struct LegacyOrigin{
    prior:Option<(u32,PathBuf,SourceFile)>,
    directory:Directory,record:Option<SourceFile>,aliases:BTreeSet<String>,
    lock:File,custody:crate::settings::recruit::LegacyCustody,
}
fn defeat_reset(row:&Value,report:&Value,name:&str)->Result<u32>{
    let mut matches=report["roles"].as_array().ok_or_else(failed)?.iter().filter(|v|v["role"]==name);
    let old=matches.next().ok_or_else(failed)?;
    let reset=old["resetAt"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(failed)?;
    let observed=row["interstellar_observed_at"].as_f64().ok_or_else(failed)?;
    if matches.next().is_some() || name.is_empty() || old["combatIdle"]!=true || old["interstellarClear"]!=false
        || row["interstellar_reason"]!="星際開拓战败后的伙伴生命变化未确认，未重复挑战"
        || old["interstellarResult"]!=row["interstellar_reason"] || observed<1600000000.0
        || observed>=f64::from(reset) || f64::from(reset)-observed>172800.0 {return Err(failed());}
    Ok(reset)
}
fn validate(value:&Value,aliases:&BTreeSet<String>,folder:&Path,name:&str)->Result<Option<(u32,PathBuf,SourceFile)>>{
    let mut prior=None;
    if value["schema"]!=1||!value["enabled"].is_boolean(){return Err(failed());}
    let roles=value["roles"].as_object().ok_or_else(failed)?;
    for(identity,row)in roles{
        if identity.len()!=64||!identity.bytes().all(|byte|byte.is_ascii_hexdigit())||!row.is_object(){return Err(failed());}
        for field in["daily_state","interstellar_state"]{
            if let Some(state)=row.get(field){
                let state=state.as_str().filter(|state|["","reserved","done","blocked"].contains(state)).ok_or_else(failed)?;
                if aliases.contains(identity)&&["reserved","blocked"].contains(&state){
                    if field!="interstellar_state" || state!="blocked" || prior.is_some(){return Err(failed());}
                    let path=PathBuf::from(row["interstellar_latest_report"].as_str().ok_or_else(failed)?);
                    let reports=folder.parent().ok_or_else(failed)?.join("reports");
                    let file=path.file_name().and_then(|s|s.to_str()).ok_or_else(failed)?;
                    let date=file.strip_prefix("exploration-dispatch-final-summary-").and_then(|s|s.strip_suffix(".json")).ok_or_else(failed)?;
                    let expected=reports.join(file);
                    if date.len()!=8 || !date.bytes().all(|b|b.is_ascii_digit()) || !same_report_path(&path,&expected){return Err("星际旧报告路径与工作区不符".into());}
                    let path=expected;
                    crate::accounts::no_redirect(&path).map_err(|_|"星际旧报告路径校验失败")?;
                    let source=SourceFile::capture(&path,1024*1024).map_err(|_|"星际旧报告读取失败")?.ok_or("缺少星际旧报告")?;
                    let report=source_files::object(source.raw()).map_err(|_|"星际旧报告格式异常")?;
                    let reset=defeat_reset(row,&report,name).map_err(|_|"星际旧报告角色、战败状态或重置时间不符")?;
                    prior=Some((reset,path,source));
                }
            }
        }
        if aliases.contains(identity){
            if let Some(blocked)=row.get("daily_blocked"){
                let blocked=blocked.as_object().ok_or_else(failed)?;
                if blocked.values().any(|value|!value.is_string())||blocked.contains_key("interstellar"){return Err(failed());}
            }
            if row.get("daily_finalization_blocked").is_some_and(|value|!value.is_boolean()||value==true){return Err(failed());}
        }
    }Ok(prior)
}
fn same_report_path(saved:&Path,expected:&Path)->bool {
    if saved==expected {return true;}
    #[cfg(windows)]
    if let Some(plain)=expected.to_str().and_then(|s|s.strip_prefix(r"\\?\")) {
        let candidate=Path::new(plain);
        return candidate.is_absolute() && candidate==saved;
    }
    false
}

#[cfg(all(test,windows))]
#[test]
fn interstellar_report_path_preserves_workspace_boundary(){
    let expected=Path::new(r"\\?\G:\game\reports\event.json");
    assert!(same_report_path(Path::new(r"G:\game\reports\event.json"),expected));
    assert!(!same_report_path(Path::new(r"G:\other\reports\event.json"),expected));
    assert!(!same_report_path(Path::new(r"G:\game\reports\..\event.json"),expected));
}
fn later_cycle(old:u32,now:u32,reset:u32)->bool { old<now && now<reset }

#[test]
fn interstellar_prior_defeat_requires_unique_idle_role_and_new_cycle(){
    use serde_json::json;
    let reason="星際開拓战败后的伙伴生命变化未确认，未重复挑战";
    let row=json!({"interstellar_reason":reason,"interstellar_observed_at":1700000000});
    let role=json!({"role":"test","combatIdle":true,"interstellarClear":false,
        "interstellarResult":reason,"resetAt":1700010000});
    let mut report=json!({"roles":[role.clone()]});
    let old=defeat_reset(&row,&report,"test").unwrap();
    assert!(!later_cycle(old,old-1,old));
    assert!(!later_cycle(old,old,old+100));
    assert!(!later_cycle(old,old+100,old+100));
    assert!(later_cycle(old,old+1,old+100));
    assert!(defeat_reset(&row,&report,"other").is_err());
    for (key,value) in [("combatIdle",json!(false)),("resetAt",Value::Null),
                        ("resetAt",json!(1699999999)),("interstellarResult",json!("unknown"))] {
        let mut changed=report.clone();
        changed["roles"][0][key]=value;
        assert!(defeat_reset(&row,&changed,"test").is_err());
    }
    report["roles"].as_array_mut().unwrap().push(role);
    assert!(defeat_reset(&row,&report,"test").is_err());
}

impl LegacyOrigin{
    pub(crate) fn capture(original:&interstellar::Original,aliases:BTreeSet<String>)->Result<Self>{
        Self::capture_role(original,aliases,"")
    }
    pub(crate) fn check_cycle(&self,now:u32,reset:u32)->Result<()>{
        if self.prior.as_ref().is_some_and(|(old,_,_)|!later_cycle(*old,now,reset)){return Err(failed());}
        Ok(())
    }
    pub(crate) fn capture_role(original:&interstellar::Original,aliases:BTreeSet<String>,name:&str)->Result<Self>{
        if aliases.is_empty()||aliases.iter().any(|identity|identity.len()!=64||!identity.bytes().all(|byte|byte.is_ascii_hexdigit())){return Err(failed());}
        let folder=original.source().ok_or_else(failed)?;
        let directory=checked(Directory::capture(folder))?;let lock_path=folder.join("unattended.lock");
        checked(crate::accounts::no_redirect(&lock_path))?;
        let lock=checked(OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&lock_path))?;
        checked(FileExt::try_lock_shared(&lock))?;
        let custody=checked(crate::settings::recruit::LegacyCustody::capture(folder,&lock))?;
        original.check_workspace_owner(&custody)?;
        let record=checked(SourceFile::capture(&folder.join("unattended.json"),512*1024*1024))?;
        let prior=if let Some(record)=&record{validate(&source_files::object(record.raw()).map_err(|_|"星际旧托管文件解析失败")?,&aliases,folder,name)?}else{None};
        let value=Self{directory,record,aliases,lock,custody,prior};value.current().map_err(|_|"星际旧记录读取后来源复核失败")?;Ok(value)
    }
    pub(crate) fn original(&self)->Result<()>{
        checked(self.custody.original())?;
        if self.aliases.is_empty()||!checked(self.lock.metadata())?.is_file(){return Err(failed());}
        // capture validated the immutable bytes for these aliases. current still verifies the live source.
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()>{
        if let Some((_,path,source))=&self.prior{checked(source_files::recheck_file(path,Some(source)))?;}
        self.original()?;checked(self.custody.current())?;checked(self.directory.recheck())?;
        checked(source_files::recheck_file(&self.directory.path().join("unattended.json"),self.record.as_ref()))?;
        checked(self.directory.recheck())?;checked(self.custody.current())
    }
    pub(crate) fn require_aliases(&self,aliases:&BTreeSet<String>)->Result<()>{
        if aliases!=&self.aliases{return Err(failed());}self.current()
    }
}
