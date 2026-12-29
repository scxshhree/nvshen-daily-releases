use super::*;
use super::store::Finish;
use chrono::TimeZone;
use serde_json::json;
#[path="last_runs_tests.rs"]mod last_runs;
fn at(year:i32,month:u32,day:u32,hour:u32,minute:u32)->i64{chrono::Utc.with_ymd_and_hms(year,month,day,hour,minute,0).single().unwrap().timestamp()}
fn daily()->serde_json::Value{json!({"id":"original","name":"Original","enabled":true,"mode":"daily","time":"08:00","interval_min":0,"days":[0,1,2,3,4,5,6],"tasks":["sign"],"accounts":[],"catch_up":true,"last_run":0,"last_date":"","run_count":0})}
fn edit(id:Option<String>)->Edit{Edit{id,name:"Native".into(),enabled:true,mode:"interval".into(),time:"08:00".into(),interval_min:1,days:vec![0,1,2,3,4,5,6],tasks:vec!["sign".into()],account_ids:vec!["saved-a".into()],timezone_offset_seconds:28800,catch_up:true}}
fn target(id:&str,rid:u32)->Target{Target{account_id:id.into(),rid,server_id:"ns_300".into()}}

#[test]
fn updater_scheduler_probe_reads_disabled_pending_dispatch_under_replacement_lock() {
    use std::fs;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("scheduler-v1.json");
    let store = Store::new(path.clone());
    assert_eq!(store.probe_update().unwrap(), None);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

    let saved = store.save(None, edit(None), 1000).unwrap();
    let id = &saved.rows[0].id;
    let reserved = store.reserve(saved.revision.as_deref(), id, vec![target("saved-a", 7)], 1000, true).unwrap();
    let unknown = store.finish(&reserved, Finish::Unknown, 1000).unwrap();
    let disabled = store.set_enabled(unknown.revision.as_deref(), id, false, 1001).unwrap();
    let original = fs::read(&path).unwrap();
    fs::remove_file(path.with_extension("lock")).unwrap();
    let _replacement = crate::migration::generation::Exclusive::acquire(root.path()).unwrap();

    assert_eq!(store.probe_update().unwrap(), disabled.revision);
    let view = store.snapshot(1000 + 86400).unwrap();
    let row = &view.rows[0];
    assert_eq!(row.dispatch_state, "unknown");
    assert_eq!(row.targets, [target("saved-a", 7)]);
    assert!(!row.enabled && !row.due && row.next_at.is_none() && row.error.is_none());
    assert!(!path.with_extension("lock").exists());
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn updater_scheduler_probe_accepts_legacy_quarantine_but_not_a_native_fallback() {
    use std::fs;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("schedule.json");
    let path = root.path().join("scheduler-v1.json");
    let store = Store::new(path.clone());
    let mut legacy = daily();
    legacy["mode"] = json!("interval");
    legacy["dispatch_state"] = json!("unknown");
    let mut quarantined = daily();
    quarantined["id"] = json!("quarantined");
    quarantined["dispatch_state"] = json!("unknown");
    quarantined["native_last_trigger"] = json!("manual");
    fs::write(&source, serde_json::to_vec(&json!([legacy, quarantined])).unwrap()).unwrap();
    let imported = store.import_legacy_resolved(None, &source, 1000, 0, |_| vec![target("saved-a", 7)]).unwrap();
    assert!(imported.rows.iter().all(|row| row.error.is_some() && !row.due));
    assert_eq!(imported.rows[1].targets, [target("saved-a", 7)]);
    let before = fs::read(&path).unwrap();
    assert_eq!(store.probe_update().unwrap(), imported.revision);
    assert_eq!(fs::read(&path).unwrap(), before);

    let saved = store.save(imported.revision.as_deref(), edit(None), 1000).unwrap();
    let mut invalid: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    invalid["rows"][2]["dispatch_state"] = json!("unknown");
    invalid["rows"][2]["native_targets"] = json!("unreadable");
    let bad = serde_json::to_vec(&invalid).unwrap();
    fs::write(&path, &bad).unwrap();
    let fallback = store.snapshot(1000).unwrap();
    assert_ne!(fallback.revision, saved.revision);
    assert!(fallback.rows[2].error.is_some() && !fallback.rows[2].due);
    assert!(store.probe_update().is_err());
    assert_eq!(fs::read(path).unwrap(), bad);
}

#[test]
fn scheduler110_trigger_belongs_to_original_reservation_and_rolls_back_when_not_started(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());
    let new=store.save(None,edit(None),1000).unwrap();let id=&new.rows[0].id;
    assert!(new.rows[0].due&&new.rows[0].last_trigger.is_none());
    let original=std::fs::read(&path).unwrap();
    let undone=store.reserve(new.revision.as_deref(),id,vec![target("saved-a",7)],1000,false).unwrap();
    assert_eq!(store.snapshot(1000).unwrap().rows[0].last_trigger.as_deref(),Some("due"));
    store.finish(&undone,Finish::NotStarted,1000).unwrap();assert_eq!(std::fs::read(&path).unwrap(),original);
    let mut revision=new.revision.clone();
    for (time,manual,label) in [(1000,true,"manual"),(1100,false,"due")]{
        // Both are due at the moment of dispatch: the caller's flag, not the schedule clock, distinguishes them.
        assert!(store.snapshot(time).unwrap().rows[0].due);
        let reservation=store.reserve(revision.as_deref(),id,vec![target("saved-a",7)],time,manual).unwrap();
        let batch=uuid::Uuid::new_v4().to_string();let running=store.accepted(&reservation,&batch,time).unwrap();
        assert_eq!(running.rows[0].last_trigger.as_deref(),Some(label));
        revision=store.record_result(&reservation,&batch,"completed","confirmed",time+1).unwrap().revision;
        assert_eq!(Store::new(path.clone()).snapshot(time+2).unwrap().rows[0].last_trigger.as_deref(),Some(label));
    }
    let old=std::fs::read(&path).unwrap();let later=store.reserve(revision.as_deref(),id,vec![target("saved-a",7)],1101,true).unwrap();
    assert_eq!(store.snapshot(1101).unwrap().rows[0].last_trigger.as_deref(),Some("manual"));
    store.finish(&later,Finish::NotStarted,1101).unwrap();assert_eq!(std::fs::read(&path).unwrap(),old);
    let late=store.reserve(revision.as_deref(),id,vec![target("saved-a",7)],1200,false).unwrap();
    store.finish(&late,Finish::Unknown,1200).unwrap();
    let row=&Store::new(path.clone()).snapshot(1201).unwrap().rows[0];assert_eq!((row.dispatch_state.as_str(),row.last_trigger.as_deref()),("unknown",Some("due")));
}

