use super::*;
use crate::free_rewards::dispatch_claim_native::State;
use rules::{RefreshHint, Requirement, Rules};
use selection::{Decision, OwnedRoster};

const CONFIG: &[u8] = include_bytes!("../../../bot/dispatch_cfg.json");

fn care() -> Value {
    json!({
        "schema":1,"roles":{},"opaqueRoot":{"keep":[false,0,"hidden"]},
        "dispatch":{"enabled":true,"idle_enabled":false,"diamond_refresh":true,
            "unlimited":true,"interval_min":15,"cycle_gold":120,"day_gold":600,
            "max_orders":100,"max_refresh":16,"idle_headroom":2000},
        "spending":{"day_limit":3000,"reserve":1000,
            "categories":{"dispatch":600,"tower":20,"guildboss":20,"labyrinth":2000,
                "pass":400,"merchant":0,"other":0,"stargod":700,"quickbattle":50}},
        "daily":{"enabled":false,"catch_up":false},
        "gem":{"enabled":true,"target_name":"preserve exact profile"}
    })
}
fn binding() -> RoleBinding {
    RoleBinding::new("account", "gjx", 314, "NS-414").unwrap()
}
fn origin() -> Provenance {
    Provenance::new(
        "a".repeat(64), "b".repeat(64),
        BTreeMap::from([
            ("task_params.json".into(), Some("c".repeat(64))),
            ("unattended_settings.json".into(), Some("d".repeat(64))),
        ]), binding(),
    ).unwrap()
}
fn capture(row: Value) -> Plan {
    Plan::capture(Some(&row), &care(), origin(), Entry::Manual, None).unwrap()
}
fn rules() -> Rules { Rules::from_pinned(CONFIG).unwrap() }
fn bid(camp: u8) -> u32 {
    let data: Value = serde_json::from_slice(CONFIG).unwrap();
    data["partners"].as_object().unwrap().iter()
        .filter(|(_, value)| value.as_u64() == Some(u64::from(camp)))
        .map(|(key, _)| key.parse::<u32>().unwrap()).min().unwrap()
}
fn partner(id: u32, camp: u8, star: u8, power: u32) -> Value {
    json!({"partner_id":id,"bid":bid(camp),"star":star,"power":power})
}
fn roster(rows: Vec<Value>) -> OwnedRoster {
    OwnedRoster::from_current_owned(&json!({"partners":rows}), &rules()).unwrap()
}
fn basic_roster() -> OwnedRoster {
    roster(vec![
        partner(1,1,10,100),partner(2,2,10,200),partner(3,3,10,300),
        partner(4,4,10,400),partner(5,5,10,500),partner(6,1,10,600),
    ])
}
fn order(id: u32, bid: u32, status: u8, assigned: &[u32]) -> Value {
    json!({"order_id":id,"order_bid":bid,"status":status,"end_time":2_000_000_000u32,
        "assign_ids":assigned.iter().map(|pid|json!({"partner_id":pid})).collect::<Vec<_>>()})
}
fn state(rows: Vec<Value>) -> State {
    State::parse(json!({"order_list":rows,"free_times":2,"coin_times":3})).unwrap()
}
fn decide(plan: &Plan, state: &State, roster: &OwnedRoster) -> Decision {
    selection::next(plan, &plan.remaining(), state, roster, &rules(), 20_000, 0, &BTreeSet::new()).unwrap()
}
fn assigned(decision: Decision) -> selection::Selection {
    match decision {
        Decision::Assignment(value) => value,
        other => panic!("Expected assignment, got {other:?}"),
    }
}
fn daily(finish: Value, before: Value, target: Value) -> Value {
    json!({"finish":finish,"progress":[{"value":before,"target":target}]})
}
fn maintenance(row: Value, settings: &Value) -> Plan {
    Plan::capture(Some(&row), settings, origin(), Entry::Maintenance, None).unwrap()
}

