use super::*;

fn fixtures() -> (Value, Value) {
    let sources: Map<String, Value> = SOURCE_HASHES
        .iter()
        .map(|(name, digest)| ((*name).to_owned(), json!(digest)))
        .collect();
    let rules = json!({
        "schema":1,"sourceHashes":sources,
        "elite":{"2":{"1":1,"2":5,"3":10}},
        "fruit":{"1":80,"2":180,"3":280},
        "prayer":{"1":{"1":40,"2":80,"3":140,"4":200},"2":{"1":40,"2":80,"3":140,"4":200}},
        "diamondUnlocks":{
            "holiday":{"44":{"cost":[3,100],"rewards":{
                "1":{"need":50,"items":[[3,100]],"seniorItems":[[27914,50]]},
                "2":{"need":120,"items":[[10001,100]],"seniorItems":[[72004,20]]},
                "3":{"need":220,"items":[[3,200]],"seniorItems":[[3,1000]]}}}},
            "meme":{"cost":[3,150],"rewards":{
                "1":{"need":80,"items":[[72005,15]],"seniorItems":[[39183,10],[72005,60]]},
                "2":{"need":180,"items":[[216001,5]],"seniorItems":[[10403,2],[72005,70]]},
                "3":{"need":280,"items":[[72005,30]],"seniorItems":[[72005,80]]}}},
            "assetFields":{"1":"coin","3":"gold","4":"red_gold","22":"hero_exp"}
        }
    });
    let native = json!({"battlePass":{"44":{"groupId":44,"juniorUnlock":[3,100],"rows":[
        {"group_id":44,"reward_id":1,"activity":50},
        {"group_id":44,"reward_id":2,"activity":120},
        {"group_id":44,"reward_id":3,"activity":220}
    ]}}});
    (rules, native)
}

fn rules() -> Rules {
    let (raw, native) = fixtures();
    Rules::parse_with_native(&raw, &native).unwrap()
}

fn options(raw: Value) -> Options {
    Options::parse(Some(&raw)).unwrap()
}

fn elite() -> Value {
    json!({"period":2,"cur_day":3,"end_time":2000,"lev":2,"rmb_status":0,
           "win_count":0,"list":[]})
}

fn managed(query: u16, junior: u8, senior: u8) -> Value {
    let mut value = json!({"end_time":1185967,"activity":180,"junior_status":junior,
                          "senior_status":senior,"reward_list":[]});
    if query == 29331 {
        value["group_id"] = json!(44);
        value["activity"] = json!(120);
    }
    value
}

fn prayer_group(group: u16, count: u32, awards: &[u32]) -> Value {
    json!({"group_id":group,"free_times":2,"reset_time":9000,"baodi_count":7,
        "lucky_holy_eqm":[{"pos":2,"lucky_holy_eqm":1234},{"pos":1,"lucky_holy_eqm":4321}],
        "all_award_count":count,"do_awards":awards.iter().map(|id|json!({"award_id":id})).collect::<Vec<_>>(),
        "day_count":8,"is_open":1})
}

fn parsed(query: u16, value: Value, rules: &Rules) -> State {
    State::parse(query, value, rules).unwrap()
}

#[test]
fn missing_saved_options_never_inherit_gui_purchase_permission() {
    let saved = Options::parse(None).unwrap();
    assert_eq!(
        saved,
        Options {
            claim: true,
            meme_only: false,
            unlock_profitable: false,
            allow_meme_resources: false,
            max_unlock_cost: 200,
            dry_run: false,
            max_claim: 50
        }
    );
    assert_eq!(saved.queries(), &[24952, 29331, 29620, 25219]);
    assert!(!saved.preview());
    assert_eq!(Options::parse(Some(&json!({}))).unwrap(), saved);
    let zero = options(
        json!({"claim":false,"meme_only":true,"unlock_profitable":false,
        "allow_meme_resources":false,"max_unlock_cost":0,"max_claim":0,"dry_run":false}),
    );
    assert!(zero.preview());
    assert_eq!(zero.queries(), &[29620]);
    assert_eq!(zero.max_unlock_cost, 0);
    assert!(options(json!({"dry_run":true})).preview());
    assert!(options(json!({"max_claim":0})).preview());
    assert!(options(json!({"claim":false})).preview());
    assert_eq!(
        options(json!({"max_unlock_cost":10000,"max_claim":50})).max_claim,
        50
    );
}

