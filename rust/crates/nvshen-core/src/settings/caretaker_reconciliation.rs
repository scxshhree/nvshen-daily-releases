//! Explicit native maintenance after the user's verified administrative disposal.
//! Ordinary task admission and import never call this method or accept drift.
use super::*;
use crate::accounts::Store as Accounts;

fn refused()->String{"原托管处置证据、账号或来源版本不符，未刷新来源".into()}
fn object(raw:&[u8])->Result<Value>{
    if raw.len() as u64>MAX_CARETAKER{return Err(refused());}
    serde_json::from_slice(raw.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(raw)).map_err(|e|format!("{}（原记录 JSON：{e}）",refused()))
}
fn history(source:&Path,proof:&Value,name:&str,channel:&str,server:&str,stamp:f64)->Result<()>{
    let requested=proof["historyPath"].as_str().ok_or_else(refused)?;
    let path=PathBuf::from(requested);files::path_check(&path)?;
    let parent=source.join("result_history");files::path_check(&parent)?;
    if path.parent().map(Path::canonicalize).transpose().map_err(|_|refused())?!=Some(parent.canonicalize().map_err(|_|refused())?){return Err(refused());}
    let leaf=path.file_name().and_then(|v|v.to_str()).ok_or_else(refused)?;
    if !leaf.starts_with("20261031-0310")||!leaf.ends_with(".json"){return Err(refused());}
    let file=SourceFile::capture(&path,8*1024*1024)?.ok_or_else(refused)?;
    if file.mark().hash()!=proof["historySha256"].as_str().ok_or_else(refused)?{return Err(refused());}
    let entry:Value=serde_json::from_slice(file.raw()).map_err(|_|refused())?;
    let at=chrono::DateTime::parse_from_rfc3339(entry["at"].as_str().ok_or_else(refused)?).map_err(|_|refused())?.timestamp_millis() as f64/1000.;
    let r=&entry["result"];
    if entry["schema"]!=1||entry["kind"]!="daily"||entry["label"]!=name||!(0.0..=20.0).contains(&(stamp-at))
        ||r["state"]!="已取消"||!r["daily"].is_null()||!r["maintenance"].is_null()||r["channel"]!=channel
        ||(r["role"]!=""&&r["role"]!=format!("{name}@{server}"))
        ||r["ok"]!=0||r["fail"]!=0{return Err(refused());}
    let tasks=r["taskResults"].as_object().ok_or_else(refused)?;
    if !tasks.is_empty()&&(tasks.len()!=1||tasks.get("actchain").is_none_or(|t|t["kind"]!="unexecuted"||t["done"]!=0||t["detail"]!="已停止，未执行该任务")){return Err(refused());}
    let mut matches=0usize;
    for candidate in fs::read_dir(&parent).map_err(|_|refused())?{
        let candidate=candidate.map_err(|_|refused())?;let leaf=candidate.file_name();let Some(leaf)=leaf.to_str()else{continue;};
        if !leaf.starts_with("20261031-0310")||!leaf.ends_with(".json"){continue;}
        let Some(other)=SourceFile::capture(&candidate.path(),8*1024*1024)?else{return Err(refused());};
        let value:Value=serde_json::from_slice(other.raw()).map_err(|_|refused())?;
        if value["label"]==name&&value["kind"]=="daily"&&value["result"]["channel"]==channel{
            let at=chrono::DateTime::parse_from_rfc3339(value["at"].as_str().ok_or_else(refused)?).map_err(|_|refused())?.timestamp_millis() as f64/1000.;
            if (0.0..=20.0).contains(&(stamp-at)){matches+=1;}
        }
        other.recheck()?;
    }
    if matches!=1{return Err(refused());}file.recheck()
}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    use crate::{accounts::{Binding,NewAccount},login::Channel};
    struct Fixture{_dir:tempfile::TempDir,store:Store,accounts:String,settings:String,before:Vec<u8>,after:Vec<u8>,source:PathBuf}
    fn fixture()->Fixture{
        let dir=tempfile::tempdir().unwrap();let source=dir.path().join("legacy");fs::create_dir(&source).unwrap();fs::create_dir(dir.path().join("reports")).unwrap();
        fs::create_dir(source.join("result_history")).unwrap();fs::write(source.join("unattended.lock"),b"0").unwrap();
        fs::write(source.join("task_params.json"),br#"{"sign":{"dry_run":false},"unknown":{"zero":0,"false":false,"null":null}}"#).unwrap();
        let accounts=Accounts::new(dir.path().join("accounts-v1.json"));let mut revision=None;let mut before=json!({"schema":1,"enabled":false,"roles":{}});
        let stamp=chrono::DateTime::parse_from_rfc3339("2026-10-31T03:10:49+08:00").unwrap().timestamp();
        let report=dir.path().join("reports/old-attempt.json");fs::write(&report,b"immutable actual attempt evidence").unwrap();
        for i in 0..12{
            let name=format!("Fixture{i}");let mut new=NewAccount::temporary(format!("account{i}"),"fixture-password".into(),Channel::Gjx);
            new.binding=Some(Binding{rid:i+1,server_id:"ns_300".into(),name:name.clone()});revision=accounts.add(revision.as_deref(),new).unwrap().revision;
            let key=crate::spending::identity(&format!("account{i}"),"gjx",i+1,"ns_300").unwrap();
            before["roles"][&key]=json!({"daily_state":"blocked","daily_day":"2026-10-31","daily_reason":"已取消","daily_retry":[],"daily_attempts":1,"daily_attempt_day":"2026-10-31","daily_last_at":stamp,"daily_blocked":if i<2{json!({"bossrealm":"BOSS秘境未完成：回包结构不完整"})}else{json!({})},"other_pending":{"keep":true},"unknown":[false,0,null]});
            let h=source.join(format!("result_history/20261031-031040-{i}.json"));fs::write(&h,serde_json::to_vec(&json!({"schema":1,"at":"2026-10-31T03:10:40+08:00","label":name,"kind":"daily","result":{"state":"已取消","daily":null,"maintenance":null,"channel":"gjx","role":format!("{name}@ns_300"),"ok":0,"fail":0,"taskResults":{}}})).unwrap()).unwrap();
        }
        let old=serde_json::to_vec(&before).unwrap();fs::write(source.join("unattended.json"),&old).unwrap();
        let store=Store::new(dir.path().join("settings-v1.protected"));let settings=store.import_folder(None,&source).unwrap().revision.unwrap();
        let mut after=before.clone();
        for i in 0..12{
            let key=crate::spending::identity(&format!("account{i}"),"gjx",i+1,"ns_300").unwrap();let row=&mut after["roles"][&key];let name=format!("Fixture{i}");
            let h=source.join(format!("result_history/20261031-031040-{i}.json"));
            row["daily_state"]=json!("done");row["daily_reason"]=json!("原2026-10-31批次已取消，终态历史确认任务未开始");
            row["daily_cancelled_reconciliation"]=json!({"at":"2026-11-17T20:00:00+08:00","disposition":"cancelledBeforeTasksNotSettlement","originalDay":"2026-10-31","originalReason":"已取消","historyPath":h,"historySha256":digest(&fs::read(&h).unwrap())});
            if i<2{
                row["daily_blocked"].as_object_mut().unwrap().remove("bossrealm");
                row["daily_administrative_resolutions"]=json!({"bossrealm":{"disposition":"abandonedUnknownNotConfirmed","settlementEstablished":false,"replayAllowed":false,"originalBlock":"BOSS秘境未完成：回包结构不完整","originalDailyDay":"2026-10-31","binding":{"rid":i+1,"serverId":"ns_300","name":name},"channel":"gjx","knownNativeAttempts":[{"historyPath":report,"historySha256":digest(&fs::read(&report).unwrap()),"settledInThisHistory":false,"writes":[{"cmd":31001,"confirmed":false}]}]}});
            }
        }
        let after=serde_json::to_vec(&after).unwrap();fs::write(source.join("unattended.json"),&after).unwrap();
        Fixture{_dir:dir,store,accounts:revision.unwrap(),settings,before:old,after,source}
    }
    #[test]fn caretaker_reconciliation_refresh_preserves_every_setting_and_receipt_and_rejects_repeat(){
        let f=fixture();let before=decode(read(&f.store.path).unwrap().as_ref().map(|v|v.as_slice())).unwrap();let source_bytes=fs::read(f.source.join("unattended.json")).unwrap();
        let current=f.store.refresh_original_caretaker_after_reconciliation(&f.settings,&f.accounts,&f.before,&f.after).unwrap();
        let after=decode(read(&f.store.path).unwrap().as_ref().map(|v|v.as_slice())).unwrap();
        assert_eq!(before.archive,after.archive);assert_eq!(before.params,after.params);assert_eq!(before.care,after.care);assert_eq!(before.selected,after.selected);
        assert_eq!(fs::read(f.source.join("unattended.json")).unwrap(),source_bytes);
        let protected=fs::read(&f.store.path).unwrap();assert!(f.store.refresh_original_caretaker_after_reconciliation(current.revision.as_deref().unwrap(),&f.accounts,&f.before,&f.after).is_err());assert_eq!(fs::read(&f.store.path).unwrap(),protected);
        let proof=after.stonedun_import.as_ref().unwrap();let directory=Directory::capture(&proof.source).unwrap();let configs=CONFIGS.into_iter().map(|n|(n.into(),SourceFile::capture(&proof.source.join(n),MAX_BYTES as u64).unwrap())).collect();proof.validate_source(&directory,&configs).unwrap();
    }
    #[test]fn caretaker_reconciliation_refresh_cannot_clear_other_pending_or_falsify_settlement(){
        for variant in 0..5{let f=fixture();let mut after:Value=serde_json::from_slice(&f.after).unwrap();let key=crate::spending::identity("account0","gjx",1,"ns_300").unwrap();
            match variant{0=>{after["roles"][&key].as_object_mut().unwrap().remove("other_pending");},1=>after["roles"][&key]["daily_administrative_resolutions"]["bossrealm"]["settlementEstablished"]=json!(true),2=>after["roles"][&key]["daily_cancelled_reconciliation"]["historySha256"]=json!("0".repeat(64)),3=>after["roles"][&key]["daily_administrative_resolutions"]["arbitrary"]=json!({"cleared":true}),_=>{let old=f.source.join("result_history/20261031-031040-0.json");fs::copy(&old,f.source.join("result_history/20261031-031041-duplicate.json")).unwrap();}};
            let raw=serde_json::to_vec(&after).unwrap();fs::write(f.source.join("unattended.json"),&raw).unwrap();let settings=fs::read(&f.store.path).unwrap();assert!(f.store.refresh_original_caretaker_after_reconciliation(&f.settings,&f.accounts,&f.before,&raw).is_err());assert_eq!(fs::read(&f.store.path).unwrap(),settings);
        }
    }
    #[test]fn caretaker_reconciliation_refresh_never_rebases_other_roles_advanced_receipt_authority(){
        let f=fixture();let original=decode(read(&f.store.path).unwrap().as_ref().map(|v|v.as_slice())).unwrap().stonedun_import.unwrap();
        let root=f.source.join(ROOT);fs::create_dir(&root).unwrap();fs::write(root.join("unrelated-new.json"),b"unrelated role history not adopted").unwrap();
        f.store.refresh_original_caretaker_after_reconciliation(&f.settings,&f.accounts,&f.before,&f.after).unwrap();
        let updated=decode(read(&f.store.path).unwrap().as_ref().map(|v|v.as_slice())).unwrap().stonedun_import.unwrap();assert!(updated.receipts==original.receipts);
        assert!(updated.check_role(&updated.source,77,"ns_300").is_err(),"old absent receipt authority cannot be upgraded by caretaker maintenance");
        assert_eq!(fs::read(root.join("unrelated-new.json")).unwrap(),b"unrelated role history not adopted");
    }
}
fn validate_delta(source:&Path,before:&Value,after:&Value,saved:&crate::accounts::Snapshot)->Result<()> {
    if before["schema"]!=1||after["schema"]!=1||!before["enabled"].is_boolean(){return Err(refused());}
    let old=before["roles"].as_object().ok_or_else(refused)?;
    let new=after["roles"].as_object().ok_or_else(refused)?;
    if old.len()!=12||old.keys().ne(new.keys()){return Err(refused());}
    let mut expected=before.clone();let(mut cancelled,mut abandoned)=(0,0);
    for(key,row)in old{
        let next=&new[key];if row==next{continue;}
        let candidates=saved.accounts.iter().filter(|a|a.enabled).filter_map(|a|a.primary_role.as_ref().map(|r|(a,r)))
            .filter(|(a,r)|matches!(a.channel,crate::login::Channel::Gjx|crate::login::Channel::H365)&&crate::spending::identity(&a.account,if a.channel==crate::login::Channel::Gjx{"gjx"}else{"h365"},r.rid,&r.server_id).ok().as_ref()==Some(key)).collect::<Vec<_>>();
        if candidates.len()!=1{return Err(refused());}let(account,role)=candidates[0];
        let channel=if account.channel==crate::login::Channel::Gjx{"gjx"}else{"h365"};
        let proof=&next["daily_cancelled_reconciliation"];
        if row.get("daily_cancelled_reconciliation").is_some()||row["daily_state"]!="blocked"||row["daily_day"]!="2026-10-31"
            ||!matches!(row["daily_reason"].as_str(),Some("已取消"|"0/26"))||row["daily_retry"]!=json!([])
            ||row["daily_attempts"]!=1||row["daily_attempt_day"]!="2026-10-31"
            ||next["daily_state"]!="done"||next["daily_reason"]!="原2026-10-31批次已取消，终态历史确认任务未开始"
            ||proof["disposition"]!="cancelledBeforeTasksNotSettlement"||proof["originalDay"]!=row["daily_day"]||proof["originalReason"]!=row["daily_reason"]
            ||chrono::DateTime::parse_from_rfc3339(proof["at"].as_str().ok_or_else(refused)?).is_err(){return Err(refused());}
        history(source,proof,&role.name,channel,&role.server_id,row["daily_last_at"].as_f64().ok_or_else(refused)?)?;
        let patched=&mut expected["roles"][key];patched["daily_state"]=next["daily_state"].clone();patched["daily_reason"]=next["daily_reason"].clone();patched["daily_cancelled_reconciliation"]=proof.clone();cancelled+=1;
        if row["daily_blocked"].get("bossrealm").is_some()&&next["daily_blocked"].get("bossrealm").is_none(){
            let terminal=&next["daily_administrative_resolutions"]["bossrealm"];
            if row.get("daily_administrative_resolutions").is_some()||next["daily_administrative_resolutions"].as_object().is_none_or(|m|m.len()!=1||!m.contains_key("bossrealm"))||terminal["disposition"]!="abandonedUnknownNotConfirmed"
                ||terminal["settlementEstablished"]!=false||terminal["replayAllowed"]!=false
                ||terminal["originalBlock"]!=row["daily_blocked"]["bossrealm"]||terminal["originalDailyDay"]!=row["daily_day"]
                ||terminal["binding"]["rid"]!=role.rid||terminal["binding"]["serverId"]!=role.server_id||terminal["binding"]["name"]!=role.name||terminal["channel"]!=channel
                ||terminal["knownNativeAttempts"].as_array().is_none_or(Vec::is_empty){return Err(refused());}
            for attempt in terminal["knownNativeAttempts"].as_array().ok_or_else(refused)?{
                let path=PathBuf::from(attempt["historyPath"].as_str().ok_or_else(refused)?);files::path_check(&path)?;
                let root=source.parent().ok_or_else(refused)?.join("reports").canonicalize().map_err(|_|refused())?;
                if !path.canonicalize().map_err(|_|refused())?.starts_with(root){return Err(refused());}
                let evidence=File::open(&path).map_err(|_|refused())?;let mut bytes=Vec::new();evidence.take(64*1024*1024+1).read_to_end(&mut bytes).map_err(|_|refused())?;
                if bytes.len()>64*1024*1024||digest(&bytes)!=attempt["historySha256"].as_str().ok_or_else(refused)?
                    ||!attempt["settledInThisHistory"].is_boolean()||attempt["writes"].as_array().is_none_or(|rows|rows.is_empty()||rows.iter().any(|w|w["cmd"]!=31001||!w["confirmed"].is_boolean())){return Err(refused());}
            }
            patched["daily_blocked"].as_object_mut().ok_or_else(refused)?.remove("bossrealm");patched["daily_administrative_resolutions"]=next["daily_administrative_resolutions"].clone();abandoned+=1;
        }
    }
    if expected!=*after||cancelled!=12||abandoned!=2{return Err(refused());}Ok(())
}
impl Store{
    /// Explicit native maintenance. Does not start a task or settle any receipt.
    pub fn refresh_original_caretaker_after_reconciliation(&self,expected_settings:&str,expected_accounts:&str,before_ledger:&[u8],after_ledger:&[u8])->Result<Snapshot>{
        let raw=read(&self.path)?.ok_or_else(refused)?;if digest(&raw)!=expected_settings{return Err(format!("{}（设置版本）",refused()));}
        let document=decode(Some(&raw))?;let original=document.stonedun_import.clone().ok_or_else(refused)?;original.validate_shape()?;
        if lifecycle::capture(self,Some(expected_settings))?.is_some(){return Err(format!("{}（已有受管来源拥有者）",refused()));}
        let previous=original.caretaker.as_ref().ok_or_else(||format!("{}（缺原托管观察）",refused()))?;
        let Presence::Present{mark:old_mark}=&previous.state_file else{return Err(format!("{}（原记录不存在）",refused()));};
        if !matches!(previous.lock_file,Presence::Present{..})||old_mark.bytes()!=before_ledger.len() as u64||old_mark.hash()!=digest(before_ledger){return Err(format!("{}（原始记录摘要）",refused()));}
        let source=document.legacy_source.as_deref().ok_or_else(refused)?;if source!=original.source{return Err(format!("{}（原目录绑定）",refused()));}
        let directory=Directory::capture(source)?;let caretaker=CaretakerCapture::capture(source)?;
        let current=caretaker.mark();if current.lock_file!=previous.lock_file{return Err(format!("{}（原始托管锁身份）",refused()));}
        let Presence::Present{mark:after_mark}=&current.state_file else{return Err(format!("{}（现记录不存在）",refused()));};
        if after_mark.bytes()!=after_ledger.len() as u64||after_mark.hash()!=digest(after_ledger){return Err(format!("{}（当前记录摘要）",refused()));}
        let account_path=self.path.parent().ok_or_else(refused)?.join("accounts-v1.json");
        let account_file=SourceFile::capture(&account_path,MAX_BYTES as u64)?.ok_or_else(refused)?;
        if account_file.mark().hash()!=expected_accounts{return Err(format!("{}（账号文件摘要）",refused()));}
        let saved=Accounts::new(account_path).snapshot().map_err(|_|refused())?;if saved.revision.as_deref()!=Some(expected_accounts){return Err(format!("{}（账号版本）",refused()));}
        let before=object(before_ledger)?;let after=object(after_ledger)?;validate_delta(source,&before,&after,&saved).map_err(|e|format!("{e}（管理处置差异）"))?;
        let mut configs=BTreeMap::new();for name in CONFIGS{configs.insert(name.into(),SourceFile::capture(&source.join(name),MAX_BYTES as u64)?);}
        // These receipts are NOT refreshed by this caretaker-only transition.
        // Other roles may legitimately have advanced after import. Retain the
        // current tree through publication while leaving the old per-role
        // proof unchanged: ordinary role admission still rejects its drift.
        let receipts=RootCapture::capture(&source.join(ROOT))?;
        let mut refreshed=original.clone();refreshed.caretaker=Some(current);refreshed.validate_source(&directory,&configs)?;
        self.update_checked(Some(expected_settings),|next|{
            if next.stonedun_import.as_ref()!=Some(&original){return Err(refused());}
            next.stonedun_import=Some(refreshed.clone());Ok(())
        },||{directory.recheck()?;caretaker.recheck()?;account_file.recheck()?;receipts.recheck()?;validate_delta(source,&before,&after,&saved).map_err(|e|format!("{e}（提交前处置复核）"))?;refreshed.validate_source(&directory,&configs)})
    }
}
