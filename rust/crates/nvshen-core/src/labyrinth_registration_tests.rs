use serde_json::json;
#[test]
fn labyrinth_public_entry_uses_saved_native_producer_and_never_generic_free_action(){
    assert!(crate::tasks::ENABLED.contains(&"labyrinth"));assert!(crate::plan(&["labyrinth".into()]).unwrap().runnable);
    let row=crate::tasks().unwrap().into_iter().find(|row|row.key=="labyrinth").unwrap();assert!(row.selected_by_default);
    assert!(crate::tasks::RewardOptions::from_saved("labyrinth",&json!({"advance":true})).is_err());
    assert!(!crate::receipts::TASKS.contains(&"labyrinth"));assert!(!crate::daily_complete::BRIDGED_PRODUCERS.contains(&"labyrinth"));
}
#[cfg(windows)]
#[test]
fn labyrinth_saved_false_zero_unknown_fields_and_original_config_bytes_survive_store_reopen(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let row=json!({"advance":false,"max_rooms":17,"claim_box":false,"mora_bet":0,"open_chests":false,"answer_try":false,"shop":false,"shop_buy":"7","shop_budget":0,"use_kill":true,"kill_times":0,"dry_run":false,"future":{"false":false,"zero":0,"null":null,"empty":[]}});
    let raw=serde_json::to_vec(&json!({"labyrinth":row})).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let imported=store.import_folder(None,&source).unwrap();
    let saved=store.save_task(imported.revision.as_deref(),"labyrinth",json!({"max_rooms":18})).unwrap();let source=source.canonicalize().unwrap();
    let original=crate::settings::labyrinth::Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();assert_eq!(original.options()["max_rooms"],18);
    for key in["advance","claim_box","mora_bet","open_chests","answer_try","shop","shop_buy","shop_budget","use_kill","kill_times","dry_run","future"]{assert_eq!(original.options()[key],row[key]);}
    original.current().unwrap();assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);
    let reopened=crate::settings::Store::new(root.path().join("settings.protected"));assert_eq!(reopened.snapshot().unwrap().revision,saved.revision);
    assert!(reopened.save_task(imported.revision.as_deref(),"labyrinth",json!({"max_rooms":0})).is_err());
}