#[test]
fn option_types_unknowns_and_numeric_boundaries_refuse_before_queries() {
    for value in [
        Value::Null,
        json!(false),
        json!([]),
        json!({"unknown":true}),
        json!({"claim":1}),
        json!({"meme_only":"false"}),
        json!({"unlock_profitable":0}),
        json!({"allow_meme_resources":null}),
        json!({"dry_run":[]}),
        json!({"max_claim":true}),
        json!({"max_claim":-1}),
        json!({"max_claim":51}),
        json!({"max_claim":1.0}),
        json!({"max_unlock_cost":true}),
        json!({"max_unlock_cost":-1}),
        json!({"max_unlock_cost":10001}),
    ] {
        assert!(Options::parse(Some(&value)).is_err(), "{value}");
    }
}

#[test]
fn bundled_original_export_keeps_all_groups_prices_thresholds_and_asset_names() {
    let raw: Value =
        serde_json::from_str(include_str!("../../../data/battlepass-rules.json")).unwrap();
    let original = Rules::parse(&raw).unwrap();
    assert_eq!(original.holiday.len(), 46);
    assert_eq!(original.holiday[&44].cost, 100);
    assert_eq!(original.holiday[&44].rewards[&2].need, 120);
    assert_eq!(original.holiday[&44].rewards[&2].junior[&10001], 100);
    assert_eq!(original.meme.cost, 150);
    assert_eq!(original.meme.rewards[&1].junior[&72005], 15);
    assert_eq!(original.asset_field(22), Some("hero_exp"));
    assert_eq!(original.asset_field(4), Some("red_gold"));
}

#[test]
fn bad_source_identity_schema_missing_price_unknown_native_groups_and_aliases_refuse() {
    let (raw, native) = fixtures();
    for mutation in [
        "schema",
        "source",
        "missing-source",
        "price",
        "zero-price",
        "cost-kind",
        "missing-tier",
        "alias-group",
        "alias-tier",
        "meme-threshold",
        "asset",
        "zero-need",
        "missing-senior",
    ] {
        let mut changed = raw.clone();
        match mutation {
            "schema" => changed["schema"] = json!(true),
            "source" => changed["sourceHashes"][SOURCE_HASHES[0].0] = json!("changed"),
            "missing-source" => {
                changed["sourceHashes"]
                    .as_object_mut()
                    .unwrap()
                    .remove(SOURCE_HASHES[0].0);
            }
            "price" => changed["diamondUnlocks"]["holiday"]["44"]["cost"] = json!([3, 99]),
            "zero-price" => changed["diamondUnlocks"]["meme"]["cost"] = json!([3, 0]),
            "cost-kind" => changed["diamondUnlocks"]["meme"]["cost"] = json!([4, 150]),
            "missing-tier" => {
                changed["diamondUnlocks"]["holiday"]["44"]["rewards"]
                    .as_object_mut()
                    .unwrap()
                    .remove("1");
            }
            "alias-group" => {
                let group = changed["diamondUnlocks"]["holiday"]["44"].clone();
                changed["diamondUnlocks"]["holiday"]["044"] = group;
            }
            "alias-tier" => changed["elite"]["2"]["01"] = json!(1),
            "meme-threshold" => changed["fruit"]["1"] = json!(79),
            "asset" => changed["diamondUnlocks"]["assetFields"]["3"] = json!("coin"),
            "zero-need" => changed["prayer"]["1"]["1"] = json!(0),
            "missing-senior" => {
                changed["diamondUnlocks"]["meme"]["rewards"]["1"]
                    .as_object_mut()
                    .unwrap()
                    .remove("seniorItems");
            }
            _ => unreachable!(),
        }
        assert!(
            Rules::parse_with_native(&changed, &native).is_err(),
            "{mutation}"
        );
    }
    for mutation in [
        "unknown-group",
        "duplicate-reward",
        "unknown-reward",
        "wrong-group",
        "wrong-price",
    ] {
        let mut changed = native.clone();
        match mutation {
            "unknown-group" => changed["battlePass"]["99"] = changed["battlePass"]["44"].clone(),
            "duplicate-reward" => {
                let tier = changed["battlePass"]["44"]["rows"][0].clone();
                changed["battlePass"]["44"]["rows"]
                    .as_array_mut()
                    .unwrap()
                    .push(tier);
            }
            "unknown-reward" => changed["battlePass"]["44"]["rows"][0]["reward_id"] = json!(99),
            "wrong-group" => changed["battlePass"]["44"]["groupId"] = json!(45),
            "wrong-price" => changed["battlePass"]["44"]["juniorUnlock"] = json!([3, 101]),
            _ => unreachable!(),
        }
        assert!(
            Rules::parse_with_native(&raw, &changed).is_err(),
            "{mutation}"
        );
    }
}

