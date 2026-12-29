use super::*;

fn mixed210(per_role:bool,exclude_c:bool)->(Ledger,Vec<Summary>,Value,Vec<String>) {
    let mut care=crate::care::defaults();
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    care["dispatch"]["enabled"]=json!(true);care["dispatch"]["idle_enabled"]=json!(false);
    for kind in ["gem","goldtouch","exploration"] {care[kind]["enabled"]=json!(false);}
    let accounts=(0..3).map(|index| {let mut selected=account();selected.id=format!("selected210-{index}");
        selected.account=format!("account210-{index}");selected.primary_role.as_mut().unwrap().rid=index+1;selected}).collect::<Vec<_>>();
    let identities=accounts.iter().map(|row|crate::spending::identity(&row.account,row.channel.id(),
        row.primary_role.as_ref().unwrap().rid,"fixture_1").unwrap()).collect::<Vec<_>>();
    if per_role {
        let mut profile=care.clone();profile.as_object_mut().unwrap().remove("roles");
        for identity in &identities {care["roles"][identity]=profile.clone();}
    }
    let day=Moment::from_server(NOW).unwrap().day;let mut value=json!({"schema":1,"enabled":true,"roles":{}});
    value["roles"][&identities[0]]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["sign"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{},
        "maintenance_state":"done","next_at":NOW-1});
    if exclude_c {value["roles"][&identities[2]]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["recruit","sign"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{"recruit":"original blocked"},
        "maintenance_state":"done","next_at":NOW-1});}
    (Ledger::from_value(value).unwrap(),accounts,care,identities)
}

#[test]
fn recruit210_same_global_profile_daily_group_keeps_only_individually_admitted_roles() {
    let (ledger,accounts,care,identities)=mixed210(false,true);let before=ledger.value().clone();
    let plan=ledger.plan_native202(&accounts,&care,NOW).unwrap().unwrap();
    assert_eq!(plan.kind(),"daily");assert_eq!(plan.account_ids(),vec![accounts[1].id.clone()]);
    assert_eq!(plan.witness().unwrap().accounts.len(),3);
    assert_eq!(plan.witness().unwrap().settings,care);
    let retry=plan.evidence()["daily_retry"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(retry,vec![accounts[1].account.clone()]);
    let reserved=ledger.reserve(&plan).unwrap();
    for index in [0,2] {assert_eq!(reserved.value()["roles"][&identities[index]],before["roles"][&identities[index]]);}
    assert_eq!(reserved.value()["roles"][&identities[1]]["daily_state"],"reserved");
    assert_eq!(plan.witness().unwrap().replay202(&ledger).unwrap().unwrap().evidence(),plan.evidence());
}

#[test]
fn recruit210_per_role_equal_profiles_merge_only_admitted_daily_accounts_without_rotation() {
    let (ledger,accounts,care,_)=mixed210(true,false);
    let plan=ledger.plan_native202(&accounts,&care,NOW).unwrap().unwrap();
    assert_eq!(plan.kind(),"daily");
    assert_eq!(plan.account_ids(),vec![accounts[1].id.clone(),accounts[2].id.clone()]);
    assert_eq!(plan.witness().unwrap().accounts.iter().map(|row|row.id.clone()).collect::<Vec<_>>(),
        accounts.iter().map(|row|row.id.clone()).collect::<Vec<_>>());
    assert_eq!(plan.witness().unwrap().replay202(&ledger).unwrap().unwrap().evidence(),plan.evidence());
}

#[test]
fn recruit210_unsupported_and_excluded_daily_roles_remain_eligible_for_original_maintenance() {
    let (ledger,accounts,care,identities)=mixed210(false,true);let mut value=ledger.value().clone();
    let day=Moment::from_server(NOW).unwrap().day;
    value["roles"][&identities[1]]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["sign"],"daily_attempts":1,"daily_attempt_day":day,"maintenance_state":"done","next_at":NOW-1});
    let ledger=Ledger::from_value(value).unwrap();let before=ledger.value().clone();
    let plan=ledger.plan_native202(&accounts,&care,NOW).unwrap().unwrap();assert_eq!(plan.kind(),"maintenance");
    assert_eq!(plan.account_ids(),accounts.iter().map(|row|row.id.clone()).collect::<Vec<_>>());
    let reserved=ledger.reserve(&plan).unwrap();
    for identity in identities {
        let old=before["roles"][&identity].as_object().unwrap();
        for (key,value) in old.iter().filter(|(key,_)|key.starts_with("daily_")) {
            assert_eq!(&reserved.value()["roles"][&identity][key],value);
        }
    }
}
