use crate::{settings::Store,story_sweep::Options};
use serde_json::{json,Value};
#[test]
fn story_complete_backend_catalog_gate_and_safe_original_defaults_keep_reward_only_sender_closed() {
    assert!(crate::tasks::ENABLED.contains(&"sweep"));assert_eq!(crate::tasks::ENABLED.len(),97);
    assert!(crate::plan(&["sweep".into()]).unwrap().runnable);
    let task=crate::tasks().unwrap().into_iter().find(|row|row.key=="sweep").unwrap();assert_eq!(task.name,"副本掃蕩");assert!(!task.selected_by_default);
    let contract:Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let defaults=contract["params"]["sweep"]["fields"].as_array().unwrap().iter().map(|field|(field["name"].as_str().unwrap().into(),field["default"].clone())).collect::<serde_json::Map<String,Value>>();
    let options=Options::parse(Some(&Value::Object(defaults))).unwrap();assert_eq!(options.times,1);assert!(options.maximum&&options.dry&&!options.tickets);assert!(!options.writes());
    assert!(crate::tasks::RewardOptions::from_saved("sweep",options.saved()).is_err());assert!(!crate::receipts::TASKS.contains(&"sweep"));
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["sweep".into()]));
    assert!(crate::tasks::ENABLED.contains(&"guildboss"));assert!(crate::plan(&["guildboss".into()]).unwrap().runnable);
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["guildboss".into()]));
    let _gate=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();assert!(crate::tasks::recruit_entry180_fixture::admitted(&["sweep".into()]));
    for key in ["guildrace"] {assert!(crate::tasks::recruit_entry180_fixture::admitted(&["sweep".into(),key.into()]));}
}
#[test]
fn story_settings_import_save_preserve_explicit_zero_false_unknown_fields_and_original_receipt_bytes() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let saved=json!({"sweep":{"times":0,"dry_run":false,"use_max":false,"allow_tickets":false,"future":{"keep":true}},"future-task":{"raw":4}});
    std::fs::write(source.join("task_params.json"),serde_json::to_vec(&saved).unwrap()).unwrap();let config=std::fs::read(source.join("task_params.json")).unwrap();
    let folder=source.join("story_sweep_receipts");std::fs::create_dir(&folder).unwrap();let path=folder.join(format!("{}.json",crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()));
    std::fs::write(&path,b"{\"version\":1,\"role\":[7,\"ns_300\"],\"pending\":null}").unwrap();let receipt=std::fs::read(&path).unwrap();
    let store=Store::new(root.path().join("settings.protected"));let first=store.import_folder(None,&source).unwrap();let canonical=source.canonicalize().unwrap();
    let visible=json!({"times":0,"dry_run":false,"use_max":false,"allow_tickets":false});assert_eq!(first.params["sweep"],visible);
    let imported=crate::settings::story_sweep::Original::capture(&store,first.revision.as_deref(),Some(&canonical)).unwrap();assert_eq!(imported.options(),&saved["sweep"]);drop(imported);
    let changed=store.save_task(first.revision.as_deref(),"sweep",json!({"times":2})).unwrap();let mut expected=saved["sweep"].clone();expected["times"]=json!(2);let mut visible=visible;visible["times"]=json!(2);assert_eq!(changed.params["sweep"],visible);
    let reopened=Store::new(root.path().join("settings.protected"));let snapshot=reopened.snapshot().unwrap();assert_eq!(snapshot.params["sweep"],visible);
    let protected=std::fs::read_to_string(root.path().join("settings.protected")).unwrap();let plain=crate::credentials::unprotect(&protected).unwrap();let full:Value=serde_json::from_slice(&plain).unwrap();assert_eq!(full["params"]["sweep"],expected);assert_eq!(full["params"]["future-task"],saved["future-task"]);
    let original=crate::settings::story_sweep::Original::capture(&reopened,snapshot.revision.as_deref(),Some(&canonical)).unwrap();assert_eq!(original.options(),&expected);
    assert_eq!(std::fs::read(path).unwrap(),receipt);assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),config);assert!(!source.join("diamond_spending.sqlite3").exists());
}
#[test]
fn story_original_mutation_settings_lease_blocks_real_source_switch_until_release_without_creating_db() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("source");let next=root.path().join("next");for folder in [&source,&next] {std::fs::create_dir(folder).unwrap();std::fs::write(folder.join("task_params.json"),b"{\"sweep\":{\"times\":1,\"dry_run\":false}}").unwrap();}
    let store=Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let canonical=source.canonicalize().unwrap();let original=crate::settings::story_sweep::Original::capture(&store,saved.revision.as_deref(),Some(&canonical)).unwrap();
    let lease=original.mutation_lease().unwrap();assert!(store.import_folder(saved.revision.as_deref(),&next).is_err());assert!(!source.join("diamond_spending.sqlite3").exists());lease.current().unwrap();drop(lease);store.import_folder(saved.revision.as_deref(),&next).unwrap();assert!(!source.join("diamond_spending.sqlite3").exists());
}