#[test]
fn duplicate_item_lines_sum_but_quantity_overflow_never_wraps() {
    let (mut raw, native) = fixtures();
    raw["diamondUnlocks"]["meme"]["rewards"]["1"]["items"] = json!([[72005, 10], [72005, 5]]);
    assert_eq!(
        Rules::parse_with_native(&raw, &native)
            .unwrap()
            .meme
            .rewards[&1]
            .junior[&72005],
        15
    );
    raw["diamondUnlocks"]["meme"]["rewards"]["1"]["items"] = json!([[72005, u64::MAX], [72005, 1]]);
    assert!(Rules::parse_with_native(&raw, &native).is_err());
    raw["diamondUnlocks"]["meme"]["rewards"]["1"]["items"] = json!([[3, u64::MAX]]);
    raw["diamondUnlocks"]["meme"]["rewards"]["2"]["items"] = json!([[3, 1]]);
    let r = Rules::parse_with_native(&raw, &native).unwrap();
    let state = parsed(29620, managed(29620, 0, 0), &r);
    assert!(plan_unlock(
        &state,
        &r,
        &options(json!({"unlock_profitable":true})),
        50,
        1000
    )
    .is_err());
}

#[test]
fn elite_normalization_and_id_zero_claim_use_level_not_win_count() {
    let r = rules();
    let before = parsed(24952, elite(), &r);
    assert_eq!(before.value()["list"].as_array().unwrap().len(), 3);
    let targets = before.ready(&r, 1000).unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].command(), 24953);
    assert_eq!(targets[0].values(), &json!({"id":0}));
    let after = before.expected_after(&targets[0], &r).unwrap();
    assert_eq!(after.value()["list"][0]["award_status"], 1);
    assert_eq!(after.value()["list"][1]["award_status"], 1);
    assert_eq!(after.value()["list"][2]["award_status"], 0);
    assert_eq!(after.value()["win_count"], 0);
    assert_eq!(after.value()["cur_day"], 3);
    assert!(before.confirm_after(&targets[0], &after, &r, 1).unwrap());
    assert!(after.ready(&r, 1000).unwrap().is_empty());
    assert!(before.ready(&r, 2000).unwrap().is_empty());
}

