use super::*;
use crate::codec;

fn codec() -> Codec {
    Codec::new(crate::PROTOCOL).unwrap()
}

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
        sequence,
    }
}

fn rules() -> StonedunRules {
    StonedunRules::bundled().unwrap()
}

#[test]
fn stonedun24_bundled_rules_share_only_the_original_validated_immutable_table() {
    let first = rules();
    let second = rules();
    assert!(std::sync::Arc::ptr_eq(&first.table, &second.table));
    let independent = StonedunRules::from_json(RULES).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first.table, &independent.table));
    assert_eq!(first.order(), independent.order());
    assert_eq!(first.contract_sha256(), RULES_SHA256);
    for kind in ORDER {
        for index in 1..=9 {
            assert_eq!(first.attempt(kind,index), independent.attempt(kind,index));
        }
    }
}

#[test]
fn stonedun24_warmed_bundle_does_not_accept_changed_rules_or_skip_native_validation() {
    let original = rules();
    let mut changed: Value = serde_json::from_str(RULES).unwrap();
    changed["free"] = json!(3);
    assert!(StonedunRules::from_json(&changed.to_string()).is_err());
    let invalid: RulesExport = serde_json::from_value(changed).unwrap();
    assert!(StonedunRules::validate(invalid).is_err());
    let current = rules();
    assert!(std::sync::Arc::ptr_eq(&original.table, &current.table));
    assert_eq!(current.free_attempts(), 2);
}

fn normalized() -> Value {
    json!({
        "star_full": true, "clear_free": true, "sweep": true,
        "do_challenge": true, "max_sweep": 6, "dun_id": 1, "dry_run": false
    })
}

fn options(overrides: Value) -> StonedunOptions {
    let mut values = normalized();
    values.as_object_mut().unwrap().extend(overrides.as_object().unwrap().clone());
    StonedunOptions::parse_normalized(&values).unwrap()
}

fn planner(overrides: Value) -> StonedunPlanner {
    StonedunPlanner::new(rules(), options(overrides))
}

fn state_value(used: &[(u8, u8)], passed: &[u32]) -> Value {
    json!({
        "list": used.iter().map(|(kind, count)| json!({"type": kind, "day_num": count}))
            .collect::<Vec<_>>(),
        "pass_list": passed.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()
    })
}

fn state(used: &[(u8, u8)], passed: &[u32], sequence: u64) -> StonedunState {
    let codec = codec();
    StonedunState::from_packet(
        &codec, &packet(&codec, sequence, 13030, state_value(used, passed)), &rules(), None,
    ).unwrap()
}

fn all_used(count: u8) -> Vec<(u8, u8)> {
    (1..=6).map(|kind| (kind, count)).collect()
}

fn stats(level: u32, vip: u32, max_power: u32) -> StonedunStats {
    let codec = codec();
    let role = packet(&codec, 2, 10301, json!({
        "rid": 7, "srv_id": "ns_300", "name": "StonedunFixture",
        "lev": level, "vip_lev": vip, "power": 1, "max_power": max_power
    }));
    StonedunStats::from_packets(&codec, &role, None).unwrap()
}

fn idle(value: u8) -> StonedunCombatState {
    let codec = codec();
    StonedunCombatState::from_packet(
        &codec, &packet(&codec, 3, 20030, json!({"is_in_combat": value})),
    ).unwrap()
}

fn proposal(
    planner: &StonedunPlanner, state: &StonedunState, stats: &StonedunStats,
    kind: u8, round: u8,
) -> StonedunProposal {
    match planner.plan_kind(state, stats, Some(&idle(0)), kind, round).unwrap() {
        StonedunNext::Proposal(value) => *value,
        value => panic!("expected a pure proposal, got {value:?}"),
    }
}

fn ack(command: u16, id: u32, sequence: u64, code: u8) -> StonedunAck {
    let codec = codec();
    let value = if command == 13032 {
        json!({"code": code, "msg": "", "id": id})
    } else {
        json!({"code": code, "msg": ""})
    };
    StonedunAck::from_packet(&codec, &packet(&codec, sequence, command, value)).unwrap()
}

fn battle(sequence: u64, result: u8) -> StonedunBattle {
    let codec = codec();
    StonedunBattle::from_packet(
        &codec, &packet(&codec, sequence, 20006, json!({"combat_type": 14, "result": result})),
    ).unwrap()
}

#[test]
fn pinned_rules_match_every_native_kind_name_activation_and_order() {
    let rules = rules();
    assert_eq!(rules.order(), [1, 4, 2, 3, 5, 6]);
    assert_eq!(rules.contract_sha256(), digest(RULES.as_bytes()));
    for (kind, level, name, native_name) in [
        (1, 15, "\u{91d1}\u{5e63}\u{526f}\u{672c}", "\u{91d1}\u{5e63}\u{65e5}\u{5e38}"),
        (4, 17, "\u{7d93}\u{9a57}\u{526f}\u{672c}", "\u{7d93}\u{9a57}\u{65e5}\u{5e38}"),
        (2, 18, "\u{5925}\u{4f34}\u{526f}\u{672c}", "\u{5925}\u{4f34}\u{65e5}\u{5e38}"),
        (3, 20, "\u{661f}\u{8266}\u{526f}\u{672c}", "\u{661f}\u{8266}\u{65e5}\u{5e38}"),
        (5, 70, "\u{82af}\u{7247}\u{526f}\u{672c}", "\u{82af}\u{7247}\u{65e5}\u{5e38}"),
        (6, 26, "\u{661f}\u{795e}\u{526f}\u{672c}", "\u{661f}\u{795e}\u{526f}\u{672c}"),
    ] {
        assert_eq!(rules.activation_level(kind).unwrap(), level);
        assert_eq!(rules.name(kind).unwrap(), name);
        assert_eq!(rules.native_name(kind).unwrap(), native_name);
    }
    assert!(rules.activation_level(0).is_err());
    assert!(rules.name(7).is_err());
}