#[test]
fn absent_defaults_differ_from_explicit_false_and_zero() {
    let absent = capture(json!({}));
    assert_eq!(absent.options().maximum, 3);
    assert_eq!(absent.options().refresh_maximum, 8);
    assert!(absent.options().claim_first);
    assert!(absent.options().stop_on_coin);
    assert!(!absent.options().unlimited);
    let zero = capture(json!({"max_orders":0,"refresh_max":0,"claim_first":false,
        "stop_on_coin":false,"auto_refresh":false,"unlimited":false,"idle_headroom":0}));
    assert_eq!(zero.remaining().assignments(), 0);
    assert_eq!(zero.remaining().refreshes(), 0);
    assert_eq!(zero.options().idle_headroom, 0);
    assert!(!zero.phases().prepare_idle);
    assert!(!zero.phases().claim);
    assert!(!zero.phases().assign);
    assert!(!zero.phases().refresh);
}
#[test]
fn absent_original_row_is_distinct_from_an_explicit_null_row() {
    let absent = Plan::capture(None,&care(),origin(),Entry::Manual,None).unwrap();
    assert!(absent.original_row().is_none());
    assert_eq!(absent.options().maximum,3);
    assert!(Plan::capture(Some(&Value::Null),&care(),origin(),Entry::Manual,None).is_err());
}
#[test]
fn claim_only_explicitly_overrides_zero_without_preparation() {
    let plan = capture(json!({"max_orders":0,"claim_only":true,"claim_first":false,
        "auto_refresh":true,"refresh_first":true,"unlimited":true}));
    assert_eq!(plan.mode(), Mode::ClaimOnly);
    assert!(plan.phases().claim);
    assert!(!plan.phases().prepare_idle);
    assert!(!plan.phases().assign);
    assert!(!plan.phases().refresh);
    assert_eq!(plan.remaining().assignments(), 0);
    assert_eq!(plan.remaining().refreshes(), 0);
    assert!(!plan.paid_refresh_allowed());
}
#[test]
fn speedup_rejected_even_for_zero_preview_or_claim_only() {
    for row in [json!({"max_orders":0}),json!({"dry_run":true}),json!({"claim_only":true})] {
        let mut row = row;
        row["auto_speedup"] = json!(true);
        assert!(Plan::capture(Some(&row), &care(), origin(), Entry::Manual, None).is_err());
    }
}
#[test]
fn full_hidden_opaque_original_fields_are_immutable_copies() {
    let mut row = json!({"only_diamond":false,"task_ids":"10205, 999999","idle_headroom":0,
        "unknownField":{"enabled":false,"ceiling":0,"ids":[999999,7]}});
    let plan = capture(row.clone());
    row["unknownField"]["ceiling"] = json!(50);
    assert_eq!(plan.original_row().unwrap()["unknownField"]["ceiling"],0);
    assert_eq!(plan.options().legacy,BTreeSet::from([10205,999999]));
    assert!(!plan.options().only_diamond);
    assert_eq!(plan.evidence()["careDocument"]["opaqueRoot"],care()["opaqueRoot"]);
    assert_eq!(plan.evidence()["grantsAdmission"],false);
}
#[test]
fn true_and_integer_are_not_interchangeable() {
    for row in [json!({"max_orders":true}),json!({"refresh_max":true}),json!({"quality_min":false}),
        json!({"dry_run":1}),json!({"unlimited":0}),json!({"claim_first":null}),
        json!({"idle_headroom":-1}),json!({"prefer":null}),json!({"max_orders":101})] {
        assert!(Plan::capture(Some(&row), &care(), origin(), Entry::Manual, None).is_err());
    }
}
#[test]
fn whitelist_fallback_and_all_black_legacy_semantics() {
    for mode in ["default","auto","white"] {
        let plan = capture(json!({"pick_mode":mode,"want_ids":[],"task_ids":[10205]}));
        assert_eq!(plan.options().effective_want,BTreeSet::from([10205]));
    }
    for mode in ["all","black"] {
        let plan = capture(json!({"pick_mode":mode,"want_ids":[10310],"task_ids":[10205]}));
        assert_eq!(plan.options().effective_want,BTreeSet::from([10205]));
        assert_eq!(plan.options().want,BTreeSet::from([10310]));
    }
    let plan = capture(json!({"want_ids":[10310],"task_ids":[10205]}));
    assert_eq!(plan.options().effective_want,BTreeSet::from([10310]));
}
#[test]
fn whitespace_truthiness_does_not_create_a_legacy_fallback() {
    let row = json!({"pick_mode":"white","want_ids":" ","task_ids":[10205]});
    assert!(Plan::capture(Some(&row), &care(), origin(), Entry::Manual, None).is_err());
    let plan = capture(json!({"want_ids":" ","task_ids":[10205]}));
    assert!(plan.options().effective_want.is_empty());
    assert_eq!(plan.options().legacy,BTreeSet::from([10205]));
}
#[test]
fn empty_white_and_invalid_modes_reject() {
    for row in [json!({"pick_mode":"white"}),json!({"pick_mode":"custom"}),
        json!({"want_ids":[0]}),json!({"want_ids":[true]}),
        json!({"want_ids":"1\t2"}),json!({"task_ids":[4_294_967_296u64]}),
        json!({"block_ids":{}}),json!({"want_ids":[1],"task_ids":false})] {
        assert!(Plan::capture(Some(&row), &care(), origin(), Entry::Manual, None).is_err());
    }
}
#[test]
fn comma_space_and_native_comma_id_text_preserves_unseen_ids() {
    let plan = capture(json!({"want_ids":"10205\u{ff0c} 10310, 999999 10205"}));
    assert_eq!(plan.options().effective_want,BTreeSet::from([10205,10310,999999]));
}
#[test]
fn identity_delegates_to_the_original_spending_helper() {
    for (account,channel,rid,server) in [
        ("account","gjx",314,"NS-414"),
        ("x\u{4e2d}\u{1f600}\u{7f}\n\"\\","h365",314,"NS-\u{4e2d}"),
        ("account","another-nonempty-channel",314,"NS-414"),
    ] {
        assert_eq!(RoleBinding::new(account,channel,rid,server).unwrap().identity(),
            crate::spending::identity(account,channel,rid,server).unwrap());
    }
    let expected = digest(b"[\"account\", \"gjx\", 314, \"NS-414\"]");
    assert_eq!(binding().identity(),expected);
    assert_ne!(binding(),RoleBinding::new("account","gjx",314,"NS-415").unwrap());
    assert_ne!(binding(),RoleBinding::new("account","h365",314,"NS-414").unwrap());
}
#[test]
fn malformed_original_provenance_or_identity_rejects() {
    assert!(RoleBinding::new("account","gjx",0,"NS-414").is_err());
    assert!(RoleBinding::new("account","",1,"NS-414").is_err());
    for account in ["".to_string(),"a".repeat(257),"\u{4e2d}".repeat(86)] {
        assert_eq!(RoleBinding::new(&account,"gjx",314,"NS-414").unwrap_err(),
            crate::spending::identity(&account,"gjx",314,"NS-414").unwrap_err().to_string());
    }
    assert!(RoleBinding::new(&"a".repeat(256),"gjx",314,"NS-414").is_ok());
    assert!(Provenance::new("a".repeat(63),"b".repeat(64),BTreeMap::new(),binding()).is_err());
    assert!(Provenance::new("a".repeat(64),"b".repeat(64),BTreeMap::from([
        ("task_params.json".into(),None)]),binding()).is_err());
}
#[test]
fn matching_role_uses_the_whole_profile_not_global_paid_values() {
    let mut settings = care();
    let mut selected = care();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    selected["dispatch"]["unlimited"] = json!(false);
    selected["dispatch"]["max_orders"] = json!(0);
    selected["spending"]["reserve"] = json!(0);
    selected["spending"]["categories"]["dispatch"] = json!(0);
    selected["gem"]["target_name"] = json!("role-specific");
    settings["roles"][binding().identity()] = selected.clone();
    let plan = Plan::capture(Some(&json!({})), &settings, origin(), Entry::Manual, None).unwrap();
    assert_eq!(plan.resolved_profile(),&selected);
    assert!(!plan.care().diamond_refresh);
    assert!(!plan.care().unlimited);
    assert_eq!(plan.care().maximum,0);
    assert_eq!(plan.spending().reserve,0);
    assert_eq!(plan.spending().categories["dispatch"],0);
}
#[test]
fn unrelated_role_profile_does_not_override_global() {
    let mut settings = care();
    let other = RoleBinding::new("other","gjx",314,"NS-414").unwrap();
    let mut selected = care();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    settings["roles"][other.identity()] = selected;
    let plan = Plan::capture(Some(&json!({})), &settings, origin(), Entry::Manual, None).unwrap();
    assert!(plan.care().diamond_refresh);
    assert_eq!(plan.resolved_profile(),&settings);
}
#[test]
fn incomplete_selected_profile_does_not_inherit_global_permission() {
    let mut settings = care();
    settings["roles"][binding().identity()] = json!({"schema":1,"dispatch":{"enabled":false}});
    assert!(Plan::capture(Some(&json!({})), &settings, origin(), Entry::Manual, None).is_err());
}
#[test]
fn daily_deficit_does_not_change_manual_or_saved_maximum() {
    let row = json!({"max_orders":100,"auto_refresh":false,"refresh_max":0});
    let progress = daily(json!(0),json!(2),json!(3));
    let plan = Plan::capture(Some(&row),&care(),origin(),Entry::Daily,Some(&progress)).unwrap();
    assert_eq!(plan.entry(),Entry::Daily);
    assert_eq!(plan.options().maximum,100);
    assert_eq!(plan.remaining().assignments(),1);
    assert!(!plan.phases().refresh);
    assert_eq!(capture(row.clone()).remaining().assignments(),100);
    assert_eq!(row["max_orders"],100);
    let broad = daily(json!(0),json!(0),json!(50));
    let plan = Plan::capture(Some(&row),&care(),origin(),Entry::Daily,Some(&broad)).unwrap();
    assert_eq!(plan.remaining().assignments(),3);
}
#[test]
fn daily_saved_zero_stays_zero_and_completed_progress_keeps_claim_route() {
    let progress = daily(json!(0),json!(2),json!(3));
    let zero = Plan::capture(Some(&json!({"max_orders":0})),&care(),origin(),Entry::Daily,Some(&progress)).unwrap();
    assert_eq!(zero.remaining().assignments(),0);
    assert!(!zero.phases().claim);
    assert!(!zero.phases().prepare_idle);
    for finish in [1,2] {
        let complete = daily(json!(finish),json!(3),json!(3));
        let plan = Plan::capture(Some(&json!({"max_orders":100})),&care(),origin(),Entry::Daily,Some(&complete)).unwrap();
        assert_eq!(plan.remaining().assignments(),0);
        assert!(plan.phases().claim);
        assert!(!plan.phases().prepare_idle);
        assert!(!plan.phases().assign);
        assert!(!plan.phases().refresh);
    }
}
#[test]
fn malformed_or_unconfirmed_daily_counts_do_not_speculate() {
    for progress in [daily(json!(false),json!(0),json!(3)),daily(json!(0),json!(true),json!(3)),
        daily(json!(0),json!(3),json!(3)),daily(json!(0),json!(4),json!(3)),
        daily(json!(0),json!(0),json!(0)),json!({"finish":0,"progress":[]}),
        json!({"finish":0,"progress":[{"value":0,"target":3},{"value":0,"target":3}]})] {
        assert!(Plan::capture(Some(&json!({})),&care(),origin(),Entry::Daily,Some(&progress)).is_err());
    }
    assert!(Plan::capture(Some(&json!({})),&care(),origin(),Entry::Daily,None).is_err());
}
#[test]
fn maintenance_is_explicit_and_requires_complete_role_options() {
    for row in [json!({"maintenance":false}),json!({"maintenance":true}),json!({"options":{}})] {
        assert!(Plan::capture(Some(&row),&care(),origin(),Entry::Maintenance,None).is_err());
    }
    let row = json!({"maintenance":true,"options":care()["dispatch"]});
    assert!(Plan::capture(Some(&row),&care(),origin(),Entry::Manual,None).is_err());
    let mut mismatch = row.clone();
    mismatch["options"]["max_orders"] = json!(10);
    assert!(Plan::capture(Some(&mismatch),&care(),origin(),Entry::Maintenance,None).is_err());
}
#[test]
fn maintenance_budget_is_shared_monotonically_across_two_drains() {
    let settings = care();
    let plan = maintenance(json!({"maintenance":true,"gold_budget":90,"options":settings["dispatch"]}),&settings);
    assert_eq!(plan.mode(),Mode::Maintenance);
    assert_eq!(plan.remaining().assignments(),100);
    assert_eq!(plan.remaining().refreshes(),16);
    let first = plan.remaining().after_confirmed(7,4,30).unwrap();
    assert_eq!((first.assignments(),first.refreshes(),first.gold()),(93,12,Some(60)));
    let second = first.after_confirmed(2,3,60).unwrap();
    assert_eq!((second.assignments(),second.refreshes(),second.gold()),(91,9,Some(0)));
    assert!(second.after_confirmed(0,1,30).is_err());
    assert!(second.after_confirmed(92,0,0).is_err());
    assert!(second.after_confirmed(0,10,0).is_err());
}
#[test]
fn maintenance_unlimited_keeps_explicit_zero_and_nonmonetary_bounds() {
    let mut settings = care();
    settings["dispatch"]["max_orders"] = json!(0);
    settings["dispatch"]["max_refresh"] = json!(0);
    settings["dispatch"]["idle_headroom"] = json!(0);
    let plan = maintenance(json!({"maintenance":true,"gold_budget":0,"options":settings["dispatch"]}),&settings);
    assert_eq!(plan.remaining().gold(),Some(0));
    assert_eq!(plan.remaining().assignments(),0);
    assert_eq!(plan.remaining().refreshes(),0);
    assert!(!plan.phases().claim);
    assert!(!plan.phases().refresh);
    assert_eq!(plan.care().idle_headroom,0);
    let plan = maintenance(json!({"maintenance":true,"gold_budget":null,"options":care()["dispatch"]}),&care());
    assert_eq!(plan.remaining().gold(),None);
    assert_eq!(plan.remaining().assignments(),100);
    assert_eq!(plan.spending().reserve,1000);
}
#[test]
fn maintenance_saved_paid_false_and_idle_switch_are_independent() {
    let mut settings = care();
    settings["dispatch"]["diamond_refresh"] = json!(false);
    settings["dispatch"]["enabled"] = json!(false);
    settings["dispatch"]["idle_enabled"] = json!(true);
    let plan = maintenance(json!({"maintenance":true,"diamond_refresh":true,"options":settings["dispatch"]}),&settings);
    assert!(!plan.paid_refresh_allowed());
    assert!(!plan.phases().assign);
    assert!(!plan.phases().claim);
    assert!(plan.phases().maintenance_idle);
}
#[test]
fn maintenance_limited_caps_do_not_raise_a_zero_cycle_or_day() {
    for field in ["cycle_gold","day_gold"] {
        let mut settings = care();
        settings["dispatch"]["unlimited"] = json!(false);
        settings["dispatch"][field] = json!(0);
        let plan = maintenance(json!({"maintenance":true,"gold_budget":null,"options":settings["dispatch"]}),&settings);
        assert_eq!(plan.remaining().gold(),Some(0));
    }
}
#[test]
fn remaining_from_another_saved_plan_cannot_be_substituted() {
    let first = capture(json!({"max_orders":1}));
    let other = capture(json!({"max_orders":1,"unknownSavedField":0}));
    assert!(selection::next(&first,&other.remaining(),&state(vec![]),&basic_roster(),
        &rules(),20_000,0,&BTreeSet::new()).is_err());
}
#[test]
fn pinned_rule_bytes_and_unknown_configuration_are_not_defaulted() {
    let parsed = rules();
    assert_eq!(parsed.intelligence(0).unwrap(),2000);
    assert_eq!(parsed.intelligence(1).unwrap(),1800);
    assert!(parsed.intelligence(2).is_err());
    assert!(parsed.order(999999).is_err());
    assert!(parsed.camp(999999).is_err());
    let mut changed = CONFIG.to_vec();
    changed.push(b' ');
    assert!(Rules::from_pinned(&changed).is_err());
}
#[test]
fn free_ticket_and_paid_hints_do_not_infer_debit_from_coin_counter() {
    let rules = rules();
    assert_eq!(rules.refresh_hint(1,0,3,531).unwrap(),Some(RefreshHint::Free));
    assert_eq!(rules.refresh_hint(1,2,3,531).unwrap(),Some(RefreshHint::Ticket));
    assert_eq!(rules.refresh_hint(1,2,4,530).unwrap(),Some(RefreshHint::Ticket));
    assert_eq!(rules.refresh_hint(1,2,5,529).unwrap(),Some(RefreshHint::Ticket));
    assert_eq!(rules.refresh_hint(1,2,6,0).unwrap(),Some(RefreshHint::Diamonds(30)));
    assert_eq!(rules.refresh_hint(1,2,9999,0).unwrap(),None);
    assert_eq!(rules.refresh_hint(1,2,9999,1).unwrap(),Some(RefreshHint::Ticket));
    assert!(rules.refresh_hint(99,2,3,0).is_err());
}
#[test]
fn observed_ticket_counter_increments_have_zero_configured_diamond_cost() {
    for (before, after, tickets) in [(3,4,531),(4,5,530),(5,6,529)] {
        let hint = rules().refresh_hint(1,2,before,tickets).unwrap().unwrap();
        let expected = hint.expectation(2,before).unwrap();
        assert_eq!(expected.free_used,2);
        assert_eq!(expected.nonfree_used,after);
        assert_eq!(expected.tickets_consumed,1);
        assert_eq!(expected.configured_diamonds,0);
    }
    let paid = RefreshHint::Diamonds(30).expectation(2,3).unwrap();
    assert_eq!(paid.nonfree_used,4);
    assert_eq!(paid.configured_diamonds,30);
    assert_eq!(paid.tickets_consumed,0);
    assert!(RefreshHint::Ticket.expectation(2,u32::MAX).is_err());
    assert!(RefreshHint::Free.expectation(u8::MAX,3).is_err());
}
#[test]
fn default_rule_accepts_exact_seventeen_bids() {
    let rules = rules();
    let accepted = (10000..=11001).filter(|bid|rules.order(*bid).is_ok_and(|rule|
        rule.quality == 5 || rule.quality >= 2 && rule.diamond())).collect::<Vec<_>>();
    assert_eq!(accepted,[10205,10310,10408,10501,10502,10503,10504,10505,10506,
        10507,10508,10509,10510,10511,10512,10805,11001]);
}
#[test]
fn default_quality_clamps_to_blue_and_deny_wins_over_whitelist() {
    let plan = capture(json!({"quality_min":0,"want_ids":[10205],"block_ids":[10205]}));
    assert_eq!(plan.effective_minimum(),2);
    let decision = decide(&plan,&state(vec![order(1,10205,1,&[])]),&basic_roster());
    assert_eq!(decision,Decision::NoEligible { refreshable_unaccepted:true });
}
#[test]
fn all_mode_still_applies_reward_rule_and_red_accepts_any_award() {
    let rules = rules();
    let gold_other = (10000..=11001).find(|bid|rules.order(*bid).is_ok_and(|rule|
        rule.quality == 4 && !rule.diamond())).unwrap();
    let green_diamond = (10000..=11001).find(|bid|rules.order(*bid).is_ok_and(|rule|
        rule.quality == 1 && rule.diamond())).unwrap();
    let plan = capture(json!({"pick_mode":"all","quality_min":0}));
    assert_eq!(decide(&plan,&state(vec![order(1,gold_other,1,&[]),order(2,green_diamond,1,&[])]),
        &basic_roster()),Decision::NoEligible { refreshable_unaccepted:true });
    let red_other = (10000..=11001).find(|bid|rules.order(*bid).is_ok_and(|rule|
        rule.quality == 5 && !rule.diamond())).unwrap();
    assert_eq!(assigned(decide(&plan,&state(vec![order(3,red_other,1,&[])]),&basic_roster())).order_bid(),red_other);
}
#[test]
fn explicit_non_diamond_permission_does_not_change_the_minimum_quality() {
    let rules = rules();
    let gold_other = (10000..=11001).find(|bid|rules.order(*bid).is_ok_and(|rule|
        rule.quality == 4 && !rule.diamond())).unwrap();
    let plan = capture(json!({"only_diamond":false}));
    assert_eq!(assigned(decide(&plan,&state(vec![order(1,gold_other,1,&[])]),&basic_roster())).order_bid(),gold_other);
}
#[test]
fn order_preference_is_diamond_quality_then_stable_id() {
    let plan = capture(json!({}));
    let selected = assigned(decide(&plan,&state(vec![
        order(50,10205,1,&[]),order(20,10310,1,&[]),order(10,10310,1,&[])]),&basic_roster()));
    assert_eq!(selected.order_id(),10);
    assert_eq!(selected.expected_award(),&[[3,120]]);
    assert_eq!(selected.intelligence(),2000);
}
#[test]
fn first_infeasible_order_does_not_hide_a_feasible_lower_order() {
    let plan = capture(json!({}));
    let roster = roster(vec![partner(1,1,4,10),partner(2,2,1,20),partner(3,3,1,30)]);
    let selected = assigned(decide(&plan,&state(vec![order(1,10501,1,&[]),order(2,10205,1,&[])]),&roster));
    assert_eq!(selected.order_id(),2);
    assert_eq!(selected.partner_ids(),&[1,2,3]);
}
#[test]
fn eligible_but_unavailable_teams_do_not_request_refresh() {
    let plan = capture(json!({"auto_refresh":true,"stop_on_coin":false,"unlimited":true}));
    let roster = roster(vec![partner(1,1,1,10),partner(2,2,1,20),partner(3,3,1,30)]);
    let decision = decide(&plan,&state(vec![order(1,10501,1,&[])]),&roster);
    assert_eq!(decision,Decision::NoFeasibleTeam);
    assert!(!decision.may_consider_refresh());
}
#[test]
fn same_partner_covers_star_and_camp_but_distinct_camps_need_distinct_partners() {
    let roster = roster(vec![partner(1,1,6,10),partner(2,2,1,20)]);
    let requirements = [Requirement::Star{minimum:6,count:1},Requirement::Camp{camp:1,count:1},
        Requirement::Camp{camp:2,count:1}];
    assert_eq!(selection::team(&roster,&requirements,2,&BTreeSet::new(),Preference::PowerAsc).unwrap(),Some(vec![1,2]));
    assert_eq!(selection::team(&roster,&requirements,1,&BTreeSet::new(),Preference::PowerAsc).unwrap(),None);
}
#[test]
fn condition_counts_and_exact_partner_total_are_enforced() {
    let roster = roster(vec![partner(1,1,6,10),partner(2,1,6,20),partner(3,2,1,30)]);
    let requirements = [Requirement::Star{minimum:6,count:2},Requirement::Camp{camp:1,count:2},
        Requirement::Camp{camp:2,count:1}];
    assert_eq!(selection::team(&roster,&requirements,3,&BTreeSet::new(),Preference::PowerAsc).unwrap(),Some(vec![1,2,3]));
    assert_eq!(selection::team(&roster,&requirements,2,&BTreeSet::new(),Preference::PowerAsc).unwrap(),None);
    assert!(selection::team(&roster,&requirements,0,&BTreeSet::new(),Preference::PowerAsc).is_err());
}
#[test]
fn every_native_condition_is_resolved_from_the_pinned_table() {
    let rules = rules();
    let data: Value = serde_json::from_slice(CONFIG).unwrap();
    for bid in data["orders"].as_object().unwrap().keys() {
        let rule = rules.order(bid.parse().unwrap()).unwrap();
        let requirements = rules.requirements(rule).unwrap();
        assert!(!requirements.is_empty());
        assert!(requirements.iter().all(|row|row.count() == 1));
    }
}
#[test]
fn unknown_condition_and_invalid_count_or_camp_are_never_default_satisfied() {
    let rules = rules();
    let mut changed = rules.order(10205).unwrap().clone();
    changed.condition = vec![999999];
    assert!(rules.requirements(&changed).is_err());
    let owned = basic_roster();
    for requirements in [
        vec![Requirement::Star{minimum:0,count:1}],
        vec![Requirement::Star{minimum:6,count:0}],
        vec![Requirement::Camp{camp:6,count:1}],
    ] {
        assert!(selection::team(&owned,&requirements,3,&BTreeSet::new(),Preference::PowerAsc).is_err());
    }
}
#[test]
fn malformed_duplicate_unknown_roster_rows_refuse_instead_of_inventing_ownership() {
    for rows in [vec![],vec![partner(0,1,6,10)],
        vec![partner(1,1,6,10),partner(1,2,6,20)],
        vec![json!({"partner_id":1,"bid":999999,"star":6,"power":10})],
        vec![json!({"partner_id":1,"bid":bid(1),"star":true,"power":10})],
        vec![json!({"partner_id":1,"bid":bid(1),"star":256,"power":10})],
        vec![json!({"partner_id":1,"bid":bid(1),"star":6,"power":-1})]] {
        assert!(OwnedRoster::from_current_owned(&json!({"partners":rows}),&rules()).is_err());
    }
}
#[test]
fn injected_camp_does_not_override_the_pinned_bid_map() {
    let mut row = partner(1,1,6,10);
    row["camp_type"] = json!(2);
    let roster = roster(vec![row]);
    assert_eq!(selection::team(&roster,&[Requirement::Camp{camp:2,count:1}],1,&BTreeSet::new(),
        Preference::PowerAsc).unwrap(),None);
}
#[test]
fn underway_and_finished_partner_ids_stay_busy_until_claim_removes_them() {
    for status in [2,3] {
        let plan = capture(json!({}));
        let native = state(vec![order(1,10205,status,&[1,2,3]),order(2,10205,1,&[])]);
        let owned = roster(vec![partner(1,1,6,10),partner(2,2,6,20),partner(3,3,6,30)]);
        assert_eq!(decide(&plan,&native,&owned),Decision::NoFeasibleTeam);
        assert_eq!(native.order_list[0].status,status);
    }
}
#[test]
fn busy_ids_and_foreign_ids_are_never_added_as_available_partners() {
    let owned = roster(vec![partner(1,1,6,10),partner(2,2,6,20)]);
    let requirements = [Requirement::Star{minimum:6,count:1}];
    let selected = selection::team(&owned,&requirements,1,&BTreeSet::from([1,999999]),Preference::PowerAsc).unwrap();
    assert_eq!(selected,Some(vec![2]));
    assert!(owned.without_selected(&[999999]).is_err());
    assert!(owned.without_selected(&[1,1]).is_err());
}
#[test]
fn preferences_minimize_or_maximize_total_with_deterministic_ties() {
    let owned = roster(vec![partner(4,1,8,100),partner(3,1,6,100),partner(2,1,6,20),partner(1,1,7,30)]);
    let requirements = [Requirement::Camp{camp:1,count:1}];
    assert_eq!(selection::team(&owned,&requirements,2,&BTreeSet::new(),Preference::PowerAsc).unwrap(),Some(vec![2,1]));
    assert_eq!(selection::team(&owned,&requirements,2,&BTreeSet::new(),Preference::PowerDesc).unwrap(),Some(vec![3,4]));
    assert_eq!(selection::team(&owned,&requirements,2,&BTreeSet::new(),Preference::StarAsc).unwrap(),Some(vec![2,3]));
    let reversed = roster(vec![partner(1,1,7,30),partner(2,1,6,20),partner(3,1,6,100),partner(4,1,8,100)]);
    assert_eq!(selection::team(&owned,&requirements,2,&BTreeSet::new(),Preference::PowerAsc).unwrap(),
        selection::team(&reversed,&requirements,2,&BTreeSet::new(),Preference::PowerAsc).unwrap());
}
#[test]
fn preference_handles_u32_power_extremes_without_wraparound() {
    let owned = roster(vec![partner(1,1,6,u32::MAX),partner(2,1,6,u32::MAX),partner(3,1,6,0)]);
    let requirements = [Requirement::Camp{camp:1,count:1}];
    assert_eq!(selection::team(&owned,&requirements,2,&BTreeSet::new(),Preference::PowerDesc).unwrap(),Some(vec![1,2]));
    assert_eq!(selection::team(&owned,&requirements,2,&BTreeSet::new(),Preference::PowerAsc).unwrap(),Some(vec![3,1]));
}
#[test]
fn dominated_coverage_pruning_keeps_feasible_minimum_team() {
    let owned = roster((1..=200).map(|id|partner(id,1,6,id)).chain([partner(300,2,6,1000)]).collect());
    let requirements = [Requirement::Star{minimum:6,count:2},Requirement::Camp{camp:1,count:2},
        Requirement::Camp{camp:2,count:1}];
    assert_eq!(selection::team(&owned,&requirements,3,&BTreeSet::new(),Preference::PowerAsc).unwrap(),Some(vec![1,2,300]));
}
#[test]
fn intelligence_discount_is_exact_and_invalid_activity_refuses() {
    let plan = capture(json!({}));
    let native = state(vec![order(1,10205,1,&[])]);
    let owned = basic_roster();
    let rules = rules();
    let ordinary = selection::next(&plan,&plan.remaining(),&native,&owned,&rules,1999,0,&BTreeSet::new()).unwrap();
    assert_eq!(ordinary,Decision::InsufficientIntelligence { required:2000,available:1999 });
    let discounted = assigned(selection::next(&plan,&plan.remaining(),&native,&owned,&rules,1800,1,&BTreeSet::new()).unwrap());
    assert_eq!(discounted.intelligence(),1800);
    assert!(selection::next(&plan,&plan.remaining(),&native,&owned,&rules,20_000,2,&BTreeSet::new()).is_err());
}
#[test]
fn more_than_six_native_orders_are_retained_and_another_assignment_is_feasible() {
    let plan = capture(json!({"max_orders":100}));
    let mut rows = (1..=13).map(|id|order(id,10205,2,&[1000+id])).collect::<Vec<_>>();
    rows.push(order(100,10205,1,&[]));
    let native = state(rows);
    let before = native.clone();
    let selected = assigned(decide(&plan,&native,&basic_roster()));
    assert_eq!(rules::MAX_QUEST_METADATA,6);
    assert_eq!(native.order_list.len(),14);
    assert_eq!(native.order_list.iter().filter(|row|row.status == 2).count(),13);
    assert_eq!(selected.order_id(),100);
    assert_eq!(native,before);
    assert_eq!(plan.remaining().assignments(),100);
}
#[test]
fn no_refreshable_unaccepted_order_is_not_a_refresh_opportunity() {
    let plan = capture(json!({"auto_refresh":true}));
    let decision = decide(&plan,&state(vec![order(1,10205,2,&[101]),order(2,10205,3,&[102])]),&basic_roster());
    assert_eq!(decision,Decision::NoEligible { refreshable_unaccepted:false });
    assert!(!decision.may_consider_refresh());
}
#[test]
fn refresh_first_alias_does_not_destroy_an_eligible_order() {
    let plan = capture(json!({"auto_refresh":false,"refresh_first":true,"refresh_max":8}));
    assert!(plan.phases().refresh);
    let selected = assigned(decide(&plan,&state(vec![order(1,10205,1,&[])]),&basic_roster()));
    assert_eq!(selected.order_id(),1);
    assert!(!plan.options().auto_refresh);
    let zero = capture(json!({"auto_refresh":false,"refresh_first":true,"refresh_max":0}));
    assert!(!zero.phases().refresh);
}
#[test]
fn preview_cannot_reuse_a_selected_team_or_order() {
    let plan = capture(json!({"dry_run":true}));
    let native = state(vec![order(1,10205,1,&[]),order(2,10205,1,&[])]);
    let owned = basic_roster();
    let first = assigned(decide(&plan,&native,&owned));
    let reduced = owned.without_selected(first.partner_ids()).unwrap();
    let used = BTreeSet::from([first.order_id()]);
    let second = selection::next(&plan,&plan.remaining(),&native,&reduced,&rules(),20_000,0,&used).unwrap();
    match second {
        Decision::Assignment(second) => {
            assert_ne!(second.order_id(),first.order_id());
            assert!(second.partner_ids().iter().all(|id|!first.partner_ids().contains(id)));
        }
        Decision::NoFeasibleTeam => {}
        other => panic!("Unexpected preview decision: {other:?}"),
    }
    assert_eq!(native.order_list.iter().filter(|row|row.status == 1).count(),2);
}
#[test]
fn maintenance_uses_its_own_filter_instead_of_hidden_manual_fields() {
    let settings = care();
    let plan = maintenance(json!({"maintenance":true,"only_diamond":false,"quality_min":5,
        "prefer":"power_desc","want_ids":[999999],"block_ids":[10205],"options":settings["dispatch"]}),&settings);
    assert_eq!(plan.effective_minimum(),2);
    assert!(plan.effective_only_diamond());
    assert_eq!(plan.effective_preference(),Preference::PowerAsc);
    assert_eq!(assigned(decide(&plan,&state(vec![order(1,10205,1,&[])]),&basic_roster())).order_bid(),10205);
    assert_eq!(plan.original_row().unwrap()["want_ids"],json!([999999]));
}