#[test]
fn elite_owned_paid_track_is_combined_and_unrelated_period_fields_cannot_change() {
    let r = rules();
    let mut raw = elite();
    raw["rmb_status"] = json!(1);
    raw["list"] = json!([{"id":1,"award_status":1,"rmb_award_status":0}]);
    let before = parsed(24952, raw, &r);
    let target = before.ready(&r, 1000).unwrap().remove(0);
    let after = before.expected_after(&target, &r).unwrap();
    assert_eq!(after.value()["list"][0]["rmb_award_status"], 1);
    assert_eq!(after.value()["list"][1]["rmb_award_status"], 1);
    assert_eq!(after.value()["list"][2]["rmb_award_status"], 0);
    for (field, value) in [
        ("cur_day", json!(4)),
        ("win_count", json!(1)),
        ("lev", json!(3)),
        ("end_time", json!(1999)),
    ] {
        let mut changed = after.value().clone();
        changed[field] = value;
        let changed = parsed(24952, changed, &r);
        assert!(
            !before.confirm_after(&target, &changed, &r, 1).unwrap(),
            "{field}"
        );
    }
    let inactive = parsed(
        24952,
        json!({"period":0,"cur_day":0,"end_time":0,"lev":0,
        "rmb_status":0,"win_count":0,"list":[]}),
        &r,
    );
    assert!(inactive.ready(&r, 0).unwrap().is_empty());
}

#[test]
fn all_native_fields_are_required_and_unsigned_flags_are_not_booleans() {
    let r = rules();
    for (query, raw, missing) in [
        (24952, elite(), "cur_day"),
        (29331, managed(29331, 0, 0), "group_id"),
        (29620, managed(29620, 0, 0), "activity"),
        (
            25219,
            json!({"recruit_list":[prayer_group(1,80,&[])]}),
            "recruit_list",
        ),
    ] {
        let mut changed = raw.clone();
        changed.as_object_mut().unwrap().remove(missing);
        assert!(State::parse(query, changed, &r).is_err());
        let mut changed = raw;
        changed["unknown"] = json!(0);
        assert!(State::parse(query, changed, &r).is_err());
    }
    for (field, value) in [
        ("junior_status", json!(true)),
        ("senior_status", json!(2)),
        ("activity", json!(-1)),
        ("end_time", json!(u64::from(u32::MAX) + 1)),
    ] {
        let mut changed = managed(29620, 0, 0);
        changed[field] = value;
        assert!(State::parse(29620, changed, &r).is_err());
    }
    let mut prayer = prayer_group(1, 80, &[]);
    prayer.as_object_mut().unwrap().remove("baodi_count");
    assert!(State::parse(25219, json!({"recruit_list":[prayer]}), &r).is_err());
    assert!(State::parse(29332, json!({}), &r).is_err());
}

#[test]
fn unknown_duplicate_or_locked_claimed_tiers_and_groups_refuse() {
    let r = rules();
    for rows in [
        json!([{"reward_id":99,"status1":0,"status2":0}]),
        json!([{"reward_id":1,"status1":0,"status2":0},{"reward_id":1,"status1":0,"status2":0}]),
        json!([{"reward_id":1,"status1":1,"status2":0}]),
        json!([{"reward_id":1,"status1":0,"status2":1}]),
        json!([{"reward_id":1,"status1":true,"status2":0}]),
    ] {
        let mut raw = managed(29620, 0, 0);
        raw["reward_list"] = rows;
        assert!(State::parse(29620, raw, &r).is_err());
    }
    let mut raw = managed(29331, 0, 0);
    raw["group_id"] = json!(99);
    assert!(State::parse(29331, raw, &r).is_err());
    let mut raw = elite();
    raw["list"] = json!([{"id":1,"award_status":0,"rmb_award_status":1}]);
    assert!(State::parse(24952, raw, &r).is_err());
    for rows in [
        json!([{"id":99,"award_status":0,"rmb_award_status":0}]),
        json!([{"id":1,"award_status":0,"rmb_award_status":0},
               {"id":1,"award_status":0,"rmb_award_status":0}]),
    ] {
        let mut raw = elite();
        raw["list"] = rows;
        assert!(State::parse(24952, raw, &r).is_err());
    }
    for groups in [
        vec![prayer_group(1, 80, &[]), prayer_group(1, 80, &[])],
        vec![prayer_group(99, 80, &[])],
        vec![prayer_group(1, 80, &[1, 1])],
        vec![prayer_group(1, 80, &[99])],
    ] {
        assert!(State::parse(25219, json!({"recruit_list":groups}), &r).is_err());
    }
    let mut duplicate_wish = prayer_group(1, 80, &[]);
    let row = duplicate_wish["lucky_holy_eqm"][0].clone();
    duplicate_wish["lucky_holy_eqm"]
        .as_array_mut()
        .unwrap()
        .push(row);
    assert!(State::parse(25219, json!({"recruit_list":[duplicate_wish]}), &r).is_err());
}

