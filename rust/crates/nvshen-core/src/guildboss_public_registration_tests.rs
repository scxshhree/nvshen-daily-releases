use super::*;
#[test]
fn guildboss_public_exact_key_and_separate_manual_race_keep_original_native_services() {
    assert!(tasks::ENABLED.contains(&"guildboss"));
    assert!(plan(&["guildboss".into()]).unwrap().runnable);
    assert!(
        plan(&["resources".into(), "guildboss".into()])
            .unwrap()
            .runnable
    );
    assert!(plan(&["guildrace".into()]).unwrap().runnable);
    assert!(
        plan(&["guildboss".into(), "guildrace".into()])
            .unwrap()
            .runnable
    );
    assert!(tasks::RewardOptions::from_saved("guildboss", &serde_json::json!({})).is_err());
}
#[test]
fn guildboss_public_contract_keeps_original_fields_and_explicit_zero_preview_without_rewriting() {
    let value: serde_json::Value = serde_json::from_str(crate::settings::CONTRACT).unwrap();
    let fields = value["params"]["guildboss"]["fields"].as_array().unwrap();
    assert_eq!(
        fields
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "want",
            "dry_run",
            "buy_limit",
            "times",
            "formation_type",
            "race_sweep"
        ]
    );
    let original = serde_json::json!({"want":0,"dry_run":false,"buy_limit":0,"times":6,"formation_type":30,"race_sweep":true});
    let copy = original.clone();
    let options = crate::guildboss::Options::parse(&original).unwrap();
    assert!(options.non_consuming());
    assert_eq!(original, copy);
}


#[test]
fn guildboss_public45_preserves_original44_order_original_defaults_and_typed_only_authority() {
    const ORIGINAL44:&[&str]=&["resources","sign","mail","dailygift","online","goldtouch","mainquest","feat","7day","yueka","actbox","fund","vipgift","gapscan","bag","friendenergy","dramabox","hallows","shops","hangji","lucky","eliteclaim","actdaily","actchest","7goal","7goallev","vediolike","pvp","homepet","ts","festival","orderact","giftcode","donate","tower","equipmake","dailytask","date","fastcombat","battlepass","dispatch","stonedun","arena","usegift"];
    assert_eq!(&tasks::ENABLED[..44],ORIGINAL44);assert_eq!(tasks::ENABLED[42],"arena");assert_eq!(tasks::ENABLED[43],"usegift");
    assert_eq!(tasks::ENABLED[44],"guildboss");assert_eq!(tasks::ENABLED.len(),97);assert_eq!(status().unwrap().executable_tasks,97);
    for key in ["guildrace"] {assert!(tasks::ENABLED.contains(&key));assert!(plan(&["guildboss".into(),key.into()]).unwrap().runnable);}
    assert!(!tasks::recruit_entry180_fixture::admitted(&["guildboss".into()]));
    assert!(plan(&["guildboss".into(),"usegift".into()]).unwrap().runnable);
    let original=crate::guildboss::Options::parse(&serde_json::json!({})).unwrap();assert_eq!(original.want,3);assert_eq!(original.buy_limit,1);assert!(!original.dry);
    let task=tasks().unwrap().into_iter().find(|task|task.key=="guildboss").unwrap();assert!(task.selected_by_default);
    for params in [serde_json::json!({}),serde_json::json!({"want":1,"dry_run":false,"buy_limit":0})] {assert!(tasks::RewardOptions::from_saved("guildboss",&params).is_err());}
}
#[cfg(windows)]
#[test]
fn guildboss_public45_real_store_revision_edit_preserves_explicit_zero_false_and_hidden_historical_fields() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let original=serde_json::json!({"guildboss":{"want":0,"dry_run":false,"buy_limit":0,"times":6,"formation_type":30,"race_sweep":false,"future":{"empty":[],"zero":0,"flag":false}}});
    std::fs::write(source.join("task_params.json"),serde_json::to_vec(&original).unwrap()).unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let first=store.import_folder(None,&source).unwrap();
    let saved=store.save_task(first.revision.as_deref(),"guildboss",serde_json::json!({"want":0,"dry_run":false,"buy_limit":0,"times":6,"formation_type":0,"race_sweep":false})).unwrap();
    assert_ne!(saved.revision,first.revision);assert_eq!(saved.params["guildboss"]["want"],0);assert_eq!(saved.params["guildboss"]["dry_run"],false);assert_eq!(saved.params["guildboss"]["buy_limit"],0);
    let reopened=crate::settings::Store::new(root.path().join("settings.protected"));let snapshot=reopened.snapshot().unwrap();
    let canonical=source.canonicalize().unwrap();let captured=crate::settings::guildboss::Original::capture(&reopened,snapshot.revision.as_deref(),Some(&canonical)).unwrap();
    let mut expected=original["guildboss"].clone();expected["formation_type"]=serde_json::json!(0);assert_eq!(captured.options(),&expected);
    let native=crate::guildboss::Options::parse(captured.options()).unwrap();assert!(native.non_consuming());assert_eq!(native.want,0);assert_eq!(native.buy_limit,0);assert!(!native.dry);
    assert!(!source.join("diamond_spending.sqlite3").exists());
}
