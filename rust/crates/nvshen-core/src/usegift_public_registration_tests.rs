use crate::{settings::Store,usegift::Options};
use serde_json::{json,Value};
#[test]
fn usegift_public_whole_task_keeps_default_disabled_original_editor_and_reward_only_refusal() {
    assert!(crate::tasks::ENABLED.contains(&"usegift"));assert!(crate::tasks::ENABLED.contains(&"guildboss"));assert_eq!(crate::tasks::ENABLED.len(),97);
    let rows=crate::tasks().unwrap();let task=rows.iter().find(|task|task.key=="usegift").unwrap();assert_eq!(task.name,"自選禮包");assert!(!task.selected_by_default);
    let contract:Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let defaults:serde_json::Map<String,Value>=contract["params"]["usegift"]["fields"].as_array().unwrap().iter().map(|field|(field["name"].as_str().unwrap().into(),field["default"].clone())).collect();
    let options=Options::parse(Some(&Value::Object(defaults))).unwrap();assert!(!options.use_gift&&options.dry);assert_eq!(options.maximum,1);assert_eq!(options.sub,0);assert_eq!(options.group,1);
    assert!(crate::tasks::RewardOptions::from_saved("usegift",options.saved()).is_err());assert!(!crate::receipts::TASKS.contains(&"usegift"));
    assert!(crate::plan(&["usegift".into()]).unwrap().runnable);
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["usegift".into()]));assert!(crate::plan(&["usegift".into(),"usegift".into()]).is_err());
}
#[test]
fn usegift_public_settings_import_edit_save_preserve_zero_false_empty_and_unknown_fields_without_changing_source_receipts() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let old=json!({"usegift":{"use":false,"dry_run":false,"max_use":0,"sub_bid":0,"sort_id":0,"bids":[],"future":{"keep":true}},"future-task":{"raw":4}});
    std::fs::write(source.join("task_params.json"),serde_json::to_vec(&old).unwrap()).unwrap();std::fs::write(source.join("unattended.json"),b"{\"schema\":1,\"enabled\":false,\"roles\":{}}").unwrap();
    let receipts=std::fs::read(source.join("unattended.json")).unwrap();let store=Store::new(root.path().join("settings.protected"));let first=store.import_folder(None,&source).unwrap();
    assert_eq!(first.params["usegift"]["use"],false);assert_eq!(first.params["usegift"]["dry_run"],false);assert_eq!(first.params["usegift"]["max_use"],0);
    let canonical=source.canonicalize().unwrap();let original=crate::settings::usegift::Original::capture(&store,first.revision.as_deref(),Some(&canonical)).unwrap();assert_eq!(original.options(),&old["usegift"]);drop(original);
    let mut changed=old["usegift"].clone();changed["sub_bid"]=json!(17211);changed["sort_id"]=json!(2);
    let saved=store.save_task(first.revision.as_deref(),"usegift",json!({"sub_bid":17211,"sort_id":2})).unwrap();assert_eq!(saved.params["usegift"]["sub_bid"],17211);
    let reopened=Store::new(root.path().join("settings.protected"));let snapshot=reopened.snapshot().unwrap();assert_eq!(snapshot.params["usegift"]["sub_bid"],17211);assert!(!Options::parse(Some(&changed)).unwrap().writes());
    let original=crate::settings::usegift::Original::capture(&reopened,snapshot.revision.as_deref(),Some(&canonical)).unwrap();assert_eq!(original.options(),&changed);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),receipts);
}

#[test]
fn usegift_settings_lease_serializes_real_source_switch_without_creating_missing_original_ledger() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");let next=root.path().join("next");
    for folder in [&source,&next] {std::fs::create_dir(folder).unwrap();std::fs::write(folder.join("task_params.json"),b"{\"usegift\":{\"use\":true,\"dry_run\":false,\"sub_bid\":17210,\"sort_id\":1}}").unwrap();}
    let store=Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let canonical=source.canonicalize().unwrap();
    let original=crate::settings::usegift::Original::capture(&store,saved.revision.as_deref(),Some(&canonical)).unwrap();
    let guard=original.mutation_lease().unwrap();assert!(store.import_folder(saved.revision.as_deref(),&next).is_err());
    assert!(!source.join("diamond_spending.sqlite3").exists());assert_eq!(store.legacy_source().unwrap(),Some(canonical));guard.current().unwrap();drop(guard);
    store.import_folder(saved.revision.as_deref(),&next).unwrap();assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[test]
