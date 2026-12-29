use super::*;
#[test]
fn guildboss_versioned_native_daily_keeps_original_retry_and_replays_old_selection_without_new_task(
) {
    let _entry = crate::tasks::recruit_entry180_fixture::GuildEntry::enter();
    let (ledger, account, care, identity) = unsupported202();
    let mut raw = ledger.value().clone();
    raw["roles"][&identity]["daily_retry"] = json!(["guildboss", "arena", "sign"]);
    let ledger = Ledger::from_value(raw.clone()).unwrap();
    let plan = ledger
        .plan_native315(std::slice::from_ref(&account), &care, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(
        plan.daily_native_keys315(&identity).unwrap(),
        vec!["guildboss", "arena"]
    );
    assert!(plan.native_guildboss().unwrap());
    assert_eq!(ledger.value(), &raw);
    let mut old = serde_json::to_value(plan.witness().unwrap()).unwrap();
    old["selection202"] = json!("native_arena_maintenance_v2");
    let witness: Witness = serde_json::from_value(old.clone()).unwrap();
    let replay = witness.replay202(&ledger).unwrap().unwrap();
    assert_eq!(
        replay.daily_native_keys315(&identity).unwrap(),
        vec!["arena"]
    );
    assert!(!replay.native_guildboss().unwrap());
    assert_eq!(serde_json::to_value(witness).unwrap(), old);
}
#[test]
fn guildboss_native_daily_exclusion_does_not_consume_unadmitted_work_or_other_role() {
    let _entry = crate::tasks::recruit_entry180_fixture::GuildEntry::enter();
    let (ledger, account, mut care, identity) = unsupported202();
    care["dispatch"]["enabled"] = json!(false);
    let mut state = ledger.value().clone();
    state["roles"][&identity]["daily_retry"] = json!(["guildboss", "sign"]);
    state["roles"][&identity]["daily_blocked"] = json!({"guildboss":"original scoped block"});
    let ledger = Ledger::from_value(state.clone()).unwrap();
    assert!(ledger
        .plan_native315(&[account], &care, NOW)
        .unwrap()
        .is_none());
    assert_eq!(ledger.value(), &state);
}
