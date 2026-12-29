//! Closed main qualification. A separate activation changes only registration.
use serde_json::json;
#[test]
fn interstellar_closed_main_retains_original_default_selection_and_requires_saved_native_entry(){
    assert_eq!(crate::tasks::ENABLED.len(),97);assert!(crate::tasks::ENABLED.contains(&"interstellar"));assert!(crate::plan(&["interstellar".into()]).unwrap().runnable);
    let row=crate::tasks().unwrap().into_iter().find(|row|row.key=="interstellar").unwrap();assert!(row.selected_by_default);
    assert!(crate::tasks::RewardOptions::from_saved("interstellar",&json!({"do_fight":true})).is_err());assert!(!crate::receipts::TASKS.contains(&"interstellar"));assert!(!crate::daily_complete::BRIDGED_PRODUCERS.contains(&"interstellar"));
}
#[test]
fn interstellar_original_parameter_contract_has_exact_registered_defaults_without_legacy_hidden_promotion(){
    let value:serde_json::Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();let fields=value["params"]["interstellar"]["fields"].as_array().unwrap();
    assert_eq!(fields.iter().map(|row|row["name"].as_str().unwrap()).collect::<Vec<_>>(),vec!["do_fight","skip_fight","floors","max_rounds","claim_box","claim_order","next_floor","dry_run"]);
    let saved=fields.iter().map(|row|(row["name"].as_str().unwrap().to_owned(),row["default"].clone())).collect::<serde_json::Map<_,_>>();let parsed=crate::interstellar::Options::parse(Some(&serde_json::Value::Object(saved))).unwrap();assert!(parsed.fight&&parsed.skip&&parsed.claim_box&&parsed.claim_order&&parsed.next&&!parsed.dry);assert_eq!((parsed.floors,parsed.rounds),(3,240));
    for key in["max_steps","form_mode","use_revive"]{assert!(fields.iter().all(|row|row["name"]!=key));}
}
#[cfg(windows)]
#[test]
fn interstellar_original_store_save_merges_false_zero_null_unknown_and_keeps_source_raw_bytes(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();let row=json!({"do_fight":false,"skip_fight":false,"floors":0,"max_rounds":17,"claim_box":false,"claim_order":false,"next_floor":false,"dry_run":false,"max_steps":0,"form_mode":null,"future":{"false":false,"zero":0,"null":null,"empty":[]}});
    let raw=serde_json::to_vec(&json!({"interstellar":row})).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();let store=crate::settings::Store::new(root.path().join("settings.protected"));let imported=store.import_folder(None,&source).unwrap();
    let saved=store.save_task(imported.revision.as_deref(),"interstellar",json!({"floors":1})).unwrap();let source=source.canonicalize().unwrap();let original=crate::settings::interstellar::Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();assert_eq!(original.options()["floors"],1);for key in["do_fight","skip_fight","claim_box","claim_order","next_floor","dry_run","max_steps","form_mode","future"]{assert_eq!(original.options()[key],row[key]);}
    original.current().unwrap();assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);let reopened=crate::settings::Store::new(root.path().join("settings.protected"));assert_eq!(reopened.snapshot().unwrap().revision,saved.revision);assert!(reopened.save_task(imported.revision.as_deref(),"interstellar",json!({"floors":0})).is_err());
}