#[test]
fn scheduler110_foreign_trigger_stays_only_in_original_archive_legacy_time_does_not_infer_it(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let source=root.path().join("schedule.json");
    let mut old=daily();old["run_count"]=json!(8);old["last_run"]=json!(1000);old["dispatch_state"]=json!("started");
    let mut forged=old.clone();forged["id"]=json!("foreign");forged["native_last_trigger"]=json!("due");
    let raw=serde_json::to_vec(&json!([old,forged])).unwrap();std::fs::write(&source,&raw).unwrap();
    let store=Store::new(path.clone());let view=store.import_legacy(None,&source,1700,28800).unwrap();let rows=&view.rows;
    assert!(rows[0].error.is_none()&&rows[0].last_trigger.is_none());assert_eq!(rows[0].run_count,8);
    assert!(rows[1].error.is_some()&&rows[1].last_trigger.is_none());
    assert!(store.reserve(view.revision.as_deref(),"foreign",vec![target("saved-a",7)],1700,true).is_err());
    let doc:serde_json::Value=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(doc["legacyArchive"][1]["native_last_trigger"],"due");assert!(doc["rows"][1].get("native_last_trigger").is_none());
    assert_eq!(std::fs::read(&source).unwrap(),raw);
}
#[test]
fn scheduler_clock_daily_weekdays_catchup_boundaries_and_original_timezone(){
    let raw=daily();let point=at(2026,11,16,0,0);let profile=model::parse(&raw,28800,point).unwrap();assert!(model::due(&profile,point));assert!(!model::due(&profile,point-1));
    assert!(model::due(&profile,point+180*60+59));assert!(!model::due(&profile,point+181*60));
    let mut no_catch=raw.clone();no_catch["catch_up"]=json!(false);let profile=model::parse(&no_catch,28800,point).unwrap();assert!(model::due(&profile,point+119));assert!(!model::due(&profile,point+120));
    let mut monday=raw;monday["days"]=json!([0]);let profile=model::parse(&monday,28800,point).unwrap();assert!(model::due(&profile,point));assert!(!model::due(&profile,point+86400));
    assert_eq!(model::next_at(&profile,point),Some(point+7*86400));
    let utc=model::parse(&daily(),0,point).unwrap();assert!(!model::due(&utc,point));assert!(model::due(&utc,point+8*3600));
}
#[test]
fn scheduler_clock_cross_midnight_uses_date_not_elapsed_twenty_four_hours(){
    let mut raw=daily();raw["time"]=json!("00:10");raw["last_date"]=json!("2026-11-16");let next=at(2026,11,16,16,10);raw["last_run"]=json!(next-20*60);
    let profile=model::parse(&raw,28800,next).unwrap();assert!(model::due(&profile,next));
    raw["last_date"]=json!("2026-11-17");let profile=model::parse(&raw,28800,next).unwrap();assert!(!model::due(&profile,next));
}
#[test]
fn scheduler_interval_preserves_zero_false_and_unknown_dispatch_without_new_day_permission(){
    let mut raw=daily();raw["mode"]=json!("interval");raw["interval_min"]=json!(2);raw["last_run"]=json!(1000.5);
    let profile=model::parse(&raw,28800,1120).unwrap();assert!(!model::due(&profile,1120));assert!(model::due(&profile,1121));assert_eq!(model::next_at(&profile,1100),Some(1121));
    raw["interval_min"]=json!(0);assert!(model::parse(&raw,28800,100000).is_err());raw["interval_min"]=json!(2);
    for state in ["reserved","unknown"]{raw["dispatch_state"]=json!(state);let profile=model::parse(&raw,28800,100000).unwrap();assert!(!model::due(&profile,100000));assert_eq!(profile.next_at,None);}
    raw["dispatch_state"]=json!("");raw["enabled"]=json!(false);assert!(!model::parse(&raw,28800,100000).unwrap().due);
}
#[test]
fn scheduler_import_keeps_original_unknown_zero_disabled_and_does_not_reset_pending(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("schedule.json");let mut first=daily();first["enabled"]=json!(false);first["dispatch_state"]=json!("unknown");first["future"]=json!({"off":false,"count":0,"opaque":[0,false]});
    let raw=serde_json::to_vec(&json!({"_note":"original","future":0,"schedules":[first]})).unwrap();std::fs::write(&source,&raw).unwrap();
    let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());let saved=store.import_legacy(None,&source,at(2026,11,16,0,0),28800).unwrap();assert!(!saved.rows[0].enabled);assert_eq!(saved.rows[0].interval_min,0);assert_eq!(saved.rows[0].dispatch_state,"unknown");
    let stored:serde_json::Value=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();assert_eq!(stored["legacyArchive"],serde_json::from_slice::<serde_json::Value>(&raw).unwrap());assert_eq!(stored["rows"][0]["future"],json!({"off":false,"count":0,"opaque":[0,false]}));
    assert!(store.reserve(saved.revision.as_deref(),"original",vec![target("saved-a",7)],at(2026,11,18,0,0),true).is_err());assert!(store.save(saved.revision.as_deref(),edit(Some("original".into())),100000).is_err());
    let disabled=store.set_enabled(saved.revision.as_deref(),"original",false,100000).unwrap();assert_eq!(disabled.rows[0].dispatch_state,"unknown");assert!(store.set_enabled(disabled.revision.as_deref(),"original",true,100000).is_err());assert_eq!(std::fs::read(source).unwrap(),raw);
}
#[test]
fn scheduler_legacy_route_survives_reopen_and_uses_independent_batch_only_with_fixed_accounts() {
    let root=tempfile::tempdir().unwrap();
    let source=root.path().join("schedule.json");
    let path=root.path().join("scheduler-v1.json");
    let mut original=daily();
    original["accounts"]=json!(["original-account"]);
    let raw=serde_json::to_vec(&json!({"schedules":[original]})).unwrap();
    std::fs::write(&source,&raw).unwrap();
    let store=Store::new(path.clone());
    let imported=store.import_legacy(None,&source,1000,28800).unwrap();
    assert!(imported.rows[0].follows_foreground);
    let mut rename=edit(Some("original".into()));
    rename.account_ids.clear();
    let renamed=store.save(imported.revision.as_deref(),rename,1000).unwrap();
    let reopened=Store::new(path.clone()).snapshot(1001).unwrap();
    assert_eq!(reopened.revision,renamed.revision);
    assert!(reopened.rows[0].follows_foreground);
    assert_eq!(reopened.rows[0].legacy_accounts,["original-account"]);

    let fixed=store.save(reopened.revision.as_deref(),edit(Some("original".into())),1001).unwrap();
    assert!(!fixed.rows[0].follows_foreground);
    assert_eq!(fixed.rows[0].account_ids,["saved-a"]);
    let mut native=edit(None);
    native.account_ids.clear();
    let mixed=store.save(fixed.revision.as_deref(),native,1002).unwrap();
    assert!(!mixed.rows[1].follows_foreground);
    assert_eq!(std::fs::read(&source).unwrap(),raw);
    let document:serde_json::Value=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(document["legacyArchive"]["schedules"][0]["accounts"],json!(["original-account"]));
}
#[test]
fn scheduler_native_reservation_blocks_same_role_alias_restart_and_day_but_other_role_is_independent(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());let first=store.save(None,edit(None),1000).unwrap();let id=first.rows[0].id.clone();
    let original=store.reserve(first.revision.as_deref(),&id,vec![target("saved-a",7)],1000,false).unwrap();
    let reopened=Store::new(path.clone());let pending=reopened.snapshot(1000+86400).unwrap();assert_eq!(pending.rows[0].dispatch_state,"reserved");assert!(reopened.reserve(pending.revision.as_deref(),&id,vec![target("alias-b",7)],1000+86400,true).is_err());
    let added=reopened.save(pending.revision.as_deref(),edit(None),1000+86400).unwrap();let other=added.rows[1].id.clone();assert!(reopened.reserve(added.revision.as_deref(),&other,vec![target("alias-b",7)],1000+86400,true).is_err());
    let independent=reopened.reserve(added.revision.as_deref(),&other,vec![target("saved-c",8)],1000+86400,true).unwrap();let done=reopened.finish(&independent,Finish::NotStarted,1000+86400).unwrap();assert_eq!(done.rows[1].run_count,0);assert_eq!(done.rows[1].last_run,0.0);
    let unknown=reopened.finish(&original,Finish::Unknown,1000+86400).unwrap();assert_eq!(unknown.rows[0].dispatch_state,"unknown");let final_file=std::fs::read(&path).unwrap();assert!(Store::new(path.clone()).reserve(unknown.revision.as_deref(),&id,vec![target("another-alias",7)],1000+2*86400,true).is_err());assert_eq!(std::fs::read(path).unwrap(),final_file);
}
#[test]
fn scheduler_store_revision_conflict_corruption_and_duplicate_original_ids_never_become_empty_plan(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());let saved=store.save(None,edit(None),1000).unwrap();let before=std::fs::read(&path).unwrap();assert!(store.save(None,edit(None),1000).is_err());assert_eq!(std::fs::read(&path).unwrap(),before);
    assert!(store.set_enabled(Some(&"0".repeat(64)),&saved.rows[0].id,false,1000).is_err());std::fs::write(&path,b"truncated original record").unwrap();assert!(store.snapshot(1000).is_err());assert_eq!(std::fs::read(&path).unwrap(),b"truncated original record");
    let another=root.path().join("other");std::fs::create_dir(&another).unwrap();let source=another.join("schedule.json");std::fs::write(&source,serde_json::to_vec(&json!([daily(),daily()])).unwrap()).unwrap();let imported=Store::new(another.join("scheduler-v1.json")).import_legacy(None,&source,1000,28800).unwrap();assert_eq!(imported.rows.len(),2);assert!(imported.rows.iter().all(|row|row.error.is_some()&&!row.due));
}
#[tokio::test]
async fn scheduler_host_gate_and_power_pause_prevent_new_dispatch_without_creating_account_or_receipt_files(){
    let root=tempfile::tempdir().unwrap();let controller=Controller::default();controller.initialize(root.path().into(),root.path().join("leases")).unwrap();controller.set_host_admission(std::sync::Arc::new(||Err("synthetic native migration gate".into()))).unwrap();
    assert!(controller.run_once("missing","stale",&[]).await.unwrap_err().contains("native migration gate"));assert_eq!(std::fs::read_dir(root.path()).unwrap().count(),0);
    controller.begin_power_pause();assert!(controller.run_once("missing","stale",&[]).await.is_err());controller.drain_power_pause().await.unwrap();controller.resume_power().unwrap();controller.shutdown().await.unwrap();assert!(controller.resume_power().is_err());assert_eq!(std::fs::read_dir(root.path()).unwrap().count(),0);
}