#[test]
fn inactive_and_expired_holiday_are_query_only_not_missing_free_prices() {
    let r = rules();
    let mut raw = managed(29331, 0, 0);
    raw["group_id"] = json!(0);
    let inactive = parsed(29331, raw.clone(), &r);
    assert!(inactive.ready(&r, 1000).unwrap().is_empty());
    let enabled = options(json!({"unlock_profitable":true,"allow_meme_resources":true}));
    assert!(plan_unlock(&inactive, &r, &enabled, 50, 1000)
        .unwrap()
        .is_none());
    assert!(plan_claim(&inactive, &r, &enabled, 50, 1000)
        .unwrap()
        .is_none());
    raw["reward_list"] = json!([{"reward_id":1,"status1":0,"status2":0}]);
    assert!(State::parse(29331, raw, &r).is_err());
    let mut raw = managed(29331, 1, 0);
    raw["end_time"] = json!(0);
    assert!(parsed(29331, raw, &r).ready(&r, 1000).unwrap().is_empty());
}

#[test]
fn full_observation_countdown_includes_inventory_not_only_one_second_request() {
    let r = rules();
    let before = parsed(29620, managed(29620, 1, 0), &r);
    let target = before.ready(&r, 1000).unwrap().remove(0);
    let mut raw = before.expected_after(&target, &r).unwrap().value().clone();
    raw["end_time"] = json!(1185962);
    let after = parsed(29620, raw.clone(), &r);
    assert!(!before.confirm_after(&target, &after, &r, 1).unwrap());
    assert!(before.confirm_after(&target, &after, &r, 5).unwrap());
    for remaining in [0, 1185970, 1185900] {
        raw["end_time"] = json!(remaining);
        let changed = parsed(29620, raw.clone(), &r);
        assert!(!before.confirm_after(&target, &changed, &r, 5).unwrap());
    }
    raw["end_time"] = json!(1185962);
    raw["activity"] = json!(181);
    assert!(!before
        .confirm_after(&target, &parsed(29620, raw, &r), &r, 5)
        .unwrap());
    assert!(before.confirm_after(&target, &after, &r, u64::MAX).is_err());
    assert!(before.ready(&r, u64::MAX).is_err());
}

