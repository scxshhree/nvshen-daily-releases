//! Public helper retains its original typed saved-account producer.
use serde_json::{json,Value};
#[test]
fn helper_public_catalog_keeps_original_default_editor_and_never_uses_generic_reward_permission() {
    assert!(crate::tasks::ENABLED.contains(&"helper"));assert!(crate::plan(&["helper".into()]).unwrap().runnable);
    assert!(!crate::receipts::TASKS.contains(&"helper"));assert!(crate::tasks::RewardOptions::from_saved("helper",&json!({})).is_err());
    let rows=crate::tasks().unwrap();let row=rows.iter().find(|row|row.key=="helper").unwrap();assert_eq!(row.name,"小助手");assert!(row.selected_by_default);
    let contract:Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let raw=Value::Object(contract["params"]["helper"]["fields"].as_array().unwrap().iter().map(|field|(field["name"].as_str().unwrap().into(),field["default"].clone())).collect());
    let options=crate::helper::Options::parse(Some(&raw)).unwrap();assert_eq!(options.value("dj_2"),Some(0));assert_eq!(options.value("dj_3"),Some(0));assert_eq!(options.value("guild_dun_sweep"),Some(0));assert!(options.writes());
    assert!(!crate::daily_complete::profile::KEYS.contains(&"helper"));assert!(!crate::daily_complete::BRIDGED_PRODUCERS.contains(&"helper"));
}
#[test]
fn helper_settings_roundtrip_retains_raw_unknown_zero_false_and_source_business_bytes() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let saved=json!({"helper":{"dj_1":false,"tower_sweep":0,"future":{"raw":[],"keep":false}},"future-task":{"a":1}});
    std::fs::write(source.join("task_params.json"),serde_json::to_vec(&saved).unwrap()).unwrap();let old=std::fs::read(source.join("task_params.json")).unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let first=store.import_folder(None,&source).unwrap();let source=source.canonicalize().unwrap();
    let original=crate::settings::helper::Original::capture(&store,first.revision.as_deref(),Some(&source)).unwrap();assert_eq!(original.options(),&saved["helper"]);
    let updated=store.save_task(first.revision.as_deref(),"helper",json!({"dj_1":true})).unwrap();
    assert_eq!(updated.params["helper"]["tower_sweep"],0);let changed=crate::settings::helper::Original::capture(&store,updated.revision.as_deref(),Some(&source)).unwrap();assert_eq!(changed.options()["future"],saved["helper"]["future"]);assert!(original.current().is_err());
    let reopened=crate::settings::Store::new(root.path().join("settings.protected"));let latest=reopened.snapshot().unwrap();assert_eq!(latest.params["helper"],updated.params["helper"]);assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),old);
    let retained=crate::settings::helper::Original::capture(&reopened,latest.revision.as_deref(),Some(&source)).unwrap();assert_eq!(retained.options()["future"],saved["helper"]["future"]);
}
#[test]
fn helper_mutation_settings_lease_rechecks_real_source_switch_and_same_bytes_replacement() {
    let root=tempfile::tempdir().unwrap();let a=root.path().join("a");let b=root.path().join("b");
    for folder in [&a,&b] {std::fs::create_dir(folder).unwrap();std::fs::write(folder.join("task_params.json"),b"{\"helper\":{\"dj_1\":true}}").unwrap();}
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&a).unwrap();let a=a.canonicalize().unwrap();
    let original=crate::settings::helper::Original::capture(&store,saved.revision.as_deref(),Some(&a)).unwrap();let lease=original.mutation_lease().unwrap();
    assert!(store.import_folder(saved.revision.as_deref(),&b).is_err());assert!(!a.join("diamond_spending.sqlite3").exists());lease.current().unwrap();drop(lease);
    let path=a.join("task_params.json");let bytes=std::fs::read(&path).unwrap();let temporary=a.join("same-bytes.tmp");std::fs::write(&temporary,bytes).unwrap();std::fs::rename(&path,a.join("original-task-params-retained.json")).unwrap();std::fs::rename(temporary,&path).unwrap();assert!(original.current().is_err());
}
#[test]
fn helper_original_partial_saved_editor_displays_omissions_off_and_roundtrip_does_not_enable_new_actions() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();std::fs::write(source.join("task_params.json"),b"{\"helper\":{\"dj_2\":1,\"future\":{\"keep\":true}}}").unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let row=saved.params["helper"].clone();
    assert_eq!(row["dj_2"],true);for key in ["dj_1","fp_switch","guild_donate","egg_switch"]{assert_eq!(row[key],false);}for key in ["tower_sweep","guild_dun_sweep","dungeon_sweep_1"]{assert_eq!(row[key],0);}
    let next=store.save_task(saved.revision.as_deref(),"helper",row).unwrap();let canonical=source.canonicalize().unwrap();let original=crate::settings::helper::Original::capture(&store,next.revision.as_deref(),Some(&canonical)).unwrap();
    assert_eq!(original.options()["future"],json!({"keep":true}));let options=crate::helper::Options::parse(Some(original.options())).unwrap();assert_eq!(options.selected_paid_point_tiers(),vec![2]);assert_eq!(options.request_body()["args"].as_array().unwrap().iter().filter(|row|row["val"]!=0).count(),1);
}
#[test]
fn helper_selected_original_legacy_domain_unknowns_block_related_combination_without_broad_unrelated_role_replay() {
    let root=tempfile::tempdir().unwrap();let identity=crate::spending::identity("fixture","gjx",7,"ns_300").unwrap();
    let source=root.path().join("source");std::fs::create_dir(&source).unwrap();std::fs::write(source.join("task_params.json"),b"{}").unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let source=source.canonicalize().unwrap();
    let original=crate::settings::helper::Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    for (task,key) in [("goldtouch","dj_1"),("tower","tower_sweep"),("guildboss","guild_dun_sweep"),("donate","guild_donate"),("stonedun","dungeon_sweep_1"),("friendenergy","fp_switch")] {
        let state=json!({"schema":1,"enabled":false,"roles":{(identity.clone()):{"daily_state":"done","daily_blocked":{(task):"unknown"}}}});
        std::fs::write(source.join("unattended.json"),serde_json::to_vec(&state).unwrap()).unwrap();let raw=std::fs::read(source.join("unattended.json")).unwrap();
        let options=crate::helper::Options::parse(Some(&json!({key:1}))).unwrap();assert!(crate::legacy_admission::helper::HelperGuard::capture(&original,&identity,&options).is_err());
        let other=crate::helper::Options::parse(Some(&if task=="goldtouch"{json!({"tower_sweep":1})}else{json!({"dj_1":1})})).unwrap();let retained=crate::legacy_admission::helper::HelperGuard::capture(&original,&identity,&other).unwrap();retained.current(&identity).unwrap();
        assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),raw);assert!(!source.join("diamond_spending.sqlite3").exists());drop(retained);
    }
}
#[test]
fn helper_h2_actual_store_null_import_explicit_partial_edit_reopen_preserves_defaults_source_and_other_raw_fields() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let old=json!({"helper":null,"unknown":{"keep":true,"zero":0,"empty":[]},"goldtouch":{"dry_run":false,"free":false}});
    let raw=serde_json::to_vec(&old).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();let settings_path=root.path().join("settings.protected");
    let store=crate::settings::Store::new(settings_path.clone());let saved=store.import_folder(None,&source).unwrap();let canonical=source.canonicalize().unwrap();
    let original=crate::settings::helper::Original::capture(&store,saved.revision.as_deref(),Some(&canonical)).unwrap();assert_eq!(original.options(),&Value::Null);
    assert_eq!(saved.params["helper"]["dj_1"],true);assert_eq!(saved.params["helper"]["dj_2"],false);
    let before=std::fs::read(&settings_path).unwrap();let reopened=crate::settings::Store::new(settings_path.clone());reopened.snapshot().unwrap();assert_eq!(std::fs::read(&settings_path).unwrap(),before);
    let edited=reopened.save_task(saved.revision.as_deref(),"helper",json!({"dj_2":true})).unwrap();
    let again=crate::settings::Store::new(settings_path.clone());let latest=again.snapshot().unwrap();assert_eq!(latest.revision,edited.revision);assert_eq!(latest.params["helper"]["dj_1"],true);assert_eq!(latest.params["helper"]["dj_2"],true);assert_eq!(latest.params["helper"]["guild_dun_sweep"],0);
    let retained=crate::settings::helper::Original::capture(&again,latest.revision.as_deref(),Some(&canonical)).unwrap();let options=crate::helper::Options::parse(Some(retained.options())).unwrap();assert_eq!(options.selected_paid_point_tiers(),vec![2]);assert_eq!(options.value("fp_switch"),Some(1));
    let protected=std::fs::read_to_string(&settings_path).unwrap();let plain=crate::credentials::unprotect(&protected).unwrap();let document:Value=serde_json::from_slice(&plain).unwrap();
    assert_eq!(document["params"]["unknown"],old["unknown"]);assert_eq!(document["params"]["goldtouch"],old["goldtouch"]);assert_eq!(document["archive"]["task_params.json"]["helper"],Value::Null);assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);
}
#[test]
fn helper_h2_illegal_saved_array_string_boolean_edits_fail_without_rewriting_any_original_bytes() {
    for invalid in [json!([]),json!("invalid"),json!(false)] {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();let raw=serde_json::to_vec(&json!({"helper":invalid,"outside":{"retain":true}})).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();
        let path=root.path().join("settings.protected");let store=crate::settings::Store::new(path.clone());let saved=store.import_folder(None,&source).unwrap();let protected=std::fs::read(&path).unwrap();assert!(store.save_task(saved.revision.as_deref(),"helper",json!({"dj_2":true})).is_err());assert_eq!(std::fs::read(path).unwrap(),protected);assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);
    }
}