#[test]
fn scheduler_imported_unknown_binds_original_role_once_and_never_reassigns_to_later_account_alias(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("schedule.json");let mut raw=daily();raw["dispatch_state"]=json!("unknown");raw["accounts"]=json!(["original-saved-account"]);std::fs::write(&source,serde_json::to_vec(&json!([raw])).unwrap()).unwrap();
    let store=Store::new(root.path().join("scheduler-v1.json"));let saved=store.import_legacy_resolved(None,&source,1000,28800,|_|vec![target("original-id",7)]).unwrap();assert_eq!(saved.rows[0].targets,vec![target("original-id",7)]);
    let current=Store::new(root.path().join("scheduler-v1.json")).snapshot(1000+86400).unwrap();let added=store.save(current.revision.as_deref(),edit(None),1000+86400).unwrap();let id=added.rows[1].id.clone();assert!(store.reserve(added.revision.as_deref(),&id,vec![target("later-alias",7)],1000+86400,true).is_err());
    let other=store.reserve(added.revision.as_deref(),&id,vec![target("independent",8)],1000+86400,true).unwrap();store.finish(&other,Finish::NotStarted,1000+86400).unwrap();assert_eq!(store.snapshot(1000+86400).unwrap().rows[0].targets,vec![target("original-id",7)]);
}