#[test]
fn pinned_rules_contain_all_fifty_four_exact_native_stage_rows() {
    let rules = rules();
    let rows = [
        (1, 100, [1000, 40000, 70000, 110000, 170000, 280000, 430000, 600000, 760000]),
        (4, 200, [1000, 46000, 85000, 145000, 180000, 300000, 450000, 680000, 830000]),
        (2, 300, [1000, 60000, 92000, 150000, 190000, 340000, 500000, 760000, 950000]),
        (3, 400, [1000, 50000, 90000, 155000, 186000, 315000, 465000, 720000, 880000]),
        (5, 500, [60000, 90000, 150000, 230000, 320000, 500000, 760000, 1050000, 1350000]),
        (6, 600, [1000, 60000, 92000, 150000, 190000, 340000, 500000, 760000, 950000]),
    ];
    let mut count = 0;
    for (kind, base, powers) in rows {
        for (offset, expected_power) in powers.into_iter().enumerate() {
            let id = base + offset as u32 + 1;
            let stage = rules.stage(id).unwrap();
            assert_eq!(stage.id(), id);
            assert_eq!(stage.kind(), kind);
            assert_eq!(stage.difficulty, offset as u32 + 1);
            assert_eq!(stage.predecessor(), if offset == 0 { 0 } else { id - 1 });
            assert_eq!(stage.minimum_max_power(), expected_power);
            let level = match kind {
                5 => 70 + offset as u32 * 5,
                6 => 26 + offset as u32 * 2,
                _ => 1,
            };
            assert_eq!(stage.minimum_level(), level);
            count += 1;
        }
    }
    assert_eq!(count, 54);
    assert!(rules.stage(0).is_none());
    assert!(rules.stage(610).is_none());
}

#[test]
fn pinned_rules_keep_every_native_attempt_vip_and_cost_without_using_hook_cost() {
    let rules = rules();
    for kind in 1..=6 {
        for index in 1..=9 {
            let row = rules.attempt(kind, index).unwrap();
            assert_eq!(row.minimum_vip(), [0, 0, 1, 3, 5, 7, 9, 11, 13][usize::from(index - 1)]);
            assert_eq!(row.cost(), if index <= 2 { 0 } else if kind <= 4 { 50 } else { 100 });
        }
        assert!(rules.attempt(kind, 0).is_none());
        assert!(rules.attempt(kind, 10).is_none());
    }
}

#[test]
fn rule_pin_rejects_whitespace_and_price_edits_before_loading() {
    assert!(StonedunRules::from_json(&(RULES.to_owned() + "\n")).is_err());
    let changed = RULES.replacen("\"cost\": 100", "\"cost\": 0", 1);
    assert!(StonedunRules::from_json(&changed).is_err());
}

#[test]
fn rules_reject_missing_kinds_attempts_invalid_unlocks_and_stage_graphs() {
    let original: Value = serde_json::from_str(RULES).unwrap();
    for mutation in 0..12 {
        let mut value = original.clone();
        match mutation {
            0 => value["schema"] = json!(2),
            1 => value["free"] = json!(3),
            2 => value["order"] = json!([1, 2, 3, 4, 5, 6]),
            3 => { value["types"].as_object_mut().unwrap().remove("6"); }
            4 => value["types"]["6"]["activate"] = json!([["vip", 26]]),
            5 => { value["types"]["6"]["attempts"].as_object_mut().unwrap().remove("4"); }
            6 => value["types"]["1"]["attempts"]["1"]["cost"] = json!(1),
            7 => value["types"]["6"]["attempts"]["3"]["vip"] = json!(0),
            8 => value["types"]["6"]["stages"]["601"]["dun_type"] = json!(1),
            9 => value["types"]["6"]["stages"]["601"]["id"] = json!(101),
            10 => value["types"]["6"]["stages"]["601"]["pre_id"] = json!(609),
            11 => value["types"]["6"]["stages"]["602"]["pre_id"] = json!(699),
            _ => unreachable!(),
        }
        let export: RulesExport = serde_json::from_value(value).unwrap();
        assert!(StonedunRules::validate(export).is_err(), "mutation {mutation}");
    }
}

#[test]
fn raw_runtime_defaults_and_normalized_defaults_are_explicitly_distinct() {
    let direct = StonedunOptions::parse(None).unwrap();
    assert!(!direct.star_full());
    assert!(!direct.clear_free());
    assert_eq!(direct.max_sweep, 6);
    assert_eq!(direct.dun_id, 1);
    assert_eq!(direct.wait_seconds(), 60);
    assert!(direct.sweep && direct.do_challenge);
    assert!(!direct.dry_run);
    let normalized_options = StonedunOptions::parse_normalized(&normalized()).unwrap();
    assert!(normalized_options.star_full());
    assert!(normalized_options.clear_free());
    assert_eq!(normalized_options.selected_kinds(), ORDER);
    for key in NORMALIZED_FIELDS {
        let mut row = normalized();
        row.as_object_mut().unwrap().remove(key);
        assert!(StonedunOptions::parse_normalized(&row).is_err());
    }
}

