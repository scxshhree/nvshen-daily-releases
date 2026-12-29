use serde_json::json;
#[test]
fn blackshop_registration_requires_saved_account_and_keeps_original_public_prefix(){
 assert_eq!(crate::tasks::ENABLED.len(),97);assert!(crate::tasks::ENABLED.contains(&"blackshop"));assert!(crate::plan(&["blackshop".into()]).unwrap().runnable);
 assert!(crate::tasks::RewardOptions::from_saved("blackshop",&json!({})).is_err());assert!(!crate::receipts::TASKS.contains(&"blackshop"));
 let row=crate::tasks().unwrap().into_iter().find(|row|row.key=="blackshop").unwrap();assert!(!row.selected_by_default);
}
#[cfg(windows)]
#[test]
fn blackshop_real_store_partial_edits_preserve_false_zero_null_unknown_and_source_bytes(){
 let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
 let original=json!({"blackshop":{"auto_coin":false,"items":"","max_refresh":0,"coin_budget":0,"coin_reserve":0,"diamond_budget":0,"opaque":{"null":null,"zero":0,"false":false}}});
 let raw=serde_json::to_vec(&original).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();let store=crate::settings::Store::new(root.path().join("settings.protected"));
 let saved=store.import_folder(None,&source).unwrap();let changed=store.save_task(saved.revision.as_deref(),"blackshop",json!({"auto_refresh":false})).unwrap();
 let row=&changed.params["blackshop"];assert_eq!(row["opaque"],original["blackshop"]["opaque"]);assert_eq!(row["coin_budget"],0);assert_eq!(row["auto_coin"],false);assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);
 let source=source.canonicalize().unwrap();let held=crate::settings::blackshop::Original::capture(&store,changed.revision.as_deref(),Some(&source)).unwrap();
 let mut expected=original["blackshop"].clone();expected["auto_refresh"]=json!(false);
 assert_eq!(held.options(),&expected);
 let held_options=crate::blackshop::Options::parse(Some(held.options())).unwrap();
 assert_eq!(held_options.editable(),crate::blackshop::Options::parse(Some(row)).unwrap().editable());
 assert_eq!(held_options.editable(),crate::blackshop::Options::parse(Some(&expected)).unwrap().editable());
 assert!(store.save_task(changed.revision.as_deref(),"blackshop",json!({"items":"1:0"})).is_err());assert_eq!(store.snapshot().unwrap().revision,changed.revision);
}