#[cfg(windows)]
#[test]
fn scheduler_first_import_waits_for_original_pending_role_binding() {
    use crate::{accounts::{Binding, NewAccount, Store as Accounts}, login::Channel, settings::Store as Settings};
    use std::fs;

    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("tauri");
    let legacy = root.path().join("legacy");
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("gui_state.json"), br#"{"checked":["sign"]}"#).unwrap();
    Settings::new(data.join("settings-v1.protected")).import_folder(None, &legacy).unwrap();
    let mut pending = daily();
    pending["enabled"] = json!(false);
    pending["dispatch_state"] = json!("unknown");
    pending["accounts"] = json!(["original-pending-account"]);
    let raw = serde_json::to_vec(&json!([pending])).unwrap();
    let source = legacy.join("schedule.json");
    fs::write(&source, &raw).unwrap();
    let owner = Controller::default();
    owner.initialize(data.clone(), root.path().join("leases")).unwrap();
    let native = data.join("scheduler-v1.json");
    assert!(owner.import_if_present().unwrap_err().contains("先导入原账号"));
    assert!(!native.exists());

    let accounts = Accounts::new(data.join("accounts-v1.json"));
    let other = accounts.add(None, NewAccount::temporary("different-account".into(), "fixture".into(), Channel::Gjx)).unwrap();
    assert!(owner.import_if_present().unwrap_err().contains("原角色绑定"));
    assert!(!native.exists());

    let mut original = NewAccount::temporary("original-pending-account".into(), "fixture".into(), Channel::Gjx);
    original.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
    let saved = accounts.add(other.revision.as_deref(), original).unwrap();
    owner.import_if_present().unwrap();
    let snapshot = Store::new(native.clone()).snapshot(1000).unwrap();
    let row = &snapshot.rows[0];
    let original = saved.accounts.iter().find(|row| row.account == "original-pending-account").unwrap();
    assert_eq!(row.targets, [target(&original.id, 7)]);
    assert_eq!(row.dispatch_state, "unknown");
    assert!(!row.enabled && !row.due);
    let published = fs::read(&native).unwrap();
    owner.import_if_present().unwrap();
    assert_eq!(fs::read(&native).unwrap(), published);
    assert_eq!(fs::read(source).unwrap(), raw);
}