#[test]
fn normalized_contract_matches_original_current_settings_defaults() {
    let contract: Value = serde_json::from_str(crate::settings::CONTRACT).unwrap();
    let fields = contract["params"]["stonedun"]["fields"].as_array().unwrap();
    let row: Map<String, Value> = fields.iter()
        .map(|field| (field["name"].as_str().unwrap().to_owned(), field["default"].clone()))
        .collect();
    let parsed = StonedunOptions::parse_normalized(&Value::Object(row.clone())).unwrap();
    assert_eq!(row, normalized().as_object().unwrap().clone());
    for (key, value) in row {
        assert_eq!(parsed.saved_values()[key], value);
    }
}

#[test]
fn options_preserve_zero_false_advanced_types_and_unknown_retained_fields() {
    let value = json!({
        "max_sweep": 0, "dun_id": 1, "wait_seconds": 180, "types": [6, 4, 1],
        "sweep": false, "do_challenge": false, "dry_run": false,
        "clear_free": false, "star_full": false, "future_paid": {"enabled": true}
    });
    let parsed = StonedunOptions::parse_normalized(&value).unwrap();
    assert_eq!(parsed.saved_values(), value);
    assert_eq!(parsed.selected_kinds(), [1, 4, 6]);
    assert_eq!(parsed.wait_seconds(), 180);
    assert!(parsed.non_consuming());
    let only_unknown = StonedunOptions::parse(Some(&json!({"paid": true, "max_buy": 100}))).unwrap();
    assert!(!only_unknown.star_full());
    assert_eq!(only_unknown.retained, json!({"paid": true, "max_buy": 100}).as_object().unwrap().clone());
}

#[test]
fn options_reject_boolean_float_string_null_negative_and_out_of_range_numbers() {
    for key in ["max_sweep", "dun_id", "wait_seconds"] {
        for invalid in [json!(true), json!(1.0), json!("1"), Value::Null, json!(-1), json!(u64::MAX)] {
            let mut row = normalized();
            row[key] = invalid;
            assert!(StonedunOptions::parse_normalized(&row).is_err(), "{row}");
        }
    }
    for invalid in [
        json!({"max_sweep": 13}), json!({"dun_id": 0}), json!({"dun_id": 2}),
        json!({"wait_seconds": 0}), json!({"wait_seconds": 181}),
    ] {
        let mut row = normalized();
        row.as_object_mut().unwrap().extend(invalid.as_object().unwrap().clone());
        assert!(StonedunOptions::parse_normalized(&row).is_err(), "{row}");
    }
    assert_eq!(options(json!({"max_sweep": 12, "wait_seconds": 1})).max_sweep, 12);
}

#[test]
fn options_require_actual_booleans_and_unique_integer_kind_filter() {
    for key in ["sweep", "do_challenge", "dry_run", "clear_free", "star_full"] {
        for invalid in [json!(0), json!("true"), Value::Null, json!([])] {
            let mut row = normalized();
            row[key] = invalid;
            assert!(StonedunOptions::parse_normalized(&row).is_err(), "{row}");
        }
    }
    for invalid in [json!(1), json!({}), json!([1, 1]), json!([0]), json!([7]),
        json!([true]), json!([1.0]), json!(["1"]), json!([null])] {
        assert!(StonedunOptions::parse(Some(&json!({"types": invalid}))).is_err());
    }
    assert_eq!(options(json!({"types": []})).selected_kinds(), Vec::<u8>::new());
    assert_eq!(options(json!({"types": null})).selected_kinds(), ORDER);
    for row in [Value::Null, json!([]), json!(1)] {
        assert!(StonedunOptions::parse(Some(&row)).is_err());
    }
}

#[test]
fn canonical_reads_only_stonedun_and_does_not_turn_alias_or_other_row_into_permission() {
    let value = json!({"stonedun": normalized(), "fx_stonedun": {"star_full": false}, "other": true});
    let before = value.clone();
    assert!(StonedunOptions::canonical(&value).unwrap().star_full());
    assert_eq!(before, value);
    assert!(StonedunOptions::canonical(&json!({"fx_stonedun": normalized()})).is_err());
    assert!(StonedunOptions::canonical(&json!({"stonedun": {"star_full": true}})).is_err());
}

#[test]
fn state_normalizes_order_without_losing_full_native_evidence() {
    let first = state(&[(6, 2), (1, 1)], &[609, 101], 1);
    let second = state(&[(1, 1), (6, 2)], &[101, 609], 4);
    assert!(first.same_state(&second));
    assert_eq!(first.used(1), Some(1));
    assert_eq!(first.used(2), None);
    assert!(first.passed(609));
    assert!(!first.passed(608));
    assert_eq!(first.evidence()["native13030"]["sequence"], 1);
}