#[test]
fn holiday_unlock_requires_reachable_junior_gain_not_senior_or_future_rewards() {
    let r = rules();
    let enabled = options(json!({"unlock_profitable":true}));
    let mut raw = managed(29331, 0, 1);
    raw["activity"] = json!(50);
    let equal = parsed(29331, raw.clone(), &r);
    assert!(plan_unlock(&equal, &r, &enabled, 50, 1000)
        .unwrap()
        .is_none());
    raw["activity"] = json!(49);
    assert!(
        plan_unlock(&parsed(29331, raw.clone(), &r), &r, &enabled, 50, 1000)
            .unwrap()
            .is_none()
    );
    raw["activity"] = json!(120);
    let before = parsed(29331, raw, &r);
    let plan = plan_unlock(&before, &r, &enabled, 50, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(plan.policy, Policy::ImmediateDiamondReturn);
    assert_eq!(plan.reward_ids, vec![1, 2]);
    assert_eq!(plan.cost, 100);
    assert_eq!(plan.diamond_return, 100);
    assert_eq!(
        plan.items,
        BTreeMap::from([(3, 100), (10001, 100), (27914, 50), (72004, 20)])
    );
    assert!(plan.tracks.iter().all(|track| track.junior && track.senior));
    assert_eq!(
        plan.activation.as_ref().unwrap().values(),
        &json!({"group_id":44})
    );
    assert!(plan_unlock(&before, &r, &enabled, 1, 1000)
        .unwrap()
        .is_none());
    assert!(plan_unlock(
        &before,
        &r,
        &options(json!({"unlock_profitable":true,"max_unlock_cost":99})),
        50,
        1000
    )
    .unwrap()
    .is_none());
    assert!(
        plan_unlock(&before, &r, &Options::parse(None).unwrap(), 50, 1000)
            .unwrap()
            .is_none()
    );
}

#[test]
fn activation_has_exact_native_transition_and_keeps_both_reward_tracks_unchanged() {
    let r = rules();
    let before = parsed(29331, managed(29331, 0, 1), &r);
    let plan = plan_unlock(
        &before,
        &r,
        &options(json!({"unlock_profitable":true})),
        50,
        1000,
    )
    .unwrap()
    .unwrap();
    let target = plan.activation.unwrap();
    assert_eq!(target.command(), 29332);
    let expected = before.expected_after(&target, &r).unwrap();
    assert_eq!(expected.value()["junior_status"], 1);
    assert_eq!(
        expected.value()["reward_list"],
        before.value()["reward_list"]
    );
    let mut raw = expected.value().clone();
    raw["end_time"] = json!(1185962);
    assert!(before
        .confirm_after(&target, &parsed(29331, raw.clone(), &r), &r, 5)
        .unwrap());
    raw["reward_list"][0]["status1"] = json!(1);
    assert!(!before
        .confirm_after(&target, &parsed(29331, raw, &r), &r, 5)
        .unwrap());
    assert!(expected.expected_after(&target, &r).is_err());
}

#[test]
fn meme_resources_require_distinct_explicit_policy_and_never_claim_diamond_profit() {
    let r = rules();
    let before = parsed(29620, managed(29620, 0, 0), &r);
    for raw in [
        json!({}),
        json!({"allow_meme_resources":true}),
        json!({"unlock_profitable":true}),
    ] {
        assert!(plan_unlock(&before, &r, &options(raw), 50, 1000)
            .unwrap()
            .is_none());
    }
    let enabled = options(json!({"unlock_profitable":true,"allow_meme_resources":true}));
    let plan = plan_unlock(&before, &r, &enabled, 50, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(plan.policy, Policy::UserAuthorizedMemeResources);
    assert_eq!(plan.cost, 150);
    assert_eq!(plan.diamond_return, 0);
    assert_eq!(plan.items, BTreeMap::from([(72005, 15), (216001, 5)]));
    assert_eq!(plan.activation.as_ref().unwrap().command(), 29621);
    assert_eq!(plan.activation.as_ref().unwrap().values(), &json!({}));
    assert!(plan_unlock(&before, &r, &enabled, 1, 1000)
        .unwrap()
        .is_none());
    assert!(!plan.can_afford(0, 149).unwrap());
    assert!(plan.can_afford(50, 100).unwrap());
    assert!(plan.can_afford(0, 150).unwrap());
    assert!(plan.can_afford(u64::MAX, 1).is_err());
}

#[test]
fn owned_claims_ignore_purchase_switch_and_zero_cost_budget_but_respect_remaining_claims() {
    let r = rules();
    let saved = options(json!({"unlock_profitable":false,"max_unlock_cost":0,"max_claim":2}));
    for query in [29331, 29620] {
        let before = parsed(query, managed(query, 0, 1), &r);
        assert!(plan_unlock(&before, &r, &saved, 2, 1000).unwrap().is_none());
        let plan = plan_claim(&before, &r, &saved, 1, 1000).unwrap().unwrap();
        assert_eq!(plan.cost, 0);
        assert_eq!(plan.policy, Policy::AlreadyOwnedTracks);
        assert_eq!(plan.reward_ids, vec![1]);
        assert!(!plan.tracks[0].junior && plan.tracks[0].senior);
        assert!(plan.activation.is_none());
        assert!(plan_claim(&before, &r, &saved, 0, 1000).unwrap().is_none());
        assert!(plan_claim(&before, &r, &saved, 3, 1000).is_err());
    }
}

#[test]
fn one_native_claim_combines_missing_tracks_without_counting_paid_junior_refund_again() {
    let r = rules();
    let mut raw = managed(29331, 1, 1);
    raw["reward_list"] = json!([
        {"reward_id":1,"status1":1,"status2":0},{"reward_id":2,"status1":0,"status2":1}]);
    let before = parsed(29331, raw, &r);
    let plan = plan_claim(&before, &r, &Options::parse(None).unwrap(), 50, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(plan.reward_ids, vec![1, 2]);
    assert_eq!(plan.diamond_return, 0);
    assert_eq!(plan.items, BTreeMap::from([(10001, 100), (27914, 50)]));
    assert!(!plan.tracks[0].junior && plan.tracks[0].senior);
    assert!(plan.tracks[1].junior && !plan.tracks[1].senior);
    let target = before.ready(&r, 1000).unwrap().remove(0);
    let first = before.expected_after(&target, &r).unwrap();
    assert_eq!(target.command(), 29333);
    assert_eq!(target.values(), &json!({"group_id":44,"reward_id":1}));
    assert_eq!(
        first.claimed_tracks().unwrap(),
        ClaimedTracks {
            junior: vec![1],
            senior: vec![1, 2]
        }
    );
    assert!(first.expected_after(&target, &r).is_err());
    let next = plan_claim(&first, &r, &Options::parse(None).unwrap(), 49, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(next.reward_ids, vec![2]);
    assert_eq!(next.items, BTreeMap::from([(10001, 100)]));
}

#[test]
fn newly_owned_senior_lower_tiers_require_only_their_new_track_delivery() {
    let r = rules();
    let mut raw = managed(29620, 1, 1);
    raw["reward_list"] = json!([
        {"reward_id":1,"status1":1,"status2":0},{"reward_id":2,"status1":1,"status2":0}]);
    let before = parsed(29620, raw, &r);
    let plan = plan_claim(&before, &r, &Options::parse(None).unwrap(), 50, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(plan.reward_ids, vec![1, 2]);
    assert_eq!(plan.diamond_return, 0);
    assert!(plan
        .tracks
        .iter()
        .all(|track| !track.junior && track.senior));
    assert_eq!(
        plan.items,
        BTreeMap::from([(39183, 10), (72005, 130), (10403, 2)])
    );
    assert_eq!(
        before.claimed_tracks().unwrap(),
        ClaimedTracks {
            junior: vec![1, 2],
            senior: vec![]
        }
    );
}

#[test]
fn prayer_preserves_all_native_fields_and_rolls_exactly_one_completed_cycle() {
    let r = rules();
    let first = prayer_group(1, 208, &[3, 1, 2]);
    let second = prayer_group(2, 40, &[]);
    let before = parsed(25219, json!({"recruit_list":[second.clone(),first]}), &r);
    assert_eq!(before.value()["recruit_list"][0]["group_id"], 1);
    let target = before.ready(&r, 1000).unwrap().remove(0);
    assert_eq!(target.command(), 25231);
    assert_eq!(target.values(), &json!({"group_id":1,"id":4}));
    assert_eq!(target.identity().prayer_count, Some(208));
    let after = before.expected_after(&target, &r).unwrap();
    let group = &after.value()["recruit_list"][0];
    assert_eq!(group["all_award_count"], 8);
    assert_eq!(group["do_awards"], json!([]));
    assert_eq!(group["free_times"], 2);
    assert_eq!(group["baodi_count"], 7);
    assert_eq!(
        group["lucky_holy_eqm"],
        prayer_group(1, 0, &[])["lucky_holy_eqm"]
    );
    assert_eq!(after.value()["recruit_list"][1], second);
    assert!(before.confirm_after(&target, &after, &r, 1).unwrap());
    let mut wrong = after.value().clone();
    wrong["recruit_list"][0]["all_award_count"] = json!(9);
    assert!(!before
        .confirm_after(&target, &parsed(25219, wrong, &r), &r, 1)
        .unwrap());
}

#[test]
fn prayer_extra_count_reuses_next_cycle_identity_never_original_target() {
    let r = rules();
    let mut state = parsed(25219, json!({"recruit_list":[prayer_group(1,240,&[])]}), &r);
    let original = state.ready(&r, 1000).unwrap().remove(0);
    for id in 1..=4 {
        let target = state.ready(&r, 1000).unwrap().remove(0);
        assert_eq!(target.identity().reward_id, id);
        assert_eq!(target.identity().prayer_count, Some(240));
        state = state.expected_after(&target, &r).unwrap();
    }
    let next = state.ready(&r, 1000).unwrap().remove(0);
    assert_eq!(next.identity().reward_id, 1);
    assert_eq!(next.identity().prayer_count, Some(40));
    assert_ne!(next.identity(), original.identity());
    assert!(state.expected_after(&original, &r).is_err());
    assert_eq!(state.value()["recruit_list"][0]["all_award_count"], 40);
}

#[test]
fn incomplete_prayer_claim_set_does_not_roll_and_closed_group_does_not_claim() {
    let r = rules();
    let before = parsed(
        25219,
        json!({"recruit_list":[prayer_group(1,208,&[1,2])]}),
        &r,
    );
    let target = before
        .ready(&r, 1000)
        .unwrap()
        .into_iter()
        .find(|target| target.identity().reward_id == 4)
        .unwrap();
    let after = before.expected_after(&target, &r).unwrap();
    assert_eq!(after.value()["recruit_list"][0]["all_award_count"], 208);
    assert_eq!(
        after.value()["recruit_list"][0]["do_awards"],
        json!([
        {"award_id":1},{"award_id":2},{"award_id":4}])
    );
    let mut closed = prayer_group(1, 240, &[]);
    closed["is_open"] = json!(0);
    assert!(parsed(25219, json!({"recruit_list":[closed]}), &r)
        .ready(&r, 1000)
        .unwrap()
        .is_empty());
    let mut changed = after.value().clone();
    changed["recruit_list"][0]["day_count"] = json!(9);
    assert!(!before
        .confirm_after(&target, &parsed(25219, changed, &r), &r, 1)
        .unwrap());
}

#[test]
fn all_six_mutation_replies_need_exact_typed_flag_one_and_message() {
    for command in [24953, 29332, 29333, 29621, 29622, 25231] {
        confirmed_ack(command, &json!({"flag":1,"msg":""})).unwrap();
        for raw in [
            json!({"flag":true,"msg":""}),
            json!({"code":1,"msg":""}),
            json!({"flag":0,"msg":"no"}),
            json!({"flag":2,"msg":""}),
            json!({"flag":1}),
            json!({"flag":1,"msg":1}),
            json!({"flag":1,"msg":"","unknown":0}),
        ] {
            assert!(confirmed_ack(command, &raw).is_err(), "{command}:{raw}");
        }
    }
    assert!(confirmed_ack(25217, &json!({"flag":1,"msg":""})).is_err());
}
