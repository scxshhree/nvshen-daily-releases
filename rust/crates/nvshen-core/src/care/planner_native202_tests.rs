use super::*;
#[cfg(windows)]
#[path="planner_guildboss_tests.rs"]
mod guildboss;

fn unsupported202()->(Ledger,Summary,Value,String) {
    let account=account();
    let identity=crate::spending::identity(&account.account,account.channel.id(),1,"fixture_1").unwrap();
    let mut care=crate::care::defaults();
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    care["dispatch"]["enabled"]=json!(true);care["dispatch"]["idle_enabled"]=json!(false);
    for kind in ["gem","goldtouch","exploration"] {care[kind]["enabled"]=json!(false);}
    let day=Moment::from_server(NOW).unwrap().day;
    let mut value=json!({"schema":1,"enabled":true,"roles":{}});
    value["roles"][&identity]=json!({
        "daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["sign"],
        "daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{},"maintenance_state":"done","next_at":NOW-1});
    let ledger=Ledger::from_value(value).unwrap();
    (ledger,account,care,identity)
}

#[test]
fn recruit202_native_selection_preserves_due_unsupported_daily_retry_and_selects_original_maintenance() {
    let (ledger,account,care,identity)=unsupported202();let before=ledger.value().clone();
    let ordinary=ledger.plan(std::slice::from_ref(&account),&care,NOW).unwrap().unwrap();
    assert_eq!(ordinary.kind(),"daily");
    let native=ledger.plan_native202(std::slice::from_ref(&account),&care,NOW).unwrap().unwrap();
    assert_eq!(native.kind(),"maintenance");assert_eq!(native.evidence()["settings"],care);
    assert_eq!(serde_json::to_value(&native.witness().unwrap().settings).unwrap(),care);
    assert_eq!(native.witness().unwrap().accounts[0].id,account.id);
    assert_eq!(ledger.value(),&before);assert_eq!(ledger.value()["roles"][&identity]["daily_retry"],json!(["sign"]));
    let reserved=ledger.reserve(&native).unwrap();
    assert_eq!(reserved.value()["roles"][&identity]["maintenance_state"],"reserved");
    assert_eq!(reserved.value()["roles"][&identity]["daily_retry"],before["roles"][&identity]["daily_retry"]);
    assert_eq!(reserved.value()["roles"][&identity]["daily_next_at"],before["roles"][&identity]["daily_next_at"]);
}

#[test]
fn recruit202_original_witness_bytes_replay_unchanged_and_native_mode_recomputes_exact_selection() {
    let (ledger,account,care,_)=unsupported202();
    let original=ledger.plan(std::slice::from_ref(&account),&care,NOW).unwrap().unwrap();
    let raw=serde_json::to_value(original.witness().unwrap()).unwrap();assert!(raw.get("selection202").is_none());
    let old:Witness=serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(serde_json::to_value(&old).unwrap(),raw);
    assert_eq!(old.replay202(&ledger).unwrap().unwrap().evidence(),original.evidence());
    let native=ledger.plan_native202(&[account],&care,NOW).unwrap().unwrap();
    let mut saved=serde_json::to_value(native.witness().unwrap()).unwrap();
    assert_eq!(saved["selection202"],"native_recruit_maintenance_v1");
    let witness:Witness=serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(witness.replay202(&ledger).unwrap().unwrap().evidence(),native.evidence());
    saved["selection202"]=json!("arbitrary_maintenance_bypass");
    assert!(serde_json::from_value::<Witness>(saved).is_err());
}

#[test]
fn recruit202_admitted_daily_keeps_original_priority_and_unsupported_only_work_is_unconsumed() {
    let (ledger,account,mut care,identity)=unsupported202();
    let mut value=ledger.value().clone();value["roles"][&identity]["daily_retry"]=json!(["recruit","sign"]);
    let admitted=Ledger::from_value(value).unwrap();
    assert_eq!(admitted.plan_native202(std::slice::from_ref(&account),&care,NOW).unwrap().unwrap().kind(),"daily");
    care["dispatch"]["enabled"]=json!(false);
    let before=ledger.value().clone();assert!(ledger.plan_native202(&[account],&care,NOW).unwrap().is_none());
    assert_eq!(ledger.value(),&before);
}

#[cfg(windows)]
#[test]
fn arena315_versioned_daily_witness_replays_exact_selection_when_another_native_module_becomes_available() {
    let (ledger,account,care,identity)=unsupported202();let mut value=ledger.value().clone();
    value["roles"][&identity]["daily_retry"]=json!(["arena","recruit","sign"]);
    let ledger=Ledger::from_value(value).unwrap();
    // Recreate the original pre-Boss V2 witness through its unchanged owner,
    // even though the current public catalogue now also offers guildboss.
    let original_v2=Witness {accounts:vec![account.clone()],settings:care.clone(),at:NOW,selection202:Some(crate::care::planner::native202::Selection202::NativeArenaMaintenanceV2),daily_v8:None};
    let plan=original_v2.replay202(&ledger).unwrap().unwrap();
    let current=ledger.plan_native315(std::slice::from_ref(&account),&care,NOW).unwrap().unwrap();
    assert_eq!(serde_json::to_value(current.witness().unwrap()).unwrap()["selection202"],"native_recruit_arena_guildboss_maintenance_v7");
    assert_eq!(current.daily_native_keys315(&identity).unwrap(),vec!["arena","recruit"]);
    assert_eq!(plan.kind(),"daily");assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["arena"]);
    let saved=serde_json::to_value(plan.witness().unwrap()).unwrap();
    assert_eq!(saved["selection202"],"native_arena_maintenance_v2");
    let witness:Witness=serde_json::from_value(saved.clone()).unwrap();
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let original_v3=Witness {accounts:vec![account.clone()],settings:care.clone(),at:NOW,selection202:Some(crate::care::planner::native202::Selection202::NativeRecruitArenaMaintenanceV3),daily_v8:None};
    let later=original_v3.replay202(&ledger).unwrap().unwrap();
    let current_later=ledger.plan_native315(std::slice::from_ref(&account),&care,NOW).unwrap().unwrap();
    assert_eq!(serde_json::to_value(current_later.witness().unwrap()).unwrap()["selection202"],"native_recruit_arena_guildboss_maintenance_v7");
    assert_eq!(current_later.daily_native_keys315(&identity).unwrap(),vec!["arena","recruit"]);
    assert_eq!(serde_json::to_value(later.witness().unwrap()).unwrap()["selection202"],"native_recruit_arena_maintenance_v3");
    assert_eq!(later.daily_native_keys315(&identity).unwrap(),vec!["arena","recruit"]);
    assert_eq!(witness.replay202(&ledger).unwrap().unwrap().evidence(),plan.evidence());
    assert_eq!(serde_json::to_value(&witness).unwrap(),saved);
    assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["arena"]);
    let historical_v3:Witness=serde_json::from_value(serde_json::to_value(later.witness().unwrap()).unwrap()).unwrap();
    assert_eq!(historical_v3.replay202(&ledger).unwrap().unwrap().evidence(),later.evidence());
    assert_eq!(current.witness().unwrap().replay202(&ledger).unwrap().unwrap().evidence(),current.evidence());
    assert_eq!(current_later.witness().unwrap().replay202(&ledger).unwrap().unwrap().evidence(),current_later.evidence());
}