#[test]
fn scheduler_interrupted_accepted_run_holds_original_role_until_owner_records_result() {
    let root=tempfile::tempdir().unwrap();
    let path=root.path().join("scheduler-v1.json");
    let store=Store::new(path.clone());
    let original=store.save(None,edit(None),1000).unwrap();
    let id=original.rows[0].id.clone();
    let held=store.reserve(original.revision.as_deref(),&id,vec![target("saved-a",7)],1000,true).unwrap();
    let batch=uuid::Uuid::new_v4().to_string();
    store.accepted(&held,&batch,1000).unwrap();

    let restarted=Store::new(path.clone());
    let next_day=1000+86400;
    let view=restarted.snapshot(next_day).unwrap();
    assert_eq!(view.rows[0].last_result,"running");
    assert!(!view.rows[0].due);
    assert!(view.rows[0].next_at.is_none());
    let stale=view.revision.as_deref();
    let raw=std::fs::read(&path).unwrap();
    assert!(restarted.reserve(stale,&id,vec![target("alias",7)],next_day,true).is_err());
    assert!(restarted.save(stale,edit(Some(id.clone())),next_day).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),raw);
    let disabled=restarted.set_enabled(stale,&id,false,next_day).unwrap();
    assert!(restarted.set_enabled(disabled.revision.as_deref(),&id,true,next_day).is_err());
    let extra=restarted.save(disabled.revision.as_deref(),edit(None),next_day).unwrap();
    let other=&extra.rows[1].id;
    assert!(restarted.reserve(extra.revision.as_deref(),other,vec![target("alias",7)],next_day,true).is_err());
    let independent=restarted.reserve(extra.revision.as_deref(),other,vec![target("other",8)],next_day,true).unwrap();
    restarted.finish(&independent,Finish::NotStarted,next_day).unwrap();
    assert!(restarted.record_result(&held,&uuid::Uuid::new_v4().to_string(),"completed","wrong owner",next_day).is_err());
    let settled=restarted.record_result(&held,&batch,"completed","original owner",next_day).unwrap();
    assert!(restarted.reserve(settled.revision.as_deref(),other,vec![target("alias",7)],next_day,true).is_ok());
}

