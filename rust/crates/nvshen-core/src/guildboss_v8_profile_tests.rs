//! Additive schema 2 DAILY derivation. Old schema 1 assertions remain untouched.
use super::*;
#[test]
fn guildboss_v8_preserves_saved_preview_and_zero_purchase_while_legacy_daily_keeps_its_original_recipe(){
    let original=json!({"want":0,"buy_limit":0,"dry_run":true,"future":{"flag":false,"zero":0,"empty":[]}});let frozen=original.clone();
    let v8=Options::complete_daily(&original).unwrap();assert_eq!(v8.want,3);assert_eq!(v8.buy_limit,0);assert!(v8.dry);assert!(!Options::daily(&original).unwrap().dry);assert_eq!(original,frozen);
    assert_eq!(Options::replay(&original,Some(&json!({"schema":2,"task":"guildboss","mode":"DAILY_V8"}))).unwrap(),v8);
    assert_eq!(Options::replay(&original,Some(&json!({"schema":1,"task":"guildboss","mode":"DAILY"}))).unwrap(),Options::daily(&original).unwrap());
}
#[test]
fn guildboss_v8_exact_python_overlay_caps_only_purchase_and_retains_invalid_boolean_rejection(){
    for cap in [0u64,1,2,99,u64::MAX]{let value=json!({"want":"overridden","buy_limit":cap,"dry_run":false});let parsed=Options::complete_daily(&value).unwrap();assert_eq!(parsed.want,3);assert_eq!(parsed.buy_limit,cap.min(1)as u32);assert!(!parsed.dry);}
    for value in [json!({"buy_limit":false}),json!({"buy_limit":-1}),json!({"dry_run":0}),json!({"dry_run":"false"}),json!([])]{assert!(Options::complete_daily(&value).is_err());}
    for recipe in [json!({"schema":2,"task":"guildboss","mode":"DAILY"}),json!({"schema":1,"task":"guildboss","mode":"DAILY_V8"}),json!({"schema":2,"task":"guildboss","mode":"DAILY_V8","grantsReplay":true})]{assert!(Options::replay(&json!({}),Some(&recipe)).is_err());}
}