#[test]
fn state_rejects_unknown_duplicate_kind_unknown_duplicate_pass_and_native_overquota() {
    let codec = codec();
    for value in [
        state_value(&[(0, 0)], &[]), state_value(&[(7, 0)], &[]),
        state_value(&[(1, 0), (1, 0)], &[]), state_value(&[(6, 10)], &[]),
        state_value(&[(1, 0)], &[0]), state_value(&[(1, 0)], &[999]),
        state_value(&[(1, 0)], &[101, 101]),
    ] {
        let packet = packet(&codec, 1, 13030, value);
        assert!(StonedunState::from_packet(&codec, &packet, &rules(), None).is_err());
    }
    assert_eq!(state(&[(6, 9)], &[], 1).used(6), Some(9));
}

#[test]
fn state_schema_rejects_missing_fields_extra_fields_and_wrong_json_types() {
    for value in [
        json!({}), json!({"list": []}), json!({"pass_list": []}),
        json!({"list": [], "pass_list": [], "extra": 1}),
        json!({"list": [{"type": 1}], "pass_list": []}),
        json!({"list": [{"type": 1, "day_num": 0, "extra": 1}], "pass_list": []}),
        json!({"list": [{"type": true, "day_num": 0}], "pass_list": []}),
        json!({"list": [{"type": 1, "day_num": 1.0}], "pass_list": []}),
        json!({"list": [{"type": 1, "day_num": -1}], "pass_list": []}),
        json!({"list": [], "pass_list": [{"id": "101"}]}),
        json!({"list": [], "pass_list": [{"id": 101, "extra": 1}]}),
    ] {
        assert!(serde_json::from_value::<StateReply>(value.clone()).is_err(), "{value}");
    }
}

#[test]
fn missing_unlocked_kinds_refuse_for_every_native_activation_boundary() {
    let rules = rules();
    for kind in ORDER {
        let level = rules.activation_level(kind).unwrap();
        let available: Vec<_> = ORDER.into_iter().filter(|candidate| {
            *candidate != kind && rules.activation_level(*candidate).unwrap() <= level
        }).map(|candidate| (candidate, 0)).collect();
        let missing = state(&available, &[], 1);
        assert_eq!(missing.validate_unlocked(&rules, level), Err(StonedunError::MissingKind(kind)));
        let mut complete = available;
        complete.push((kind, 0));
        assert!(state(&complete, &[], 1).validate_unlocked(&rules, level).is_ok());
    }
    assert!(state(&[], &[], 1).validate_unlocked(&rules, 14).is_ok());
    assert!(state(&[], &[], 1).validate_unlocked(&rules, 0).is_err());
}

#[test]
fn state_can_validate_known_level_at_native_parse_time() {
    let codec = codec();
    let packet = packet(&codec, 1, 13030, state_value(&[(1, 0)], &[]));
    assert!(StonedunState::from_packet(&codec, &packet, &rules(), Some(16)).is_ok());
    assert_eq!(
        StonedunState::from_packet(&codec, &packet, &rules(), Some(17)).unwrap_err(),
        StonedunError::MissingKind(4)
    );
}

#[test]
fn typed_state_rejects_wrong_command_zero_sequence_body_tail_and_data_tampering() {
    let codec = codec();
    let valid = packet(&codec, 1, 13030, state_value(&all_used(0), &[]));
    let mut changed = valid.clone();
    changed.sequence = 0;
    assert!(StonedunState::from_packet(&codec, &changed, &rules(), None).is_err());
    let mut changed = valid.clone();
    changed.command = 13031;
    assert!(StonedunState::from_packet(&codec, &changed, &rules(), None).is_err());
    let mut changed = valid.clone();
    changed.data.as_mut().unwrap()["list"][0]["day_num"] = json!(1);
    assert!(StonedunState::from_packet(&codec, &changed, &rules(), None).is_err());
    let mut changed = valid.clone();
    changed.tail = vec![0].into();
    assert!(StonedunState::from_packet(&codec, &changed, &rules(), None).is_err());
    let mut changed = valid.clone();
    changed.body = vec![0].into();
    assert!(StonedunState::from_packet(&codec, &changed, &rules(), None).is_err());
    let mut changed = valid;
    changed.data = None;
    assert!(StonedunState::from_packet(&codec, &changed, &rules(), None).is_err());
}

#[test]
fn stats_use_native_maximum_power_and_not_current_power_or_partner_sum() {
    let codec = codec();
    let role = packet(&codec, 2, 10301, json!({
        "rid": 7, "srv_id": "ns_300", "name": "StonedunFixture",
        "lev": 80, "vip_lev": 13, "power": 9999999, "max_power": 1000
    }));
    let base = StonedunStats::from_packets(&codec, &role, None).unwrap();
    assert_eq!(base.max_power(), 1000);
    let native = packet(&codec, 3, 10306, json!({"power": 1, "max_power": 70000}));
    let pushed = StonedunStats::from_packets(&codec, &role, Some(&native)).unwrap();
    assert_eq!((pushed.level(), pushed.vip(), pushed.max_power()), (80, 13, 70000));
    let mut malformed = native;
    malformed.body = vec![0].into();
    assert!(StonedunStats::from_packets(&codec, &role, Some(&malformed)).is_err());
}