#[test]
fn scheduler_accepted_but_normally_incomplete_run_is_not_mislabeled_unknown_or_permanently_disabled(){
 let root=tempfile::tempdir().unwrap();let store=Store::new(root.path().join("scheduler-v1.json"));let saved=store.save(None,edit(None),1000).unwrap();let id=saved.rows[0].id.clone();let reserved=store.reserve(saved.revision.as_deref(),&id,vec![target("saved-a",7)],1000,false).unwrap();let run=uuid::Uuid::new_v4().to_string();
 store.accepted(&reserved,&run,1000).unwrap();let ended=store.record_result(&reserved,&run,"incomplete","未进入任务",1001).unwrap();assert_eq!(ended.rows[0].dispatch_state,"started");assert_eq!(ended.rows[0].last_result,"incomplete");assert!(store.snapshot(1060).unwrap().rows[0].due);
 let next=store.snapshot(1060).unwrap();let reserved=store.reserve(next.revision.as_deref(),&id,vec![target("saved-a",7)],1060,false).unwrap();assert_eq!(store.snapshot(1060+86400).unwrap().rows[0].dispatch_state,"reserved");let blocked=store.snapshot(1060+86400).unwrap();assert!(store.reserve(blocked.revision.as_deref(),&id,vec![target("alias",7)],1060+86400,true).is_err());drop(reserved);
}

#[test]
fn scheduler_profile_edit_during_preflight_rejects_old_reservation_without_advancing_run_history(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());
    let saved=store.save(None,edit(None),1000).unwrap();let id=saved.rows[0].id.clone();
    let mut changed=edit(Some(id.clone()));changed.tasks=vec!["online".into()];changed.account_ids=vec!["saved-b".into()];
    let edited=store.save(saved.revision.as_deref(),changed,1001).unwrap();let bytes=std::fs::read(&path).unwrap();
    assert!(store.reserve(saved.revision.as_deref(),&id,vec![target("saved-a",7)],1001,true).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),bytes);let row=&edited.rows[0];assert_eq!(row.run_count,0);assert_eq!(row.last_run,0.0);assert_eq!(row.dispatch_state,"");assert!(row.targets.is_empty());
    assert_eq!(row.tasks,vec!["online"]);assert_eq!(row.account_ids,vec!["saved-b"]);assert!(row.due);
    let accepted=store.reserve(edited.revision.as_deref(),&id,vec![target("saved-b",8)],1002,true).unwrap();
    let current=store.snapshot(1002).unwrap();assert_eq!(current.rows[0].targets,vec![target("saved-b",8)]);store.finish(&accepted,Finish::NotStarted,1002).unwrap();
}

#[test]
fn scheduler_remove_reopens_without_dispatch_but_retains_exact_plan_and_result() {
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());
    let source=root.path().join("schedule.json");let mut old=daily();old["future"]=json!({"field":[0,false]});
    std::fs::write(&source,serde_json::to_vec(&json!([old])).unwrap()).unwrap();
    let imported=store.import_legacy(None,&source,1000,0).unwrap();
    let reserved=store.reserve(imported.revision.as_deref(),"original",vec![target("saved-a",7)],1000,true).unwrap();
    let run=uuid::Uuid::new_v4().to_string();
    for stage in ["reserved","running","completed"] {
        let current=match stage {
            "reserved"=>store.snapshot(1000).unwrap(),
            "running"=>store.accepted(&reserved,&run,1000).unwrap(),
            kind=>store.record_result(&reserved,&run,kind,"原结果",1001).unwrap(),
        };
        let raw=std::fs::read(&path).unwrap();
        if stage!="completed" {
            assert!(store.remove(current.revision.as_deref(),"original",1002).is_err());
            assert_eq!(std::fs::read(&path).unwrap(),raw);
            continue;
        }
        assert!(store.remove(imported.revision.as_deref(),"original",1002).is_err());
        let before:serde_json::Value=serde_json::from_slice(&raw).unwrap();
        let after=store.remove(current.revision.as_deref(),"original",1002).unwrap();
        assert!(Store::new(path.clone()).snapshot(1003).unwrap().rows.is_empty());
        assert!(store.reserve(after.revision.as_deref(),"original",vec![target("saved-a",7)],1003,true).is_err());
        let saved:serde_json::Value=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["removedPlans"][0],before["rows"][0]);assert_eq!(saved["legacyArchive"],before["legacyArchive"]);
    }
}

