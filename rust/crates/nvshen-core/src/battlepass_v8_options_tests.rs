//! Original defaults/hidden values/recipe compatibility only; UNCOMPILED/UNRUN.
use super::*;
#[test]
fn battlepass_v8_precise_caretaker_defaults_keep_zero_false_empty_and_hidden_row_without_saving(){
    let original=json!({"claim":false,"dry_run":true,"max_claim":0,"unlock_profitable":false,"allow_meme_resources":false,"max_unlock_cost":0,"meme_only":true,"future":{"zero":0,"flag":false,"empty":[]}});let before=original.clone();let effective=Options::complete_daily_row(Some(&original)).unwrap();let daily=Options::complete_daily(Some(&original)).unwrap();
    assert_eq!(effective,original);assert_eq!(original,before);assert!(!daily.claim);assert!(daily.dry_run);assert_eq!(daily.max_claim,0);assert!(!daily.unlock_profitable);assert!(!daily.allow_meme_resources);assert_eq!(daily.max_unlock_cost,0);assert!(daily.meme_only);assert!(Options::parse(Some(&original)).is_err());
    let defaults=Options::complete_daily(None).unwrap();assert!(defaults.claim&&defaults.unlock_profitable&&defaults.allow_meme_resources);assert_eq!(defaults.max_claim,20);assert_eq!(defaults.max_unlock_cost,200);assert!(!defaults.dry_run&&!defaults.meme_only);
}
#[test]
fn battlepass_v8_changes_only_original_cap_and_missing_defaults_while_old_receipts_keep_manual_meaning(){
    let original=json!({"claim":true,"dry_run":false,"max_claim":50,"unlock_profitable":false,"allow_meme_resources":false,"max_unlock_cost":10});
    let daily=Options::complete_daily(Some(&original)).unwrap();assert_eq!(daily.max_claim,20);assert!(!daily.unlock_profitable&&!daily.allow_meme_resources);assert_eq!(daily.max_unlock_cost,10);
    let old=Options::replay_original_settings(&json!({"row":original})).unwrap();assert_eq!(old.max_claim,50);
    let saved=json!({"row":original,"executionProfile":{"schema":1,"task":"battlepass","mode":"DAILY_V8"}});assert_eq!(Options::replay_original_settings(&saved).unwrap(),daily);
    for field in ["schema","task","mode","extra"]{let mut changed=saved.clone();changed["executionProfile"][field]=json!("changed");assert!(Options::replay_original_settings(&changed).is_err());}
    for raw in [json!({"max_claim":51}),json!({"max_claim":-1}),json!({"claim":0}),json!({"dry_run":0}),json!({"max_unlock_cost":10001}),json!({"meme_only":"false"})]{assert!(Options::complete_daily(Some(&raw)).is_err());}
}

#[test]
fn battlepass_original_extension_metadata_is_ignored_only_after_retaining_the_full_row(){
    let raw=json!({"claim":true,"dry_run":false,"max_claim":37,"unlock_profitable":false,"allow_meme_resources":false,"max_unlock_cost":0,"future":{"false":false,"zero":0,"empty":[]}});
    assert!(Options::parse(Some(&raw)).is_err());let manual=Options::original_known(Some(&raw)).unwrap();assert_eq!(manual.max_claim,37);assert!(!manual.unlock_profitable&&!manual.allow_meme_resources);assert_eq!(manual.max_unlock_cost,0);
    assert_eq!(Options::replay_original_settings(&json!({"row":raw})).unwrap(),manual);assert_eq!(raw["future"]["empty"],json!([]));
    let mut bad=raw;bad["claim"]=json!(0);assert!(Options::original_known(Some(&bad)).is_err());
}
