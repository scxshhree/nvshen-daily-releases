use super::*;
#[test]fn transfer_full_private_settings_preserve_unknown_false_zero_and_rebind_actual_source(){
    let source=tempfile::tempdir().unwrap();let legacy=source.path().join("legacy");fs::create_dir(&legacy).unwrap();
    let raw=br#"{"stonedun":{"max_sweep":0,"future":{"disabled":false,"amount":0,"nullable":null}},"dispatch":{"future":0}}"#;
    fs::write(legacy.join("task_params.json"),raw).unwrap();
    let original=Store::new(source.path().join("settings-v1.protected"));let saved=original.import_folder(None,&legacy).unwrap();
    let before=fs::read(&original.path).unwrap();let portable=capture(&original,saved.revision.as_deref()).unwrap();
    let destination=tempfile::tempdir().unwrap();fs::create_dir(destination.path().join("legacy")).unwrap();fs::write(destination.path().join("legacy/task_params.json"),raw).unwrap();
    let target=destination.path().join("settings-v1.protected");install(&target,&destination.path().join("legacy"),&portable).unwrap();
    let current=Store::new(target);let next=current.snapshot().unwrap();assert_eq!(next.params,saved.params);assert_eq!(next.care,saved.care);assert_eq!(fs::read(&original.path).unwrap(),before);
    let canonical=destination.path().join("legacy").canonicalize().unwrap();assert_eq!(current.legacy_source().unwrap(),Some(canonical.clone()));
    stonedun::Original::capture_at_load(&current,next.revision.as_deref(),Some(&canonical)).unwrap().recheck_current().unwrap();
    assert_eq!(fs::read(destination.path().join("legacy/task_params.json")).unwrap(),raw);
}
#[test]fn transfer_settings_foreign_archive_or_existing_target_refused_with_original_bytes(){
    let source=tempfile::tempdir().unwrap();let store=Store::new(source.path().join("settings-v1.protected"));let portable=capture(&store,None).unwrap();let target=source.path().join("existing/settings-v1.protected");fs::create_dir(target.parent().unwrap()).unwrap();fs::create_dir(target.parent().unwrap().join("legacy")).unwrap();fs::write(&target,b"unknown user original").unwrap();
    assert!(install(&target,&target.parent().unwrap().join("legacy"),&portable).is_err());assert_eq!(fs::read(&target).unwrap(),b"unknown user original");
}
#[test]fn transfer_settings_missing_source_is_not_replaced_with_default_or_created(){let temp=tempfile::tempdir().unwrap();let store=Store::new(temp.path().join("missing/settings-v1.protected"));assert!(capture(&store,Some(&"a".repeat(64))).is_err());assert!(!temp.path().join("missing").exists());}

#[test]fn transfer_giftcode_current_and_preset_paths_relocate_without_changing_archive_or_unknown_values(){
    let source=tempfile::tempdir().unwrap();let legacy=source.path().join("legacy");fs::create_dir(&legacy).unwrap();let original_path=legacy.join("giftcodes.txt");fs::write(&original_path,b"VALID_CODE\n").unwrap();
    let tasks=json!({"giftcode":{"codes":"","codes_file":original_path,"dry_run":false,"future":{"zero":0,"disabled":false,"null":null}}});let presets=json!({"gift-only":{"name":"原礼包预设","tasks":["giftcode"],"params":{"giftcode":{"codes":"INLINE","codes_file":" giftcodes.txt ","dry_run":true,"future":0}}}});
    fs::write(legacy.join("task_params.json"),serde_json::to_vec(&tasks).unwrap()).unwrap();fs::write(legacy.join("daily_presets.json"),serde_json::to_vec(&presets).unwrap()).unwrap();
    let store=Store::new(source.path().join("settings-v1.protected"));let saved=store.import_folder(None,&legacy).unwrap();let original=fs::read(&store.path).unwrap();let portable=capture(&store,saved.revision.as_deref()).unwrap();
    let target=tempfile::tempdir().unwrap();let new_legacy=target.path().join("legacy");fs::create_dir(&new_legacy).unwrap();for name in["task_params.json","daily_presets.json","giftcodes.txt"]{fs::copy(legacy.join(name),new_legacy.join(name)).unwrap();}
    let path=target.path().join("settings-v1.protected");install(&path,&new_legacy,&portable).unwrap();let raw=read(&path).unwrap().unwrap();let document=decode(Some(&raw)).unwrap();let expected=new_legacy.canonicalize().unwrap().join("giftcodes.txt");
    assert_eq!(document.params["giftcode"]["codes_file"],json!(expected));assert_eq!(document.params["giftcode"]["future"],tasks["giftcode"]["future"]);assert_eq!(document.params["giftcode"]["dry_run"],false);
    assert_eq!(document.presets["gift-only"].params["giftcode"]["codes_file"],json!(expected));assert_eq!(document.presets["gift-only"].params["giftcode"]["future"],0);assert_eq!(document.presets["gift-only"].params["giftcode"]["dry_run"],true);
    assert_eq!(document.archive["task_params.json"],tasks);assert_eq!(document.archive["daily_presets.json"],presets);assert_eq!(fs::read(store.path).unwrap(),original);
}
#[test]fn transfer_giftcode_foreign_custom_subdirectory_and_missing_files_refuse_before_target_write(){
    for codes in ["C:/outside/giftcodes.txt","sub/giftcodes.txt","custom-codes.txt","giftcodes.txt"]{
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("legacy");fs::create_dir(&source).unwrap();let mut document=default_document();document.legacy_source=Some(source.canonicalize().unwrap());document.params.get_mut("giftcode").unwrap()["codes_file"]=json!(codes);
        let portable=serde_json::to_vec(&document).unwrap();let target=temp.path().join("settings-v1.protected");let result=install(&target,&source,&portable);assert!(result.is_err(),"{codes}");assert!(!target.exists());
    }
}
#[test]fn transfer_giftcode_historical_windows_path_is_data_and_exact_top_level_leaf_only(){
    let source=Path::new(r"\\?\G:\old\legacy");assert_eq!(gift_leaf(r"G:\old\legacy\giftcodes.txt",Some(source),"原路径").unwrap(),"giftcodes.txt");assert_eq!(gift_leaf(r"g:/OLD/LEGACY/gift_codes.txt",Some(source),"原路径").unwrap(),"gift_codes.txt");
    for raw in[r"G:\old\foreign\giftcodes.txt",r"G:\old\legacy2\giftcodes.txt",r"G:\old\legacy\..\giftcodes.txt",r"G:\old\legacy\sub\giftcodes.txt"]{assert!(gift_leaf(raw,Some(source),"原路径").is_err());}
}
#[test]fn transfer_source_capture_rejects_real_settings_archive_drift_without_reprotecting_or_resetting(){
    let temp=tempfile::tempdir().unwrap();let legacy=temp.path().join("legacy");fs::create_dir(&legacy).unwrap();fs::write(legacy.join("task_params.json"),br#"{"stonedun":{"max_sweep":0}}"#).unwrap();let store=Store::new(temp.path().join("settings-v1.protected"));let saved=store.import_folder(None,&legacy).unwrap();let original=fs::read(&store.path).unwrap();fs::write(legacy.join("task_params.json"),br#"{"stonedun":{"max_sweep":1}}"#).unwrap();let changed=fs::read(legacy.join("task_params.json")).unwrap();assert!(capture(&store,saved.revision.as_deref()).is_err());assert_eq!(fs::read(store.path).unwrap(),original);assert_eq!(fs::read(legacy.join("task_params.json")).unwrap(),changed);
}