#[test]
fn scheduler109_pending_preserves_original_run_and_role_after_disable_restart_and_alias() {
    let root=tempfile::tempdir().unwrap();
    let path=root.path().join("scheduler-v1.json");
    let store=Store::new(path.clone());
    let one=store.save(None,edit(None),1000).unwrap();
    let two=store.save(one.revision.as_deref(),edit(None),1000).unwrap();
    let id=&two.rows[0].id;let other=&two.rows[1].id;
    let reservation=store.reserve(two.revision.as_deref(),id,vec![target("saved-a",7)],1000,true).unwrap();
    let run=uuid::Uuid::new_v4().to_string();
    store.accepted(&reservation,&run,1000).unwrap();
    let pending=store.record_result(&reservation,&run,"pending","原回包缺失",1001).unwrap();
    assert!(!pending.rows[0].due&&pending.rows[0].next_at.is_none());
    let disabled=store.set_enabled(pending.revision.as_deref(),id,false,1002).unwrap();
    drop(store);
    let later=1000+86400;
    let store=Store::new(path.clone());
    let reopened=store.snapshot(later).unwrap();
    assert_eq!(disabled.revision,reopened.revision);
    let row=&reopened.rows[0];
    assert_eq!((&*row.dispatch_state,&*row.last_result,&*row.last_detail),("started","pending","原回包缺失"));
    assert_eq!(row.targets,vec![target("saved-a",7)]);
    assert!(!row.enabled&&!row.due&&row.next_at.is_none());
    let bytes=std::fs::read(&path).unwrap();
    let raw:serde_json::Value=serde_json::from_slice(&bytes).unwrap();
    assert_eq!(raw["rows"][0]["native_attempt"],reservation.attempt);
    assert_eq!(raw["rows"][0]["native_run_id"],run);
    let revision=reopened.revision.as_deref();
    assert!(store.reserve(revision,id,vec![target("saved-a",7)],later,true).is_err());
    assert!(store.reserve(revision,id,vec![target("other",8)],later,true).is_err());
    assert!(store.reserve(revision,other,vec![target("alias",7)],later,false).is_err());
    assert!(store.reserve(revision,other,vec![target("alias",7)],later,true).is_err());
    assert!(store.set_enabled(revision,id,true,later).is_err());
    assert!(store.remove(revision,id,later).is_err());
    assert!(store.save(revision,edit(Some(id.clone())),later).is_err());
    assert!(store.record_result(&reservation,&run,"completed","迟到的结束通知",later).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),bytes);
    let separate=store.reserve(revision,other,vec![target("other",8)],later,true).unwrap();
    store.finish(&separate,Finish::NotStarted,later).unwrap();
}

#[test]
fn scheduler109_settlement_prioritizes_pending_tasks_rows_and_cleanup_without_reclassifying_failures() {
    use crate::{batch::{Row,Status}, free_rewards::Kind};
    fn row(status:Status,kind:Kind)->Row {
        Row{id:"a".into(),account:"saved".into(),channel:crate::login::Channel::Gjx,
            role:crate::accounts::Binding{rid:7,server_id:"ns_300".into(),name:"Original".into()},
            status,phase:String::new(),connected:false,detail:"row".into(),steps:vec![],remaining:vec![],history_id:None,
            history_error:None,resources_queried:0,results:vec![crate::history::Outcome{
                task:"sign".into(),kind,done:0,remaining_rewards:0,detail:"task".into(),observations:vec![]}]}
    }
    let mut batch=crate::batch::Snapshot::default();
    for outer in [Status::Cancelled,Status::Failed,Status::Completed] {
        batch.rows=vec![row(Status::Cancelled,Kind::Failed),row(outer,Kind::Pending)];
        batch.cleanup_error=Some("other cleanup".into());
        assert_eq!(Controller::settled_result(&batch),("pending","task"));
    }
    batch.rows=vec![row(Status::Cancelled,Kind::Failed),row(Status::Pending,Kind::Ready)];
    assert_eq!(Controller::settled_result(&batch),("pending","row"));
    batch.rows=vec![row(Status::Completed,Kind::Completed)];
    assert_eq!(Controller::settled_result(&batch),("failed","other cleanup"));
    batch.cleanup_error=None;
    assert_eq!(Controller::settled_result(&batch),("completed","row"));
    for (status,kind,expected) in [
        (Status::Failed,Kind::Failed,"failed"),(Status::Cancelled,Kind::Failed,"cancelled"),
        (Status::Incomplete,Kind::Deferred,"incomplete"),(Status::Completed,Kind::Skipped,"incomplete"),
    ] {
        batch.rows=vec![row(status,kind)];
        assert_eq!(Controller::settled_result(&batch).0,expected);
    }
    batch.rows=vec![row(Status::Incomplete,Kind::Deferred),row(Status::Pending,Kind::Failed)];
    batch.cleanup_error=Some("failed disconnect".into());
    assert_eq!(Controller::settled_result(&batch),("pending","row"));
    batch.rows.pop();
    assert_eq!(Controller::settled_result(&batch),("failed","failed disconnect"));
}