fn usegift_source_switch_existing_removal_and_late_foreign_file_never_recreate_or_adopt_original_database() {
    for existed in [false,true] {
        let root=tempfile::tempdir().unwrap();let folder=root.path().join("source");std::fs::create_dir(&folder).unwrap();
        let path=folder.join("diamond_spending.sqlite3");let retained=folder.join("retained-original.sqlite3");
        let original=if existed {let db=rusqlite::Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE original (value TEXT); INSERT INTO original VALUES ('keep');").unwrap();drop(db);Some(std::fs::read(&path).unwrap())}else{None};
        let captured=std::sync::Arc::new(std::sync::Mutex::new(None::<Vec<u8>>));let observed=captured.clone();let moved=retained.clone();
        crate::economic::usegift::set_switch_hook(Box::new(move |path| {
            if existed {std::fs::rename(path,&moved).unwrap();}
            else {let db=rusqlite::Connection::open(path).unwrap();db.execute_batch("CREATE TABLE late_foreign (value TEXT); INSERT INTO late_foreign VALUES ('keep late');").unwrap();drop(db);*observed.lock().unwrap()=Some(std::fs::read(path).unwrap());}
        }));
        assert!(crate::economic::usegift::SourceSwitchGuard::capture(&folder).is_err());
        if existed {assert!(!path.exists());assert_eq!(std::fs::read(retained).unwrap(),original.unwrap());}
        else {assert_eq!(std::fs::read(&path).unwrap(),captured.lock().unwrap().as_ref().unwrap().as_slice());let db=rusqlite::Connection::open_with_flags(&path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<String,_,_>("SELECT value FROM late_foreign",[],|row|row.get(0)).unwrap(),"keep late");}
    }
}
#[test]
fn usegift_source_switch_absence_rejects_same_byte_parent_replacement_and_dangling_database_or_sidecar_reparse() {
    let root=tempfile::tempdir().unwrap();let folder=root.path().join("source");std::fs::create_dir(&folder).unwrap();
    let guard=crate::economic::usegift::SourceSwitchGuard::capture(&folder).unwrap();let retained=root.path().join("retained-parent");
    std::fs::rename(&folder,&retained).unwrap();std::fs::create_dir(&folder).unwrap();assert!(guard.check().is_err());assert!(!folder.join("diamond_spending.sqlite3").exists());drop(guard);
    for suffix in ["","-journal","-wal","-shm"] {
        let root=tempfile::tempdir().unwrap();let folder=root.path().join("source");std::fs::create_dir(&folder).unwrap();let target=root.path().join("missing-target");
        let leaf=folder.join(format!("diamond_spending.sqlite3{suffix}"));let link=leaf.clone();let destination=target.clone();
        crate::economic::usegift::set_switch_hook(Box::new(move |_| {
            let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"]).arg(&link).arg(&destination).output().unwrap();assert!(output.status.success());
        }));
        let result=crate::economic::usegift::SourceSwitchGuard::capture(&folder);std::fs::remove_dir(&leaf).unwrap();assert!(result.is_err(),"suffix={suffix}");
        assert!(!target.exists());assert!(!folder.join("diamond_spending.sqlite3").exists());
    }
}


#[test]
fn usegift_public44_catalog_keeps_original43_order_safe_defaults_and_typed_only_execution() {
    const ORIGINAL43:&[&str]=&["resources","sign","mail","dailygift","online","goldtouch","mainquest","feat","7day","yueka","actbox","fund","vipgift","gapscan","bag","friendenergy","dramabox","hallows","shops","hangji","lucky","eliteclaim","actdaily","actchest","7goal","7goallev","vediolike","pvp","homepet","ts","festival","orderact","giftcode","donate","tower","equipmake","dailytask","date","fastcombat","battlepass","dispatch","stonedun","arena"];
    assert_eq!(&crate::tasks::ENABLED[..43],ORIGINAL43);assert_eq!(crate::tasks::ENABLED[43],"usegift");
    assert_eq!(crate::tasks::ENABLED.len(),97);assert_eq!(crate::status().unwrap().executable_tasks,97);
    for connected in ["recruit","sweep"] {
        assert!(crate::tasks::ENABLED.contains(&connected));assert!(crate::plan(&["usegift".into(),connected.into()]).unwrap().runnable);
    }
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["usegift".into()]));
    assert!(crate::plan(&["usegift".into()]).unwrap().runnable);
    for params in [json!({}),json!({"use":true,"dry_run":false,"max_use":1,"sub_bid":17210,"sort_id":1})] {
        assert!(crate::tasks::RewardOptions::from_saved("usegift",&params).is_err());
    }
    let task=crate::tasks().unwrap().into_iter().find(|row|row.key=="usegift").unwrap();assert!(!task.selected_by_default);
    let defaults=Options::parse(None).unwrap();assert!(!defaults.use_gift);assert!(defaults.dry);assert!(!defaults.writes());
    assert!(!crate::receipts::TASKS.contains(&"usegift"));
}
