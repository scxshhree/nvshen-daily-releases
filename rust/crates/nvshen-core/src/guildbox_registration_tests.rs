//! No activation or runtime claims in this module. Definitions UNCOMPILED/UNRUN.
use serde_json::json;
#[test]
fn guildbox_full_dormant_entry_preserves_registered_defaults_and_cannot_use_generic_reward_factory() {
    assert!(crate::tasks::ENABLED.contains(&"guildbox"));assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    let row=crate::tasks().unwrap().into_iter().find(|r|r.key=="guildbox").unwrap();assert!(!row.selected_by_default);
    let options=crate::guildbox::Options::parse(None).unwrap();assert!(options.claim_war&&options.claim_voyage);assert!(!options.add_buff&&!options.buy_count&&!options.dry);
    for value in [json!({}),json!({"add_buff":true,"buy_count":true})] {assert!(crate::tasks::RewardOptions::from_saved("guildbox",&value).is_err());}
    assert!(!crate::receipts::TASKS.contains(&"guildbox"));
}
#[cfg(windows)]
#[test]
fn guildbox_original_store_save_merges_false_zero_empty_and_unknown_rows_without_source_rewrite() {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
    let row=json!({"claim_war":false,"claim_voyage":false,"add_buff":false,"buy_count":false,"dry_run":false,"future":{"false":false,"zero":0,"empty":[]}});
    let raw=serde_json::to_vec(&json!({"guildbox":row})).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let imported=store.import_folder(None,&source).unwrap();
    let saved=store.save_task(imported.revision.as_deref(),"guildbox",json!({"claim_war":true})).unwrap();
    let source=source.canonicalize().unwrap();let original=crate::settings::guildbox::Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    assert_eq!(original.options()["claim_war"],true);assert_eq!(original.options()["claim_voyage"],false);assert_eq!(original.options()["future"],row["future"]);
    original.current().unwrap();assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);
    let reopened=crate::settings::Store::new(root.path().join("settings.protected"));let snapshot=reopened.snapshot().unwrap();assert_eq!(snapshot.revision,saved.revision);
    assert!(reopened.save_task(imported.revision.as_deref(),"guildbox",json!({"claim_war":false})).is_err());
}

#[test]
fn guildbox_public_exact_order_preserves_every_prior_key_and_only_typed_saved_authority() {
 const ORIGINAL:&[&str]=&["resources","sign","mail","dailygift","online","goldtouch","mainquest","feat","7day","yueka","actbox","fund","vipgift","gapscan","bag","friendenergy","dramabox","hallows","shops","hangji","lucky","eliteclaim","actdaily","actchest","7goal","7goallev","vediolike","pvp","homepet","ts","festival","orderact","giftcode","donate","tower","equipmake","dailytask","date","fastcombat","battlepass","dispatch","stonedun","arena","usegift","guildboss"];
 assert_eq!(&crate::tasks::ENABLED[..45],ORIGINAL);assert_eq!(crate::tasks::ENABLED[45],"guildbox");assert_eq!(crate::tasks::ENABLED.len(),97);
 #[cfg(windows)]
 assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["guildbox".into()]));
 for key in ["guildwar","guildrace"] {assert!(crate::plan(&["guildbox".into(),key.into()]).unwrap().runnable);}
 assert!(crate::plan(&["resources".into(),"guildbox".into(),"guildboss".into()]).unwrap().runnable);assert!(crate::plan(&["guildbox".into(),"guildbox".into()]).is_err());
 assert!(crate::tasks::RewardOptions::from_saved("guildbox",&serde_json::json!({})).is_err());assert!(!crate::receipts::TASKS.contains(&"guildbox"));
}