#[test]
fn scheduler_rename_preserves_original_legacy_accounts_until_explicit_replacement() {
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let source=root.path().join("schedule.json");
    let mut old=daily();old["accounts"]=json!(["original-name"]);std::fs::write(&source,serde_json::to_vec(&json!([old])).unwrap()).unwrap();
    let store=Store::new(path.clone());let loaded=store.import_legacy(None,&source,1000,0).unwrap();
    let mut change=edit(Some("original".into()));change.account_ids.clear();
    let kept=store.save(loaded.revision.as_deref(),change.clone(),1001).unwrap();
    assert_eq!(Store::new(path.clone()).snapshot(1001).unwrap().rows[0].legacy_accounts,vec!["original-name"]);
    let raw=std::fs::read(&path).unwrap();let mut fixed=change.clone();fixed.account_ids=vec!["saved-b".into()];
    assert!(store.save_selection(kept.revision.as_deref(),fixed.clone(),1002,true).is_err());assert_eq!(std::fs::read(&path).unwrap(),raw);
    assert!(store.save_selection(loaded.revision.as_deref(),change.clone(),1002,true).is_err());
    let following=store.save_selection(kept.revision.as_deref(),change,1002,true).unwrap();
    assert!(following.rows[0].legacy_accounts.is_empty()&&following.rows[0].account_ids.is_empty());
    let changed=store.save(following.revision.as_deref(),fixed,1003).unwrap();assert_eq!(changed.rows[0].account_ids,vec!["saved-b"]);
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap()["legacyArchive"][0]["accounts"],json!(["original-name"]));
}

#[test]
fn scheduler_remove_unknown_legacy_dispatch_does_not_release_role_fence() {
    let root=tempfile::tempdir().unwrap();let path=root.path().join("scheduler-v1.json");let source=root.path().join("schedule.json");
    let mut old=daily();old["dispatch_state"]=json!("unknown");
    std::fs::write(&source,serde_json::to_vec(&json!([old])).unwrap()).unwrap();let store=Store::new(path.clone());
    let view=store.import_legacy_resolved(None,&source,1000,0,|_|vec![target("saved-a",7)]).unwrap();
    let raw=std::fs::read(&path).unwrap();assert!(store.remove(view.revision.as_deref(),"original",1001).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),raw);
    let new=store.save(view.revision.as_deref(),edit(None),1001).unwrap();
    assert!(store.reserve(new.revision.as_deref(),&new.rows[1].id,vec![target("alias",7)],1002,true).is_err());
}

#[test]
fn scheduler_manual_reservation_cannot_bypass_imported_identity_errors(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("schedule.json");
    let mut foreign=daily();foreign["id"]=json!("foreign");foreign["native_targets"]=json!([target("foreign-id",99)]);
    let mut foreign_result=daily();foreign_result["id"]=json!("foreign-result");foreign_result["dispatch_state"]=json!("started");foreign_result["native_last_result"]=json!("completed");
    std::fs::write(&source,serde_json::to_vec(&json!([daily(),daily(),foreign,foreign_result])).unwrap()).unwrap();
    let path=root.path().join("scheduler-v1.json");let store=Store::new(path.clone());let imported=store.import_legacy(None,&source,1000,28800).unwrap();let bytes=std::fs::read(&path).unwrap();
    assert_eq!(imported.rows.len(),4);
    for row in &imported.rows{assert!(row.error.is_some());assert!(store.reserve(imported.revision.as_deref(),&row.id,vec![target("saved-a",7)],1000,true).is_err());assert_eq!(std::fs::read(&path).unwrap(),bytes);}
    assert!(store.snapshot(1000+86400).unwrap().rows.iter().all(|row|row.run_count==0&&row.last_result.is_empty()&&!row.due));
    let raw:serde_json::Value=serde_json::from_slice(&bytes).unwrap();
    assert_eq!(raw["legacyArchive"][3]["native_last_result"],"completed");
}