#[test]
fn stats_reject_zero_level_missing_native_identity_and_wrong_power_command() {
    let codec = codec();
    for value in [
        json!({"rid": 7, "srv_id": "ns_300", "name": "Fixture", "lev": 0}),
        json!({"rid": 0, "srv_id": "ns_300", "name": "Fixture", "lev": 80}),
        json!({"rid": 7, "srv_id": "", "name": "Fixture", "lev": 80}),
        json!({"rid": 7, "srv_id": "ns_300", "name": "", "lev": 80}),
    ] {
        let role = packet(&codec, 2, 10301, value);
        assert!(StonedunStats::from_packets(&codec, &role, None).is_err());
    }
    let role = packet(&codec, 2, 10301, json!({
        "rid": 7, "srv_id": "ns_300", "name": "Fixture", "lev": 80
    }));
    assert!(StonedunStats::from_packets(&codec, &role, Some(&role)).is_err());
}

#[test]
fn ordinary_kinds_always_stop_at_two_free_attempts_for_all_vips_and_star_switches() {
    let rules = rules();
    for kind in 1..=5 {
        for vip in [0, 1, 2, 3, 5, 7, 9, 11, 13, u32::MAX] {
            for star in [false, true] {
                assert_eq!(rules.attempt_limit(kind, vip, star).unwrap(), 2);
            }
        }
        let used = state(&all_used(2), &[101, 201, 301, 401, 501], 1);
        assert!(matches!(
            planner(json!({})).plan_kind(&used, &stats(110, 13, u32::MAX), None, kind, 0).unwrap(),
            StonedunNext::Idle(StonedunIdle::QuotaUsed)
        ));
    }
}

#[test]
fn star_native_vip_quota_matches_every_transition_and_never_exceeds_nine() {
    let rules = rules();
    for (vip, expected) in [
        (0, 2), (1, 3), (2, 3), (3, 4), (4, 4), (5, 5), (6, 5),
        (7, 6), (8, 6), (9, 7), (10, 7), (11, 8), (12, 8), (13, 9), (u32::MAX, 9),
    ] {
        assert_eq!(rules.attempt_limit(6, vip, true).unwrap(), expected);
        assert_eq!(rules.attempt_limit(6, vip, false).unwrap(), 2);
    }
}

#[test]
fn star_full_extends_rounds_independently_but_zero_and_saved_filter_stay_nonconsuming() {
    let native = stats(110, 13, u32::MAX);
    assert_eq!(planner(json!({"max_sweep": 1})).round_limit(&native).unwrap(), 9);
    assert_eq!(planner(json!({"max_sweep": 12})).round_limit(&native).unwrap(), 12);
    assert_eq!(planner(json!({"max_sweep": 0})).round_limit(&native).unwrap(), 0);
    assert_eq!(planner(json!({"types": [1], "max_sweep": 1})).round_limit(&native).unwrap(), 1);
    let current = state(&all_used(2), &[101, 601], 1);
    let star = proposal(&planner(json!({"max_sweep": 1})), &current, &native, 6, 8);
    assert_eq!((star.required_gold(), star.attempt_index()), (100, 3));
    assert!(matches!(
        planner(json!({"max_sweep": 1})).plan_kind(&current, &native, None, 1, 1).unwrap(),
        StonedunNext::Idle(StonedunIdle::RoundCap)
    ));
}

#[test]
fn zero_dry_empty_filter_and_no_actions_never_produce_proposals() {
    let current = state(&all_used(0), &[101, 601], 1);
    let native = stats(110, 13, u32::MAX);
    for values in [
        json!({"max_sweep": 0}), json!({"dry_run": true}), json!({"types": []}),
        json!({"sweep": false, "do_challenge": false}),
    ] {
        let planner = planner(values);
        assert_eq!(planner.round_limit(&native).unwrap(), 0);
        for kind in ORDER {
            assert!(matches!(
                planner.plan_kind(&current, &native, None, kind, 0).unwrap(),
                StonedunNext::Idle(StonedunIdle::NonConsuming)
            ));
        }
    }
}

#[test]
fn star_paid_path_requires_both_original_star_full_and_sweep() {
    let current = state(&all_used(2), &[601], 1);
    let native = stats(110, 13, u32::MAX);
    for values in [
        json!({"star_full": false}), json!({"sweep": false}),
        json!({"star_full": false, "sweep": false}),
    ] {
        assert!(matches!(
            planner(values).plan_kind(&current, &native, Some(&idle(0)), 6, 0).unwrap(),
            StonedunNext::Idle(StonedunIdle::QuotaUsed)
        ));
    }
    let requested = proposal(&planner(json!({})), &current, &native, 6, 0);
    assert_eq!(requested.command(), StonedunCommand::Sweep);
    assert_eq!(requested.stage().id(), 601);
    assert_eq!(requested.required_gold(), 100);
}

#[test]
fn paid_star_never_challenges_unpassed_stage_even_when_challenge_is_saved_true() {
    let current = state(&all_used(2), &[], 1);
    assert!(matches!(
        planner(json!({})).plan_kind(&current, &stats(110, 13, u32::MAX), Some(&idle(0)), 6, 0).unwrap(),
        StonedunNext::Blocked(StonedunBlock::NoEligibleStage)
    ));
}

