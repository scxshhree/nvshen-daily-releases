use super::*;

fn binding()->RoleBinding{RoleBinding::new("dispatch-v8-plan","gjx",7,"ns_300").unwrap()}
fn provenance()->Provenance{Provenance::new("a".repeat(64),"b".repeat(64),BTreeMap::from([
    ("task_params.json".into(),Some("c".repeat(64))),
    ("unattended_settings.json".into(),Some("d".repeat(64))),
]),binding()).unwrap()}
fn profile(params:&Value,care:&Value,retry:&[&str])->Profile{
    let retry=retry.iter().map(|key|(*key).into()).collect::<Vec<String>>();
    Profile::caretaker(params,&crate::care::for_identity(care,binding().identity()).unwrap(),&[],Some(&retry),false).unwrap()
}
fn capture(params:&Value,care:&Value)->Plan{
    Plan::capture_complete_daily_v8(params.get("dispatch"),params.get("dispatch"),care,
        provenance(),&profile(params,care,&["dispatch","hangji"]),false).unwrap()
}
#[test]
fn complete_daily_dispatch_keeps_original_role_spending_but_uses_python_default_maintenance_options(){
    let mut care=crate::care::defaults();care["dispatch"]["max_orders"]=json!(1);
    care["dispatch"]["max_refresh"]=json!(2);care["dispatch"]["idle_headroom"]=json!(4321);
    let params=json!({"dispatch":{"max_orders":7,"refresh_max":8,"dry_run":true,
        "pick_mode":"ignored-by-maintenance","want_ids":[],"opaque":[false,0,null]}});
    let plan=capture(&params,&care);
    assert_eq!(plan.entry(),Entry::CompleteDailyV8);assert_eq!(plan.mode(),Mode::Maintenance);
    assert_eq!(plan.remaining().assignments(),100);assert_eq!(plan.remaining().refreshes(),1000);
    assert_eq!(plan.care().idle_headroom,2000);
    assert_eq!(plan.complete_daily_profile_v8().unwrap().step_parameters("dispatch").unwrap()["idle_headroom"],4321);
    assert_eq!(plan.resolved_profile()["dispatch"],care["dispatch"]);
    assert_eq!(plan.spending().reserve,care["spending"]["reserve"].as_u64().unwrap()as u32);
    assert_eq!(plan.original_row(),params.get("dispatch"));assert!(!plan.options().dry);
    assert!(!plan.paid_refresh_allowed());assert_eq!(plan.remaining().gold(),None);
    assert!(plan.phases().maintenance_idle&&plan.phases().claim&&plan.phases().assign);
    assert_eq!(plan.evidence()["entry"],"CompleteDailyV8");
    assert!(plan.evidence().get("caretakerReservation").is_none());
}
#[test]
fn complete_daily_dispatch_zero_saved_limits_preserve_idle_phase_and_source_row(){
    let care=crate::care::defaults();
    let params=json!({"dispatch":{"max_orders":0,"refresh_max":0,"claim_first":false,"unlimited":false,"diamond_refresh":false}});
    let plan=capture(&params,&care);
    assert_eq!(plan.remaining().assignments(),0);assert_eq!(plan.remaining().refreshes(),0);
    assert!(!plan.phases().claim&&!plan.phases().assign&&!plan.phases().refresh);
    assert!(plan.phases().maintenance_idle);assert_eq!(plan.remaining().gold(),None);
    assert_eq!(plan.original_row(),params.get("dispatch"));
}
#[test]
fn complete_daily_dispatch_rejects_generic_entry_and_tampered_or_foreign_profile(){
    let care=crate::care::defaults();let params=json!({"dispatch":{"max_orders":3}});
    assert!(Plan::capture(params.get("dispatch"),&care,provenance(),Entry::CompleteDailyV8,None).is_err());
    let good=profile(&params,&care,&["dispatch","hangji"]);
    let mut encoded=serde_json::to_value(&good).unwrap();encoded["params"]["dispatch"]["options"]["max_orders"]=json!(1);
    let tampered:Profile=serde_json::from_value(encoded).unwrap();
    assert!(Plan::capture_complete_daily_v8(params.get("dispatch"),params.get("dispatch"),&care,provenance(),&tampered,false).is_err());
    let mut foreign=care.clone();foreign["dispatch"]["idle_headroom"]=json!(8765);
    assert!(Plan::capture_complete_daily_v8(params.get("dispatch"),params.get("dispatch"),&foreign,provenance(),&good,false).is_err());
    let hidden=profile(&params,&care,&["hangji"]);
    assert!(Plan::capture_complete_daily_v8(params.get("dispatch"),params.get("dispatch"),&care,provenance(),&hidden,false).is_err());
}
#[test]
fn complete_daily_dispatch_distinguishes_saved_edits_from_imported_source_and_absence(){
    let care=crate::care::defaults();let source=json!({"max_orders":2});
    let protected=json!({"max_orders":0,"refresh_max":0,"opaque":[false,0,[]]});
    let params=json!({"dispatch":protected});let derived=profile(&params,&care,&["dispatch"]);
    assert!(Plan::capture_complete_daily_v8(Some(&source),params.get("dispatch"),&care,provenance(),&derived,false).is_err());
    let saved=Plan::capture_complete_daily_v8(Some(&source),params.get("dispatch"),&care,provenance(),&derived,true).unwrap();
    assert_eq!(saved.original_row(),Some(&source));assert_eq!(saved.remaining().assignments(),0);
    let absent=Plan::capture_complete_daily_v8(None,params.get("dispatch"),&care,provenance(),&derived,false).unwrap();
    assert!(absent.original_row().is_none());assert_ne!(saved.remaining().binding,absent.remaining().binding);
    let mut other=params.clone();other["dispatch"]["max_orders"]=json!(9);
    assert!(Plan::capture_complete_daily_v8(None,other.get("dispatch"),&care,provenance(),&derived,false).is_err());
}
#[test]
fn complete_daily_dispatch_emits_no_caretaker_reservation_and_binds_its_distinct_remaining(){
    let mut care=crate::care::defaults();care["dispatch"]["idle_enabled"]=json!(true);let params=json!({"dispatch":{"max_orders":1}});
    let complete=capture(&params,&care);
    let manual=Plan::capture(params.get("dispatch"),&care,provenance(),Entry::Manual,None).unwrap();
    assert!(!complete.owns_remaining(&manual.remaining()));assert!(!manual.owns_remaining(&complete.remaining()));
    assert_eq!(complete.complete_daily_profile_v8().unwrap().keys(),&["dispatch".to_owned(),"hangji".to_owned()]);
    assert!(complete.caretaker.is_none());assert_eq!(complete.evidence()["daily"],Value::Null);
}