#[test]
fn arena315_per_role_retry_and_exclusion_filter_keeps_unrelated_daily_rows_unchanged() {
    let (_,first,care,_)=unsupported202();
    let accounts=(0..3).map(|index| {let mut selected=first.clone();selected.id=format!("arena315-{index}");
        selected.account=format!("arena315-account-{index}");selected.primary_role.as_mut().unwrap().rid=index+1;selected}).collect::<Vec<_>>();
    let identities=accounts.iter().map(|account|crate::spending::identity(&account.account,account.channel.id(),
        account.primary_role.as_ref().unwrap().rid,"fixture_1").unwrap()).collect::<Vec<_>>();
    let day=Moment::from_server(NOW).unwrap().day;let mut value=json!({"schema":1,"enabled":true,"roles":{}});
    for index in 0..3 {
        value["roles"][&identities[index]]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
            "daily_retry":if index==0 {json!(["sign"])}else{json!(["arena","sign"])},"daily_attempts":1,
            "daily_attempt_day":day,"daily_blocked":if index==2 {json!({"arena":"original blocked"})}else{json!({})},
            "maintenance_state":"done","next_at":NOW-1});
    }
    let ledger=Ledger::from_value(value.clone()).unwrap();let plan=ledger.plan_native315(&accounts,&care,NOW).unwrap().unwrap();
    assert_eq!(plan.kind(),"daily");assert_eq!(plan.account_ids(),vec![accounts[1].id.clone()]);
    assert_eq!(plan.daily_native_keys315(&identities[1]).unwrap(),vec!["arena"]);
    let reserved=ledger.reserve(&plan).unwrap();
    for index in [0,2] {assert_eq!(reserved.value()["roles"][&identities[index]],value["roles"][&identities[index]]);}
    assert_eq!(reserved.value()["roles"][&identities[1]]["daily_state"],"reserved");
    assert_eq!(plan.witness().unwrap().replay202(&ledger).unwrap().unwrap().evidence(),plan.evidence());
    assert_eq!(ledger.value(),&value);
}