#[test]
fn selection_uses_native_order_and_never_assumes_missing_locked_kind_is_free() {
    let planner = planner(json!({"types": [6, 4, 1], "star_full": false}));
    let current = state(&[(1, 0), (4, 0)], &[101, 201], 1);
    let native = stats(17, 0, u32::MAX);
    assert!(matches!(
        planner.plan_kind(&current, &native, None, 6, 0).unwrap(),
        StonedunNext::Idle(StonedunIdle::NotUnlocked)
    ));
    assert!(matches!(
        planner.plan_kind(&current, &native, None, 2, 0).unwrap(),
        StonedunNext::Idle(StonedunIdle::Filtered)
    ));
    assert_eq!(current.used(6), None);
}

#[test]
fn sweep_chooses_highest_eligible_passed_stage_for_each_kind() {
    let current = state(
        &all_used(0), &[101, 103, 109, 201, 209, 301, 309, 401, 409, 501, 509, 601, 609], 1,
    );
    for (kind, expected) in [(1, 109), (4, 209), (2, 309), (3, 409), (5, 509), (6, 609)] {
        let requested = proposal(&planner(json!({})), &current, &stats(110, 0, u32::MAX), kind, 0);
        assert_eq!(requested.command(), StonedunCommand::Sweep);
        assert_eq!(requested.stage().id(), expected);
        assert_eq!(requested.required_gold(), 0);
    }
    let weak = proposal(&planner(json!({})), &current, &stats(110, 0, 70000), 1, 0);
    assert_eq!(weak.stage().id(), 103);
}

#[test]
fn sweep_requires_both_stage_level_and_native_max_power_at_exact_boundaries() {
    let current = state(&all_used(0), &[501, 502, 601, 602], 1);
    for (level, power, kind, expected) in [
        (74, 90000, 5, 501), (75, 89999, 5, 501), (75, 90000, 5, 502),
        (27, 60000, 6, 601), (28, 59999, 6, 601), (28, 60000, 6, 602),
    ] {
        let requested = proposal(&planner(json!({})), &current, &stats(level, 0, power), kind, 0);
        assert_eq!(requested.stage().id(), expected);
    }
}

#[test]
fn challenge_chooses_first_actual_predecessor_eligible_stage_not_any_highest_power_stage() {
    let native = stats(110, 0, u32::MAX);
    for (kind, first, second) in [(1, 101, 102), (4, 201, 202), (2, 301, 302),
        (3, 401, 402), (5, 501, 502), (6, 601, 602)] {
        let empty = state(&all_used(0), &[], 1);
        let first_proposal = proposal(&planner(json!({})), &empty, &native, kind, 0);
        assert_eq!(first_proposal.command(), StonedunCommand::Challenge);
        assert_eq!(first_proposal.stage().id(), first);
        let passed = state(&all_used(0), &[first], 1);
        let next = proposal(&planner(json!({"sweep": false})), &passed, &native, kind, 0);
        assert_eq!(next.command(), StonedunCommand::Challenge);
        assert_eq!(next.stage().id(), second);
        assert_eq!(next.stage().predecessor(), first);
    }
    let hole = state(&all_used(0), &[102], 1);
    assert_eq!(proposal(&planner(json!({"sweep": false})), &hole, &native, 1, 0).stage().id(), 101);
}

#[test]
fn sweep_has_precedence_over_challenge_and_no_route_keeps_a_blocked_task() {
    let current = state(&all_used(0), &[101], 1);
    let requested = proposal(&planner(json!({})), &current, &stats(110, 0, u32::MAX), 1, 0);
    assert_eq!(requested.command(), StonedunCommand::Sweep);
    assert_eq!(requested.stage().id(), 101);
    for values in [json!({}), json!({"sweep": false}), json!({"do_challenge": false})] {
        assert!(matches!(
            planner(values).plan_kind(&state(&all_used(0), &[], 1), &stats(110, 0, 999), Some(&idle(0)), 1, 0).unwrap(),
            StonedunNext::Blocked(StonedunBlock::NoEligibleStage)
        ));
    }
}

#[test]
fn challenge_requires_native_idle_and_rejects_busy_without_override() {
    let planner = planner(json!({}));
    let current = state(&all_used(0), &[], 1);
    let native = stats(110, 0, u32::MAX);
    assert!(matches!(planner.plan_kind(&current, &native, None, 1, 0).unwrap(),
        StonedunNext::Blocked(StonedunBlock::NeedNativeIdle)));
    assert!(matches!(planner.plan_kind(&current, &native, Some(&idle(1)), 1, 0).unwrap(),
        StonedunNext::Blocked(StonedunBlock::InCombat)));
    let codec = codec();
    let invalid = packet(&codec, 3, 20030, json!({"is_in_combat": 2}));
    assert!(StonedunCombatState::from_packet(&codec, &invalid).is_err());
}

#[test]
fn all_proposals_are_non_authoritative_and_legacy_dun_id_never_selects_stage() {
    let current = state(&all_used(0), &[109], 1);
    let requested = proposal(&planner(json!({})), &current, &stats(110, 0, u32::MAX), 1, 0);
    let evidence = requested.evidence();
    assert_eq!(evidence["mutationAuthorized"], false);
    assert_eq!(evidence["walletEstablished"], false);
    assert_eq!(evidence["taskCompleted"], false);
    assert!(!requested.missing_authority().is_empty());
    assert_eq!(requested.request_values(), json!({"id": 109}));
    let preview = requested.request_preview(&codec()).unwrap();
    assert_eq!(preview["command"], 13032);
    assert_eq!(preview["mutationAuthorized"], false);
}