#[test]
fn complete_daily_idle_terminal_replay_rejects_lost_original_rewards_and_malformed_ack(){
    let before=json!({"pool":{"hook_time":600,"list":[{"bid":7,"num":100}]},"expectedRewards":{"7":100}});
    let after=json!({"before":before,"preflight":{"pool":{"hook_time":601,"list":[{"bid":7,"num":100}]},"expectedRewards":{"7":100}},"ack":{"code":1,"msg":""},"after":{"hook_time":0,"list":[]},"elapsedSeconds":1.0,"poolResetConfirmed":true});
    assert!(crate::free_rewards::validate_idle_terminal_raw(&before,&after).is_ok());
    let mut missing=after.clone();missing["preflight"]["pool"]["list"]=json!([]);missing["preflight"]["expectedRewards"]=json!({});assert!(crate::free_rewards::validate_idle_terminal_raw(&before,&missing).is_err());
    let mut regressed=after.clone();regressed["preflight"]["pool"]["list"][0]["num"]=json!(99);regressed["preflight"]["expectedRewards"]=json!({"7":99});assert!(crate::free_rewards::validate_idle_terminal_raw(&before,&regressed).is_err());
    let mut changed=after.clone();changed["preflight"]["expectedRewards"]=json!({"7":101});assert!(crate::free_rewards::validate_idle_terminal_raw(&before,&changed).is_err());
    let mut malformed=after.clone();malformed["ack"]["msg"]=json!(1);assert!(crate::free_rewards::validate_idle_terminal_raw(&before,&malformed).is_err());
}
