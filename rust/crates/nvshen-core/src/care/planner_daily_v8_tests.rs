//! Full original protected Store and immutable new/legacy witness definitions, UNRUN.
use super::*;
fn account()->Summary{Summary{id:"full-v8-fixture".into(),account:"daily-v8-fixture".into(),channel:crate::login::Channel::Gjx,note:String::new(),enabled:true,has_password:true,
    primary_role:Some(crate::accounts::Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()})}}
const NOW:i64=1794196800;
fn fixture()->(tempfile::TempDir,crate::settings::Store,crate::settings::daily_complete::Original,Ledger,Summary,Value,String){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();std::fs::write(source.join("unattended.lock"),b"").unwrap();
    std::fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"actchain":{"claim_passes":false,"claim_festival":true,"opaque":{"empty":[],"zero":0,"flag":false}},"date":{"times":0},"tower":{"max_buy":0}})).unwrap()).unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);care["dispatch"]["enabled"]=json!(false);care["dispatch"]["idle_enabled"]=json!(false);
    for kind in ["gem","goldtouch","exploration"]{care[kind]["enabled"]=json!(false);}
    let saved=store.save_care(saved.revision.as_deref(),None,care.clone()).unwrap();let canonical=source.canonicalize().unwrap();let original=crate::settings::daily_complete::Original::capture(&store,saved.revision.as_deref(),Some(&canonical)).unwrap();
    let account=account();let identity=crate::spending::identity(&account.account,account.channel.id(),7,"ns_300").unwrap();let ledger=Ledger::from_value(json!({"schema":1,"enabled":true,"roles":{}})).unwrap();
    (root,store,original,ledger,account,care,identity)
}
#[test]
fn daily_v8_full_protected_original_keeps_hidden_pass_false_while_editor_projection_omits_it(){
    let(_root,store,original,_,_,_,_)=fixture();let snapshot=store.snapshot().unwrap();
    assert_eq!(snapshot.params["actchain"]["claim_passes"],false);assert_eq!(original.tasks()["actchain"]["claim_passes"],false);assert_eq!(original.tasks()["actchain"]["opaque"],json!({"empty":[],"zero":0,"flag":false}));
    original.current().unwrap();let saved=store.save_task(snapshot.revision.as_deref(),"actchain",json!({"do_gameplay":false})).unwrap();assert_ne!(saved.revision,snapshot.revision);assert!(original.current().is_err());
}
#[test]
fn daily_v8_new_version_keeps_original_complete_keys_and_uses_frozen_public_producers_without_test_bypass(){
    let(_root,_store,original,ledger,account,care,identity)=fixture();let before=ledger.value().clone();let plan=ledger.plan_native_complete_v8(&[account],&care,NOW,&original).unwrap().unwrap();assert_eq!(plan.kind(),"daily");
    let profile=plan.complete_profile_v8(&identity).unwrap();assert_eq!(profile.original(),original.tasks());assert!(!profile.tail().iter().any(|key|["orderact","battlepass"].contains(&key.as_str())));assert_eq!(profile.parameters()["date"]["times"],0);assert_eq!(profile.parameters()["tower"]["max_buy"],0);
    let native=plan.daily_native_keys315(&identity).unwrap();assert!(native.contains(&"sign".into()));assert!(native.contains(&"arena".into()));assert!(native.contains(&"guildboss".into()));assert!(native.contains(&"recruit".into()));for key in ["date","tower","stonedun","fastcombat"]{assert!(native.contains(&key.into()),"{key}");}assert!(!native.contains(&"goldtouch".into()));
    let raw=serde_json::to_value(plan.witness().unwrap()).unwrap();assert!(raw["selection202"]["native_complete_daily_v8"].is_object());assert!(raw["daily_v8"].is_object());let witness:Witness=serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(serde_json::to_value(&witness).unwrap(),raw);let replay=witness.replay202(&ledger).unwrap().unwrap();assert_eq!(replay.evidence(),plan.evidence());assert_eq!(replay.daily_native_keys315(&identity).unwrap(),native);assert_eq!(ledger.value(),&before);
}
#[test]
fn daily_v8_seven_legacy_witness_versions_keep_original_serialized_shape_and_exact_replay(){
    let(_root,_store,_original,ledger,account,care,_identity)=fixture();use super::super::native202::Selection202::*;
    for mode in [NativeRecruitMaintenanceV1,NativeArenaMaintenanceV2,NativeRecruitArenaMaintenanceV3,NativeGuildbossMaintenanceV4,NativeArenaGuildbossMaintenanceV5,NativeRecruitGuildbossMaintenanceV6,NativeRecruitArenaGuildbossMaintenanceV7]{
        let witness=Witness{accounts:vec![account.clone()],settings:care.clone(),at:NOW,selection202:Some(mode),daily_v8:None};let raw=serde_json::to_value(&witness).unwrap();assert!(raw.get("daily_v8").is_none());assert!(raw["selection202"].is_string());
        let parsed:Witness=serde_json::from_value(raw.clone()).unwrap();assert_eq!(serde_json::to_value(&parsed).unwrap(),raw);let first=witness.replay202(&ledger).unwrap();let second=parsed.replay202(&ledger).unwrap();assert_eq!(first.as_ref().map(Plan::evidence),second.as_ref().map(Plan::evidence));
    }
}
#[test]
fn daily_v8_missing_input_invalid_coverage_and_copied_input_on_legacy_mode_cannot_be_replayed(){
    let(_root,_store,original,ledger,account,care,_identity)=fixture();let plan=ledger.plan_native_complete_v8(&[account],&care,NOW,&original).unwrap().unwrap();let raw=serde_json::to_value(plan.witness().unwrap()).unwrap();
    for case in ["missing","version","gold","unknown-bit","legacy"]{let mut changed=raw.clone();match case{
        "missing"=>{changed.as_object_mut().unwrap().remove("daily_v8");},"version"=>changed["daily_v8"]["schema"]=json!(2),
        "gold"=>{let bits=changed["selection202"]["native_complete_daily_v8"]["coverage"]["bits"].as_u64().unwrap();changed["selection202"]["native_complete_daily_v8"]["coverage"]["bits"]=json!(bits|(1<<8));},
        "unknown-bit"=>changed["selection202"]["native_complete_daily_v8"]["coverage"]["bits"]=json!(1u32<<31),
        _=>changed["selection202"]=json!("native_arena_maintenance_v2"),
    }let parsed=serde_json::from_value::<Witness>(changed);assert!(parsed.map_or(true,|witness|witness.replay202(&ledger).is_err()),"{case}");}
}
#[test]
fn daily_v8_original_finalization_fence_is_recomputed_from_same_before_ledger_not_adopted_from_changed_witness(){
    let(_root,_store,original,ledger,account,care,identity)=fixture();let mut state=ledger.value().clone();state["roles"][&identity]=json!({"daily_finalization_blocked":true});let before=Ledger::from_value(state).unwrap();
    let plan=before.plan_native_complete_v8(&[account],&care,NOW,&original).unwrap().unwrap();assert!(plan.complete_profile_v8(&identity).unwrap().finalization_blocked());let raw=serde_json::to_value(plan.witness().unwrap()).unwrap();
    let mut changed=raw.clone();changed["daily_v8"]["finalization_fences"][&identity]=json!(false);let witness:Witness=serde_json::from_value(changed).unwrap();assert!(witness.replay202(&before).is_err());
    let witness:Witness=serde_json::from_value(raw).unwrap();assert!(witness.replay202(&before).unwrap().unwrap().complete_profile_v8(&identity).unwrap().finalization_blocked());
}
#[test]
fn daily_v8_historical_blocked_tasks_remain_distinct_from_automatic_exclusions_and_cannot_be_removed_from_replay(){
    let(_root,_store,original,ledger,account,care,identity)=fixture();let mut state=ledger.value().clone();state["roles"][&identity]=json!({"daily_blocked":{"battlepass":"old pending remains","donate":"explicit prior refusal"}});let before=Ledger::from_value(state).unwrap();
    let plan=before.plan_native_complete_v8(&[account],&care,NOW,&original).unwrap().unwrap();let profile=plan.complete_profile_v8(&identity).unwrap();
    assert_eq!(profile.historical_exclusions().get("battlepass").map(String::as_str),Some("old pending remains"));assert_eq!(profile.historical_exclusions().get("donate").map(String::as_str),Some("explicit prior refusal"));
    assert!(!profile.historical_exclusions().contains_key("goldtouch"));assert!(!profile.keys().iter().any(|key|key=="donate"));
    let mut changed=serde_json::to_value(plan.witness().unwrap()).unwrap();changed["daily_v8"]["blocked_fences"][&identity].as_object_mut().unwrap().remove("donate");
    let witness:Witness=serde_json::from_value(changed).unwrap();assert!(witness.replay202(&before).is_err());
}