#[test]
fn sweep_exact_transition_changes_only_selected_kind_counter_and_no_pass_id() {
    let before = state(&all_used(0), &[101, 601], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), 1, 0);
    let mut used = all_used(0);
    used[0].1 = 1;
    let after = state(&used, &[101, 601], 8);
    let observed = requested.observe_post(4, &ack(13032, 101, 5, 1), None, &after).unwrap();
    assert_eq!(observed.outcome(), StonedunObservedOutcome::Sweep);
    assert!(!observed.must_stop_after_loss());
    assert_eq!(observed.evidence()["settlementAuthorized"], false);
    assert_eq!(observed.evidence()["grossResourceHistoryEstablished"], false);
    assert!(requested.before().same_state(&before));
}

#[test]
fn sweep_rejects_unchanged_extra_missing_counter_progress_and_any_pass_change() {
    let before = state(&all_used(0), &[101], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), 1, 0);
    let accepted = ack(13032, 101, 5, 1);
    for after in [
        state(&all_used(0), &[101], 8),
        state(&all_used(1), &[101], 8),
        state(&[(1, 2), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[101], 8),
        state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0)], &[101], 8),
        state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[], 8),
        state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[101, 102], 8),
    ] {
        assert!(requested.observe_post(4, &accepted, None, &after).is_err());
    }
}

#[test]
fn sweep_ack_id_and_command_are_exact_and_code_one_alone_is_insufficient() {
    let before = state(&all_used(0), &[101], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), 1, 0);
    let after = state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[101], 8);
    assert_eq!(requested.observe_post(4, &ack(13032, 102, 5, 1), None, &after).unwrap_err(), StonedunError::Ack);
    assert_eq!(requested.observe_post(4, &ack(13031, 0, 5, 1), None, &after).unwrap_err(), StonedunError::Ack);
    for result in [0, 2, 255] {
        assert_eq!(
            requested.observe_post(4, &ack(13032, 101, 5, result), None, &after).unwrap_err(),
            StonedunError::Rejected(result)
        );
    }
    assert!(requested.observe_post(4, &ack(13032, 101, 5, 1), None, &before).is_err());
}

#[test]
fn challenge_win_requires_actual_native_battle_then_exact_target_pass_addition() {
    let before = state(&all_used(0), &[], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), 1, 0);
    let after = state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[101], 8);
    let accepted = ack(13031, 0, 5, 1);
    assert!(requested.observe_post(4, &accepted, None, &after).is_err());
    let observed = requested.observe_post(4, &accepted, Some(&battle(6, 1)), &after).unwrap();
    assert_eq!(observed.outcome(), StonedunObservedOutcome::ChallengeWin);
    assert!(!observed.must_stop_after_loss());
    for passed in [vec![], vec![102], vec![101, 102]] {
        let wrong = state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &passed, 8);
        assert!(requested.observe_post(4, &accepted, Some(&battle(6, 1)), &wrong).is_err());
    }
}

#[test]
fn challenge_loss_preserves_raw_loss_counter_progress_and_unchanged_pass_list() {
    let before = state(&all_used(0), &[601], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), 1, 0);
    let after = state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[601], 8);
    let accepted = ack(13031, 0, 5, 1);
    for result in [0, 2] {
        let observed = requested.observe_post(4, &accepted, Some(&battle(6, result)), &after).unwrap();
        assert_eq!(observed.outcome(), StonedunObservedOutcome::ChallengeLoss { result });
        assert!(observed.must_stop_after_loss());
        let wrongly_passed = state(&[(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)], &[101, 601], 8);
        assert!(requested.observe_post(4, &accepted, Some(&battle(6, result)), &wrongly_passed).is_err());
    }
}

#[test]
fn native_battle_requires_combat_type_fourteen_and_only_original_result_enum() {
    let codec = codec();
    for (combat_type, result) in [(2, 1), (0, 1), (14, 3), (14, 255)] {
        let packet = packet(&codec, 6, 20006, json!({"combat_type": combat_type, "result": result}));
        assert!(StonedunBattle::from_packet(&codec, &packet).is_err());
    }
}

#[test]
fn post_window_refuses_pre_send_ack_old_battle_or_post_before_result() {
    let before = state(&all_used(0), &[], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), 1, 0);
    let used = [(1, 1), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)];
    let after = state(&used, &[101], 8);
    assert!(requested.observe_post(2, &ack(13031, 0, 5, 1), Some(&battle(6, 1)), &after).is_err());
    assert!(requested.observe_post(5, &ack(13031, 0, 5, 1), Some(&battle(6, 1)), &after).is_err());
    assert!(requested.observe_post(4, &ack(13031, 0, 5, 1), Some(&battle(4, 1)), &after).is_err());
    assert!(requested.observe_post(4, &ack(13031, 0, 5, 1), Some(&battle(8, 1)), &after).is_err());
    assert!(requested.observe_post(4, &ack(13031, 0, 5, 1), Some(&battle(6, 1)), &state(&used, &[101], 5)).is_err());
    // Native battle result may arrive before the acknowledgement; both must be after send.
    assert!(requested.observe_post(4, &ack(13031, 0, 7, 1), Some(&battle(6, 1)), &after).is_ok());
}

#[test]
fn paid_post_observation_does_not_claim_wallet_spending_or_receipt_authority() {
    let before = state(&all_used(2), &[609], 1);
    let requested = proposal(&planner(json!({})), &before, &stats(110, 13, u32::MAX), 6, 0);
    let after = state(&[(1, 2), (2, 2), (3, 2), (4, 2), (5, 2), (6, 3)], &[609], 8);
    let observed = requested.observe_post(4, &ack(13032, 609, 5, 1), None, &after).unwrap();
    assert_eq!(requested.required_gold(), 100);
    assert_eq!(observed.evidence()["walletEstablished"], false);
    assert_eq!(observed.evidence()["settlementAuthorized"], false);
    assert_eq!(observed.evidence()["originalResultCustodyEstablished"], false);
    assert!(requested.observe_post(4, &ack(13032, 609, 5, 1), Some(&battle(6, 1)), &after).is_err());
}

#[test]
fn every_native_kind_has_exact_free_sweep_transition_and_protected_other_counters() {
    let passed = [101, 201, 301, 401, 501, 601];
    for (kind, id) in [(1, 101), (4, 201), (2, 301), (3, 401), (5, 501), (6, 601)] {
        let before = state(&all_used(0), &passed, 1);
        let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), kind, 0);
        let mut used = all_used(0);
        used[usize::from(kind - 1)].1 = 1;
        let after = state(&used, &passed, 8);
        let observed = requested.observe_post(4, &ack(13032, id, 5, 1), None, &after).unwrap();
        assert_eq!(observed.outcome(), StonedunObservedOutcome::Sweep);
        assert_eq!(requested.required_gold(), 0);
        let other = if kind == 6 { 1 } else { kind + 1 };
        used[usize::from(other - 1)].1 = 1;
        let unrelated = state(&used, &passed, 8);
        assert!(requested.observe_post(4, &ack(13032, id, 5, 1), None, &unrelated).is_err());
    }
}

#[test]
fn every_native_kind_requires_real_win_to_add_pass_and_preserves_each_loss_variant() {
    for (kind, id) in [(1, 101), (4, 201), (2, 301), (3, 401), (5, 501), (6, 601)] {
        let before = state(&all_used(0), &[], 1);
        let requested = proposal(&planner(json!({})), &before, &stats(110, 0, u32::MAX), kind, 0);
        let mut used = all_used(0);
        used[usize::from(kind - 1)].1 = 1;
        for result in [0, 1, 2] {
            let passed = if result == 1 { vec![id] } else { vec![] };
            let after = state(&used, &passed, 8);
            let observed = requested.observe_post(
                4, &ack(13031, 0, 5, 1), Some(&battle(6, result)), &after,
            ).unwrap();
            assert_eq!(observed.must_stop_after_loss(), result != 1);
            if result == 1 {
                assert_eq!(observed.outcome(), StonedunObservedOutcome::ChallengeWin);
            } else {
                assert_eq!(observed.outcome(), StonedunObservedOutcome::ChallengeLoss { result });
            }
        }
    }
}

#[test]
fn every_paid_star_attempt_quotes_native_cost_and_never_grants_wallet_authority() {
    let native = stats(110, 13, u32::MAX);
    for used in 2..=8 {
        let before = state(&[(1, 2), (2, 2), (3, 2), (4, 2), (5, 2), (6, used)], &[609], 1);
        let requested = proposal(&planner(json!({"max_sweep": 1})), &before, &native, 6, used);
        assert_eq!(requested.command(), StonedunCommand::Sweep);
        assert_eq!(requested.attempt_index(), used + 1);
        assert_eq!(requested.required_gold(), rules().attempt(6, used + 1).unwrap().cost());
        let after = state(&[(1, 2), (2, 2), (3, 2), (4, 2), (5, 2), (6, used + 1)], &[609], 8);
        let observed = requested.observe_post(4, &ack(13032, 609, 5, 1), None, &after).unwrap();
        assert_eq!(observed.evidence()["settlementAuthorized"], false);
    }
    assert!(matches!(
        planner(json!({})).plan_kind(&state(&all_used(9), &[609], 1), &native, None, 6, 0).unwrap(),
        StonedunNext::Idle(StonedunIdle::QuotaUsed)
    ));
}

#[test]
fn ordinary_round_cap_preserves_one_round_and_never_treats_paid_table_as_permission() {
    let native = stats(110, 13, u32::MAX);
    let saved = planner(json!({"max_sweep": 1}));
    for (kind, id) in [(1, 101), (4, 201), (2, 301), (3, 401), (5, 501)] {
        let current = state(&all_used(1), &[id], 1);
        let first_round = proposal(&saved, &current, &native, kind, 0);
        assert_eq!(first_round.attempt_index(), 2);
        assert_eq!(first_round.required_gold(), 0);
        assert!(matches!(
            saved.plan_kind(&current, &native, None, kind, 1).unwrap(),
            StonedunNext::Idle(StonedunIdle::RoundCap)
        ));
        assert!(matches!(
            planner(json!({"max_sweep": 12})).plan_kind(
                &state(&all_used(2), &[id], 1), &native, None, kind, 0,
            ).unwrap(),
            StonedunNext::Idle(StonedunIdle::QuotaUsed)
        ));
    }
}
