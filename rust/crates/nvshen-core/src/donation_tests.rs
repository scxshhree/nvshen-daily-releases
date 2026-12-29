use super::*;
use crate::{
    assets::{CoinTracker, SessionNonce},
    codec,
};
use std::time::Instant;

const NOW: i64 = 1793621877;

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 70,
    }
}

fn packet(codec: &Codec, sequence: u64, command: u16, values: Value) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &values, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

fn state(own: [u8; 3], claimed: &[u8], activity: u32) -> Value {
    json!({"donate_list":own.into_iter().enumerate().map(|(index,num)| {
        json!({"type":index+1,"num":num})
    }).collect::<Vec<_>>(),
        "boxes":claimed.iter().map(|id|json!({"box_id":id})).collect::<Vec<_>>(),
        "donate_exp":activity,"day_send_num":0,"day_recv_num":0})
}

fn role_packet(codec: &Codec, sequence: u64, gid: u32, server: &str) -> Packet {
    packet(
        codec,
        sequence,
        10301,
        json!({"rid":7,"srv_id":"ns_300","name":"Fixture","gid":gid,"gsrv_id":server}),
    )
}

fn overview(codec: &Codec, sequence: u64, gid: u32, server: &str) -> Packet {
    packet(codec, sequence, 13518, json!({"gid":gid,"gsrv_id":server}))
}

fn inspection(
    codec: &Codec,
    overview_sequence: u64,
    state_sequence: u64,
    own: [u8; 3],
    claimed: &[u8],
    activity: u32,
) -> Inspection {
    Inspection::from_packets(
        codec,
        &role(),
        &role_packet(codec, 1, 9, "ns_300"),
        &overview(codec, overview_sequence, 9, "ns_300"),
        Some(&packet(
            codec,
            state_sequence,
            13523,
            state(own, claimed, activity),
        )),
    )
    .unwrap()
}

fn before(codec: &Codec, own: [u8; 3], claimed: &[u8], activity: u32) -> Inspection {
    inspection(codec, 2, 3, own, claimed, activity)
}

fn after(codec: &Codec, own: [u8; 3], claimed: &[u8], activity: u32) -> Inspection {
    inspection(codec, 11, 12, own, claimed, activity)
}

fn planner(options: Value) -> Planner {
    Planner::new(Rules::bundled().unwrap(), Some(&options)).unwrap()
}

fn action(
    planner: &Planner,
    inspection: &Inspection,
    coin: Option<&CoinSnapshot>,
) -> PlannedAction {
    match planner.next(inspection, coin).unwrap() {
        Next::Action(action) => *action,
        other => panic!("expected one planned phase, got {other:?}"),
    }
}

struct Coins {
    plan: CoinSnapshot,
    wire: CoinSnapshot,
    after: CoinSnapshot,
}

fn coins_with_nonce(start: u32, edits: &[(u64, u16, Value)], nonce: SessionNonce) -> Coins {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut tracker = CoinTracker::new(nonce);
    let mut current = start;
    let mut plan = None;
    let mut wire = None;
    for sequence in 1..=13 {
        let selected = edits.iter().find(|(cursor, _, _)| *cursor == sequence);
        let (command, values) = if let Some((_, command, values)) = selected {
            if *command == 10305 {
                for row in values["assets"].as_array().unwrap() {
                    if row["label"].as_u64() == Some(1) {
                        current = row["val"].as_u64().unwrap() as u32;
                    }
                }
            } else if *command == 10302 {
                current = values["coin"].as_u64().unwrap() as u32;
            }
            (*command, values.clone())
        } else if [4, 8, 13].contains(&sequence) {
            (
                10302,
                json!({"coin":current,"gold":9_000_000,"red_gold":100}),
            )
        } else {
            (1199, json!({"time":NOW}))
        };
        tracker.remember(
            &codec,
            &packet(&codec, sequence, command, values),
            Instant::now(),
        );
        if sequence == 4 {
            plan = Some(tracker.snapshot());
        }
        if sequence == 8 {
            wire = Some(tracker.snapshot());
        }
    }
    Coins {
        plan: plan.unwrap(),
        wire: wire.unwrap(),
        after: tracker.snapshot(),
    }
}

fn coins(start: u32, after_value: u32) -> Coins {
    coins_with_nonce(
        start,
        &[(9, 10305, json!({"assets":[{"label":1,"val":after_value}]}))],
        SessionNonce::generate(),
    )
}

fn donation_ack(codec: &Codec, sequence: u64, code: u8) -> Packet {
    packet(codec, sequence, 13524, json!({"code":code,"msg":""}))
}

fn box_ack(codec: &Codec, sequence: u64, code: u8, id: u8) -> Packet {
    packet(
        codec,
        sequence,
        13574,
        json!({"code":code,"msg":"","box_id":id}),
    )
}

#[test]
fn bundled_contract_is_exact_coin_only_and_keeps_expected_rewards_separate() {
    let rules = Rules::bundled().unwrap();
    assert_eq!(
        rules.revision(),
        "26eb575cd4f92f1885e6598bcca681d78886fd5377928761291d74d95673a519"
    );
    assert_eq!(rules.coin_cost, 20000);
    assert_eq!(rules.donation_rewards.personal_contribution(), 100);
    assert_eq!(rules.donation_rewards.shared_progress(), 50);
    assert_eq!(rules.donation_rewards.coin(), 0);
    assert_eq!(rules.boxes.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(rules.boxes[&1].rewards.coin(), 10000);
    assert_eq!(rules.boxes[&2].rewards.coin(), 15000);
    assert_eq!(rules.boxes[&3].rewards.coin(), 20000);
}

#[test]
fn changed_export_cost_types_thresholds_or_protocols_never_become_runtime_prices() {
    let original: Value = serde_json::from_str(RULES).unwrap();
    let protocols: Value = serde_json::from_str(PROTOCOLS).unwrap();
    for fault in [
        "coin",
        "paid",
        "type",
        "limit",
        "threshold",
        "reward",
        "submit",
        "label",
    ] {
        let mut changed = original.clone();
        match fault {
            "coin" => changed["donation"]["types"][0]["costs"][0]["amount"] = json!(19999),
            "paid" => changed["donation"]["types"][1]["supported"] = json!(true),
            "type" => changed["donation"]["supportedType"] = json!(2),
            "limit" => changed["donation"]["maximumDonationsPerDay"] = json!(2),
            "threshold" => changed["donation"]["boxes"][0]["threshold"] = json!(999),
            "reward" => changed["donation"]["boxes"][0]["rewards"][1]["amount"] = json!(9999),
            "submit" => changed["donation"]["submitQuest"] = json!(true),
            _ => changed["assetLabels"]["1"] = json!("gold"),
        }
        assert!(
            matches!(
                Rules::from_exports(&changed, &protocols),
                Err(Error::Contract)
            ),
            "{fault}"
        );
    }
    let mut bad_protocols = protocols.clone();
    bad_protocols["commands"]["13574"]["recv"][2]["type"] = json!("uint32");
    assert!(matches!(
        Rules::from_exports(&original, &bad_protocols),
        Err(Error::Contract)
    ));
    let mut bad_protocols = protocols;
    bad_protocols["revision"] = json!("a".repeat(64));
    assert!(matches!(
        Rules::from_exports(&original, &bad_protocols),
        Err(Error::Contract)
    ));
}

#[test]
fn complete_state_normalizes_order_without_losing_other_types_or_claims() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut values = state([0, 2, 3], &[3, 1], u32::MAX);
    values["donate_list"].as_array_mut().unwrap().reverse();
    let observed = DonationState::from_packet(&codec, &packet(&codec, 3, 13523, values)).unwrap();
    assert_eq!(observed.own_counts(), [0, 2, 3]);
    assert_eq!(observed.own_total(), 5);
    assert_eq!(observed.claimed(), [1, 3]);
    assert_eq!(observed.activity(), u32::MAX);
    assert_eq!(observed.full_sequence(), 3);
    assert_eq!(
        observed.evidence()["full13523"]["data"]["boxes"],
        json!([{"box_id":3},{"box_id":1}])
    );
}

#[test]
fn duplicate_unknown_missing_boolean_tail_and_body_mismatch_states_refuse() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for values in [
        json!({"donate_list":[{"type":1,"num":0},{"type":1,"num":1}],"boxes":[],
            "donate_exp":0,"day_send_num":0,"day_recv_num":0}),
        json!({"donate_list":[{"type":4,"num":0}],"boxes":[],
            "donate_exp":0,"day_send_num":0,"day_recv_num":0}),
        state([0, 0, 0], &[1, 1], 3000),
        state([0, 0, 0], &[4], 3000),
    ] {
        assert!(DonationState::from_packet(&codec, &packet(&codec, 3, 13523, values)).is_err());
    }
    for fault in [
        "missing",
        "bool",
        "overflow",
        "unknown",
        "tail",
        "truncated",
        "zero-sequence",
    ] {
        let mut bad = packet(&codec, 3, 13523, state([0, 0, 0], &[], 0));
        match fault {
            "missing" => {
                bad.data
                    .as_mut()
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove("day_recv_num");
            }
            "bool" => bad.data.as_mut().unwrap()["donate_exp"] = json!(true),
            "overflow" => bad.data.as_mut().unwrap()["day_send_num"] = json!(256),
            "unknown" => bad.data.as_mut().unwrap()["extra"] = json!(1),
            "tail" => bad.tail = vec![0].into(),
            "truncated" => bad.body = vec![0].into(),
            _ => bad.sequence = 0,
        }
        assert!(DonationState::from_packet(&codec, &bad).is_err(), "{fault}");
    }
}

#[test]
fn full_guild_and_role_must_agree_and_explicit_no_guild_is_idle() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let empty = Inspection::from_packets(
        &codec,
        &role(),
        &role_packet(&codec, 1, 0, ""),
        &overview(&codec, 2, 0, ""),
        None,
    )
    .unwrap();
    assert_eq!(empty.guild(), None);
    assert!(matches!(
        planner(json!({"do_donate":true}))
            .next(&empty, None)
            .unwrap(),
        Next::Idle(IdleReason::NoGuild)
    ));
    let mut incomplete = overview(&codec, 2, 9, "ns_300");
    incomplete.data = Some(json!({"gid":9,"gsrv_id":"ns_300"}));
    assert!(Inspection::from_packets(
        &codec,
        &role(),
        &role_packet(&codec, 1, 9, "ns_300"),
        &incomplete,
        None
    )
    .is_err());
    for (gid, server) in [(10, "ns_300"), (9, "ns_301"), (0, "")] {
        assert!(Inspection::from_packets(
            &codec,
            &role(),
            &role_packet(&codec, 1, 9, "ns_300"),
            &overview(&codec, 2, gid, server),
            None
        )
        .is_err());
    }
    assert!(Inspection::from_packets(
        &codec,
        &role(),
        &role_packet(&codec, 1, 9, "ns_300"),
        &overview(&codec, 2, 9, "ns_300"),
        None
    )
    .is_err());
}

#[test]
fn complete_guild_signed_width_and_every_field_are_validated() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut guild = overview(&codec, 2, 9, "ns_300");
    let mut values = guild.data.clone().unwrap();
    values["rank_idx"] = json!(-32768);
    guild = packet(&codec, 2, 13518, values);
    assert!(Inspection::from_packets(
        &codec,
        &role(),
        &role_packet(&codec, 1, 9, "ns_300"),
        &guild,
        Some(&packet(&codec, 3, 13523, state([0, 0, 0], &[], 0)))
    )
    .is_ok());
    for field in guild.data.as_ref().unwrap().as_object().unwrap().keys() {
        let mut incomplete = guild.clone();
        incomplete
            .data
            .as_mut()
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            Inspection::from_packets(
                &codec,
                &role(),
                &role_packet(&codec, 1, 9, "ns_300"),
                &incomplete,
                Some(&packet(&codec, 3, 13523, state([0, 0, 0], &[], 0)))
            )
            .is_err(),
            "{field}"
        );
    }
}

#[test]
fn all_public_flag_and_empty_types_combinations_preserve_inspection_and_preview() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let observed = before(&codec, [0, 0, 0], &[], 3000);
    let coins = coins(20000, 0);
    for donate in [false, true] {
        for claim in [false, true] {
            for dry in [false, true] {
                for types_enabled in [false, true] {
                    let planner = planner(json!({"do_donate":donate,"claim":claim,"dry_run":dry,
                "types":if types_enabled {json!([1])} else {json!([])}}));
                    assert!(planner.options().requires_inspection());
                    let preview = planner.preview(&observed, Some(&coins.plan)).unwrap();
                    assert_eq!(preview.donation_due, donate && types_enabled);
                    assert_eq!(preview.boxes, if claim { vec![1, 2, 3] } else { vec![] });
                    match planner.next(&observed, Some(&coins.plan)).unwrap() {
                        Next::Preview(_) => assert!(dry),
                        Next::Action(plan) => {
                            assert!(!dry);
                            if donate && types_enabled {
                                assert!(matches!(plan.action(), Action::DonateCoin { .. }));
                            } else {
                                assert!(claim);
                                assert!(matches!(
                                    plan.action(),
                                    Action::DonationBox { box_id: 1, .. }
                                ));
                            }
                        }
                        Next::Idle(IdleReason::NoRequestedEligibleAction) => {
                            assert!(!donate || !types_enabled)
                        }
                        other => panic!("unexpected option outcome: {other:?}"),
                    }
                }
            }
        }
    }
}

#[test]
fn aliases_are_parsed_before_defaults_and_invalid_losing_aliases_still_refuse() {
    assert!(planner(json!({"donate":true,"claim":false}))
        .options()
        .requests_coin_donation());
    assert!(
        !planner(json!({"donate":true,"do_donate":false,"claim":false}))
            .options()
            .requests_coin_donation()
    );
    for options in [
        json!({"do_donate":false,"donate":"true"}),
        json!({"do_donate":true,"donate":null}),
        json!({"claim":0}),
        json!({"dry_run":"false"}),
        json!({"types":[true]}),
        json!({"types":[1.0]}),
        json!({"types":[2]}),
        json!({"types":[3]}),
        json!({"types":[1,1]}),
        json!({"types":null}),
        Value::Null,
    ] {
        assert!(
            Planner::new(Rules::bundled().unwrap(), Some(&options)).is_err(),
            "{options}"
        );
    }
    let default = Planner::new(Rules::bundled().unwrap(), None).unwrap();
    assert!(!default.options().requests_coin_donation());
    assert!(default.options().requests_box_claims());
}

#[test]
fn any_positive_own_type_prevents_another_donation_and_shared_activity_is_not_own_proof() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let planner = planner(json!({"do_donate":true,"claim":false}));
    for own in [[1, 0, 0], [0, 1, 0], [0, 0, 1], [255, 255, 255]] {
        let observed = before(&codec, own, &[], 3000);
        assert!(matches!(
            planner.next(&observed, None).unwrap(),
            Next::Idle(_)
        ));
    }
    let observed = before(&codec, [0, 0, 0], &[], u32::MAX);
    let coins = coins(20000, 0);
    assert!(matches!(
        action(&planner, &observed, Some(&coins.plan)).action(),
        Action::DonateCoin { .. }
    ));
}

#[test]
fn exact_affordability_and_missing_coin_never_spend_future_box_income() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let observed = before(&codec, [0, 0, 0], &[], 3000);
    let subject = planner(json!({"do_donate":true,"claim":true}));
    let equal = coins(20000, 0);
    assert!(matches!(
        action(&subject, &observed, Some(&equal.plan)).action(),
        Action::DonateCoin { .. }
    ));
    let short = coins(19999, 19999);
    assert!(matches!(
        subject.next(&observed, Some(&short.plan)).unwrap(),
        Next::InsufficientCoin {
            required: 20000,
            available: 19999
        }
    ));
    assert!(matches!(
        subject.next(&observed, None),
        Err(Error::Resources)
    ));
    let disabled = planner(json!({"do_donate":true,"types":[],"claim":true}));
    assert!(matches!(
        action(&disabled, &observed, None).action(),
        Action::DonationBox { box_id: 1, .. }
    ));
}

#[test]
fn all_box_thresholds_and_claimed_sets_select_the_lowest_eligible_box() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let planner = planner(json!({"do_donate":false,"claim":true}));
    for (activity, claimed, expected) in [
        (999, vec![], None),
        (1000, vec![], Some(1)),
        (1999, vec![1], None),
        (2000, vec![1], Some(2)),
        (2999, vec![1, 2], None),
        (3000, vec![1, 2], Some(3)),
        (u32::MAX, vec![1, 2, 3], None),
    ] {
        let observed = before(&codec, [0, 1, 0], &claimed, activity);
        match planner.next(&observed, None).unwrap() {
            Next::Action(plan) => {
                let Action::DonationBox { box_id, .. } = plan.action() else {
                    panic!("wrong action");
                };
                assert_eq!(Some(*box_id), expected);
                assert!(plan.action().costs().is_empty());
            }
            Next::Idle(_) => assert_eq!(expected, None),
            other => panic!("unexpected threshold result: {other:?}"),
        }
    }
}

#[test]
fn shared_push_changes_only_eligibility_and_cannot_make_an_old_full_state_fresh() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let original = before(&codec, [0, 1, 0], &[], 900);
    let push = SharedActivity::from_packet(
        &codec,
        &packet(&codec, 5, 13575, json!({"donate_exp":3000})),
    )
    .unwrap();
    let changed = original.with_shared_activity(&push).unwrap();
    assert_eq!(changed.state().unwrap().own_counts(), [0, 1, 0]);
    assert_eq!(changed.state().unwrap().full_sequence(), 3);
    assert_eq!(changed.state().unwrap().activity(), 3000);
    assert_eq!(changed.state().unwrap().claimed(), Vec::<u8>::new());
    let plan = action(&planner(json!({"claim":true})), &changed, None);
    assert!(matches!(
        plan.action(),
        Action::DonationBox { box_id: 1, .. }
    ));
    for (seq, value) in [(5, 3000), (4, 3000), (6, 2999)] {
        let invalid = SharedActivity::from_packet(
            &codec,
            &packet(&codec, seq, 13575, json!({"donate_exp":value})),
        )
        .unwrap();
        assert!(changed.with_shared_activity(&invalid).is_err());
    }
    let coins = coins(1000, 11000);
    assert!(plan
        .verify_success(
            &codec,
            &box_ack(&codec, 10, 1, 1),
            &changed,
            &coins.wire,
            &coins.after,
            8
        )
        .is_err());
}

#[test]
fn shared_push_schema_and_native_width_are_not_partial_successes() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for fault in [
        "missing",
        "bool",
        "overflow",
        "unknown",
        "tail",
        "wrong-command",
    ] {
        let mut bad = packet(&codec, 5, 13575, json!({"donate_exp":1000}));
        match fault {
            "missing" => bad.data = Some(json!({})),
            "bool" => bad.data.as_mut().unwrap()["donate_exp"] = json!(true),
            "overflow" => bad.data.as_mut().unwrap()["donate_exp"] = json!(u64::from(u32::MAX) + 1),
            "unknown" => bad.data.as_mut().unwrap()["boxes"] = json!([]),
            "tail" => bad.tail = vec![0].into(),
            _ => bad.command = 13523,
        }
        assert!(
            SharedActivity::from_packet(&codec, &bad).is_err(),
            "{fault}"
        );
    }
}

#[test]
fn quotes_have_only_fixed_canonical_foundation_actions_and_real_contract_revision() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 0);
    let plan = action(
        &planner(json!({"donate":true,"claim":false})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&coins.plan),
    );
    let quote = plan
        .quote(&role(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    assert_eq!(quote.action().command(), 13524);
    assert_eq!(quote.action().values(), json!({"type":1}));
    assert_eq!(quote.action().costs(), vec![Cost::Coin(20000)]);
    let saved = serde_json::to_value(&quote).unwrap();
    assert_eq!(saved["revisions"]["contract"], plan.rules.revision());
    assert_eq!(saved["revisions"]["settings"], "a".repeat(64));
    assert!(saved["before"]["business"]["role10301"]["data"].is_object());
    assert_eq!(saved["before"]["resources"]["coin"]["coin"], 20000);
    let mut wrong = role();
    wrong.rid = 8;
    assert!(plan.quote(&wrong, NOW, None, None).is_err());
    assert!(plan
        .quote(&role(), NOW, Some("not-a-revision"), None)
        .is_err());
    let box_plan = action(
        &planner(json!({})),
        &before(&codec, [1, 0, 0], &[], 1000),
        None,
    );
    let box_quote = box_plan.quote(&role(), NOW, None, None).unwrap();
    assert_eq!(box_quote.action().command(), 13574);
    assert_eq!(box_quote.action().values(), json!({"box_id":1}));
    assert!(box_quote.action().costs().is_empty());
}

#[test]
fn fresh_preflight_preserves_own_target_coin_and_guild_but_allows_shared_progress() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 0);
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 900),
        Some(&coins.plan),
    );
    let fresh = inspection(&codec, 5, 6, [0, 0, 0], &[], 3000);
    assert_eq!(plan.check_preflight(&fresh, Some(&coins.wire)), Ok(()));
    assert!(plan
        .check_preflight(&plan.before, Some(&coins.plan))
        .is_err());
    for state in [
        inspection(&codec, 5, 6, [1, 0, 0], &[], 3000),
        inspection(&codec, 5, 6, [0, 0, 0], &[1], 3000),
        inspection(&codec, 5, 6, [0, 0, 0], &[], 899),
    ] {
        assert!(plan.check_preflight(&state, Some(&coins.wire)).is_err());
    }
    let mut wrong = fresh;
    wrong.guild = Some(Guild::new(10, "ns_300").unwrap());
    assert!(plan.check_preflight(&wrong, Some(&coins.wire)).is_err());
}

#[test]
fn changed_and_restored_coin_or_foreign_nonce_does_not_pass_fresh_preflight() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let trace = coins_with_nonce(
        20000,
        &[
            (5, 10305, json!({"assets":[{"label":1,"val":21000}]})),
            (7, 10305, json!({"assets":[{"label":1,"val":20000}]})),
        ],
        nonce,
    );
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&trace.plan),
    );
    let fresh = inspection(&codec, 5, 6, [0, 0, 0], &[], 0);
    assert!(plan.check_preflight(&fresh, Some(&trace.wire)).is_err());
    let foreign = coins(20000, 0);
    assert!(plan.check_preflight(&fresh, Some(&foreign.wire)).is_err());
}

#[test]
fn success_proves_one_own_type1_and_exact_20000_before_any_box_claim() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 0);
    let plan = action(
        &planner(json!({"do_donate":true,"claim":true})),
        &before(&codec, [0, 0, 0], &[], 900),
        Some(&coins.plan),
    );
    let proof = plan
        .verify_success(
            &codec,
            &donation_ack(&codec, 10, 1),
            &after(&codec, [1, 0, 0], &[], 3000),
            &coins.wire,
            &coins.after,
            8,
        )
        .unwrap();
    assert_eq!(
        proof.kind(),
        &BenefitKind::Donation {
            coin_before: 20000,
            coin_after: 0
        }
    );
    assert_eq!(proof.own_counts(), (0, 1));
    assert_eq!(proof.type1_counts(), (0, 1));
    assert_eq!(proof.sequences(), (8, 10, 13));
    assert_eq!(proof.claimed(), (&[][..], &[][..]));
    assert_eq!(
        proof.independent_evidence()["resources"]["after"]["coin"],
        0
    );
    assert!(matches!(proof.action(), Action::DonateCoin { .. }));
}

#[test]
fn matching_ack_without_own_change_or_own_change_with_wrong_type_is_not_success() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(50000, 30000);
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&coins.plan),
    );
    for own in [[0, 0, 0], [0, 1, 0], [0, 0, 1], [2, 0, 0], [1, 1, 0]] {
        assert!(plan
            .verify_success(
                &codec,
                &donation_ack(&codec, 10, 1),
                &after(&codec, own, &[], u32::MAX),
                &coins.wire,
                &coins.after,
                8
            )
            .is_err());
    }
    assert!(plan
        .verify_success(
            &codec,
            &donation_ack(&codec, 10, 1),
            &after(&codec, [1, 0, 0], &[1], 3000),
            &coins.wire,
            &coins.after,
            8
        )
        .is_err());
}

#[test]
fn wrong_extra_net_or_diamond_changes_never_substitute_for_the_gross_coin_charge() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for (name, edits) in [
        ("unchanged", vec![]),
        (
            "one-short",
            vec![(9, 10305, json!({"assets":[{"label":1,"val":30001}]}))],
        ),
        (
            "extra-charge",
            vec![(9, 10305, json!({"assets":[{"label":1,"val":29999}]}))],
        ),
        (
            "diamond-only",
            vec![(9, 10305, json!({"assets":[{"label":3,"val":30000}]}))],
        ),
        (
            "income-masks-cost",
            vec![
                (9, 10305, json!({"assets":[{"label":1,"val":30000}]})),
                (11, 10305, json!({"assets":[{"label":1,"val":40000}]})),
            ],
        ),
        (
            "extra-debit",
            vec![
                (9, 10305, json!({"assets":[{"label":1,"val":30000}]})),
                (11, 10305, json!({"assets":[{"label":1,"val":29999}]})),
            ],
        ),
    ] {
        let trace = coins_with_nonce(50000, &edits, SessionNonce::generate());
        let plan = action(
            &planner(json!({"do_donate":true})),
            &before(&codec, [0, 0, 0], &[], 900),
            Some(&trace.plan),
        );
        assert!(
            plan.verify_success(
                &codec,
                &donation_ack(&codec, 10, 1),
                &after(&codec, [1, 0, 0], &[], 1000),
                &trace.wire,
                &trace.after,
                8
            )
            .is_err(),
            "{name}"
        );
    }
}

#[test]
fn healed_invalidation_missing_fresh_full_and_foreign_coin_poststate_stay_unknown() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for edits in [
        vec![
            (9, 10305, json!({"assets":[{"label":1,"val":0}]})),
            (
                11,
                10305,
                json!({"assets":[{"label":255,"val":1},{"label":255,"val":2}]}),
            ),
        ],
        vec![
            (9, 10305, json!({"assets":[{"label":1,"val":0}]})),
            (13, 1199, json!({"time":NOW})),
        ],
    ] {
        let trace = coins_with_nonce(20000, &edits, SessionNonce::generate());
        let plan = action(
            &planner(json!({"do_donate":true})),
            &before(&codec, [0, 0, 0], &[], 0),
            Some(&trace.plan),
        );
        assert!(plan
            .verify_success(
                &codec,
                &donation_ack(&codec, 10, 1),
                &after(&codec, [1, 0, 0], &[], 0),
                &trace.wire,
                &trace.after,
                8
            )
            .is_err());
    }
    let own = coins(20000, 0);
    let foreign = coins(20000, 0);
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&own.plan),
    );
    assert!(plan
        .verify_success(
            &codec,
            &donation_ack(&codec, 10, 1),
            &after(&codec, [1, 0, 0], &[], 0),
            &own.wire,
            &foreign.after,
            8
        )
        .is_err());
}

#[test]
fn evicted_coin_window_cannot_be_replaced_by_an_exact_latest_balance_delta() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut tracker = CoinTracker::new(SessionNonce::generate());
    let mut planned = None;
    let mut wire = None;
    for sequence in 1..=150 {
        let (command, value) = if sequence == 9 {
            (10305, json!({"assets":[{"label":1,"val":0}]}))
        } else if [4, 8].contains(&sequence) || sequence >= 13 {
            (10302, json!({"coin":if sequence >= 13 {0}else{20000}}))
        } else {
            (1199, json!({"time":NOW}))
        };
        tracker.remember(
            &codec,
            &packet(&codec, sequence, command, value),
            Instant::now(),
        );
        if sequence == 4 {
            planned = Some(tracker.snapshot());
        }
        if sequence == 8 {
            wire = Some(tracker.snapshot());
        }
    }
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        planned.as_ref(),
    );
    let observed = tracker.snapshot();
    assert_eq!(coin_value(&observed), Ok(0));
    assert!(plan
        .verify_success(
            &codec,
            &donation_ack(&codec, 10, 1),
            &after(&codec, [1, 0, 0], &[], 0),
            &wire.unwrap(),
            &observed,
            8
        )
        .is_err());
}

#[test]
fn complete_ack_identity_code_tail_body_and_receive_order_are_required() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 0);
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&coins.plan),
    );
    let current = after(&codec, [1, 0, 0], &[], 0);
    for fault in [
        "zero",
        "unknown",
        "bool",
        "tail",
        "body",
        "data",
        "stale",
        "wrong-command",
    ] {
        let mut ack = donation_ack(&codec, 10, 1);
        match fault {
            "zero" => ack = donation_ack(&codec, 10, 0),
            "unknown" => ack = donation_ack(&codec, 10, 2),
            "bool" => ack.data.as_mut().unwrap()["code"] = json!(true),
            "tail" => ack.tail = vec![1].into(),
            "body" => ack.body = vec![1].into(),
            "data" => {
                ack.data
                    .as_mut()
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove("msg");
            }
            "stale" => ack.sequence = 8,
            _ => ack = box_ack(&codec, 10, 1, 1),
        }
        assert!(
            plan.verify_success(&codec, &ack, &current, &coins.wire, &coins.after, 8)
                .is_err(),
            "{fault}"
        );
    }
    assert!(plan
        .verify_success(
            &codec,
            &donation_ack(&codec, 10, 1),
            &inspection(&codec, 5, 6, [1, 0, 0], &[], 0),
            &coins.wire,
            &coins.after,
            8
        )
        .is_err());
}

#[test]
fn donation_replanning_uses_newly_unlocked_boxes_only_after_a_confirmed_phase() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 0);
    let planner = planner(json!({"do_donate":true,"claim":true}));
    let original = before(&codec, [0, 0, 0], &[], 900);
    assert!(planner
        .preview(&original, Some(&coins.plan))
        .unwrap()
        .boxes
        .is_empty());
    let donation = action(&planner, &original, Some(&coins.plan));
    let current = after(&codec, [1, 0, 0], &[], 2000);
    donation
        .verify_success(
            &codec,
            &donation_ack(&codec, 10, 1),
            &current,
            &coins.wire,
            &coins.after,
            8,
        )
        .unwrap();
    // Runtime must durably settle the proof before making this next call.
    let box_plan = action(&planner, &current, Some(&coins.after));
    assert!(matches!(
        box_plan.action(),
        Action::DonationBox { box_id: 1, .. }
    ));
    assert_eq!(
        planner.preview(&current, Some(&coins.after)).unwrap().boxes,
        [1, 2]
    );
}

#[test]
fn box_proof_requires_exact_ack_id_claim_set_and_each_own_type_preserved() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(10000, 20000);
    let plan = action(
        &planner(json!({"claim":true})),
        &before(&codec, [0, 1, 0], &[], 1000),
        Some(&coins.plan),
    );
    let good = after(&codec, [0, 1, 0], &[1], u32::MAX);
    let proof = plan
        .verify_success(
            &codec,
            &box_ack(&codec, 10, 1, 1),
            &good,
            &coins.wire,
            &coins.after,
            8,
        )
        .unwrap();
    assert_eq!(proof.kind(), &BenefitKind::Box { box_id: 1 });
    assert_eq!(proof.own_counts(), (1, 1));
    assert_eq!(proof.claimed(), (&[][..], &[1][..]));
    assert_eq!(plan.expected_rewards().coin(), 10000);
    assert_eq!(plan.expected_rewards().personal_contribution(), 50);
    assert_eq!(
        proof.independent_evidence()["business"]["after"]["donation"]["protected"]["ownCounts"],
        json!([0, 1, 0])
    );
    for (own, claimed) in [
        ([0, 1, 0], vec![]),
        ([0, 1, 0], vec![1, 2]),
        ([1, 0, 0], vec![1]),
    ] {
        assert!(plan
            .verify_success(
                &codec,
                &box_ack(&codec, 10, 1, 1),
                &after(&codec, own, &claimed, 3000),
                &coins.wire,
                &coins.after,
                8
            )
            .is_err());
    }
    assert!(plan
        .verify_success(
            &codec,
            &box_ack(&codec, 10, 1, 2),
            &good,
            &coins.wire,
            &coins.after,
            8
        )
        .is_err());
}

#[test]
fn box_proof_cannot_drop_prior_claims_or_hide_a_coin_decrease() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 19999);
    let plan = action(
        &planner(json!({})),
        &before(&codec, [1, 0, 0], &[1], 3000),
        Some(&coins.plan),
    );
    assert!(matches!(
        plan.action(),
        Action::DonationBox { box_id: 2, .. }
    ));
    assert!(plan
        .verify_success(
            &codec,
            &box_ack(&codec, 10, 1, 2),
            &after(&codec, [1, 0, 0], &[2], 3000),
            &coins.wire,
            &coins.after,
            8
        )
        .is_err());
    assert!(plan
        .verify_success(
            &codec,
            &box_ack(&codec, 10, 1, 2),
            &after(&codec, [1, 0, 0], &[1, 2], 3000),
            &coins.wire,
            &coins.after,
            8
        )
        .is_err());
}

#[test]
fn box_preflight_is_fresh_and_does_not_retarget_after_own_claim_drift() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let plan = action(
        &planner(json!({})),
        &before(&codec, [1, 0, 0], &[], 3000),
        None,
    );
    assert_eq!(
        plan.check_preflight(&inspection(&codec, 5, 6, [1, 0, 0], &[], 3000), None),
        Ok(())
    );
    assert!(plan
        .check_preflight(&inspection(&codec, 5, 6, [1, 0, 0], &[1], 3000), None)
        .is_err());
    assert!(matches!(
        plan.action(),
        Action::DonationBox { box_id: 1, .. }
    ));
}

#[test]
fn preflight_full_business_reads_must_follow_original_shared_push_floor() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let original = before(&codec, [0, 1, 0], &[], 900);
    let push = SharedActivity::from_packet(
        &codec,
        &packet(&codec, 7, 13575, json!({"donate_exp":3000})),
    )
    .unwrap();
    let original = original.with_shared_activity(&push).unwrap();
    assert_eq!(original.cursor(), 7);
    let plan = action(&planner(json!({"claim":true})), &original, None);
    for (guild, own) in [(5, 6), (6, 7), (7, 8), (6, 9)] {
        assert_eq!(
            plan.check_preflight(&inspection(&codec, guild, own, [0, 1, 0], &[], 3000), None),
            Err(Error::Preflight),
            "guild@{guild}, own@{own}"
        );
    }
    for (guild, own) in [(8, 7), (9, 6), (7, 7)] {
        assert!(
            matches!(
                Inspection::from_packets(
                    &codec,
                    &role(),
                    &role_packet(&codec, 1, 9, "ns_300"),
                    &overview(&codec, guild, 9, "ns_300"),
                    Some(&packet(&codec, own, 13523, state([0, 1, 0], &[], 3000)))
                ),
                Err(Error::Packet)
            ),
            "constructor guild@{guild}, own@{own}"
        );
    }
    assert_eq!(
        plan.check_preflight(&inspection(&codec, 8, 9, [0, 1, 0], &[], 3000), None),
        Ok(())
    );
}

#[test]
fn original_coin_cursor_is_part_of_the_immutable_business_refresh_floor() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let trace = coins(20000, 20000);
    let push = SharedActivity::from_packet(
        &codec,
        &packet(&codec, 7, 13575, json!({"donate_exp":3000})),
    )
    .unwrap();
    let original = before(&codec, [0, 0, 0], &[], 900)
        .with_shared_activity(&push)
        .unwrap();
    let plan = action(
        &planner(json!({"do_donate":true})),
        &original,
        Some(&trace.wire),
    );
    assert_eq!(trace.wire.cursor(), 8);
    for (guild, own) in [(5, 6), (7, 8), (8, 9), (7, 10)] {
        assert_eq!(
            plan.check_preflight(
                &inspection(&codec, guild, own, [0, 0, 0], &[], 3000),
                Some(&trace.after)
            ),
            Err(Error::Preflight),
            "guild@{guild}, own@{own}"
        );
    }
    for (guild, own) in [(9, 8), (10, 7), (8, 8)] {
        assert!(
            matches!(
                Inspection::from_packets(
                    &codec,
                    &role(),
                    &role_packet(&codec, 1, 9, "ns_300"),
                    &overview(&codec, guild, 9, "ns_300"),
                    Some(&packet(&codec, own, 13523, state([0, 0, 0], &[], 3000)))
                ),
                Err(Error::Packet)
            ),
            "constructor guild@{guild}, own@{own}"
        );
    }
    assert_eq!(
        plan.check_preflight(
            &inspection(&codec, 9, 10, [0, 0, 0], &[], 3000),
            Some(&trace.after)
        ),
        Ok(())
    );
}

#[test]
fn retained_later_role_fact_also_precedes_every_fresh_business_reply() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let original = Inspection::from_packets(
        &codec,
        &role(),
        &role_packet(&codec, 9, 9, "ns_300"),
        &overview(&codec, 2, 9, "ns_300"),
        Some(&packet(&codec, 3, 13523, state([1, 0, 0], &[], 3000))),
    )
    .unwrap();
    assert_eq!(original.cursor(), 9);
    let plan = action(&planner(json!({"claim":true})), &original, None);
    let fresh = |guild, own| {
        Inspection::from_packets(
            &codec,
            &role(),
            &role_packet(&codec, 9, 9, "ns_300"),
            &overview(&codec, guild, 9, "ns_300"),
            Some(&packet(&codec, own, 13523, state([1, 0, 0], &[], 3000))),
        )
    };
    for (guild, own) in [(5, 6), (8, 9), (9, 10)] {
        let refreshed = fresh(guild, own).unwrap();
        assert_eq!(refreshed.native_role.sequence, 9);
        assert_eq!(
            plan.check_preflight(&refreshed, None),
            Err(Error::Preflight)
        );
    }
    for (guild, own) in [(10, 9), (9, 9)] {
        assert!(matches!(fresh(guild, own), Err(Error::Packet)));
    }
    let refreshed = fresh(10, 11).unwrap();
    assert_eq!(refreshed.native_role.sequence, 9);
    assert_eq!(plan.check_preflight(&refreshed, None), Ok(()));
}

#[test]
fn selected_identity_and_guild_switch_refuse_success_without_relabeling_the_action() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 0);
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&coins.plan),
    );
    for field in ["rid", "server", "name", "guild", "native-regression"] {
        let mut current = after(&codec, [1, 0, 0], &[], 0);
        match field {
            "rid" => current.selected.rid = 8,
            "server" => current.selected.server = "ns_301".into(),
            "name" => current.selected.name = "Other".into(),
            "guild" => current.guild = Some(Guild::new(10, "ns_300").unwrap()),
            _ => current.native_role.sequence = 0,
        }
        assert!(
            plan.verify_success(
                &codec,
                &donation_ack(&codec, 10, 1),
                &current,
                &coins.wire,
                &coins.after,
                8
            )
            .is_err(),
            "{field}"
        );
    }
}

#[test]
fn negative_ack_requires_unchanged_own_state_coin_and_complete_independent_postproof() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let coins = coins(20000, 20000);
    let plan = action(
        &planner(json!({"do_donate":true})),
        &before(&codec, [0, 0, 0], &[], 0),
        Some(&coins.plan),
    );
    let current = after(&codec, [0, 0, 0], &[], 3000);
    let rejection = plan
        .verify_rejection(
            &codec,
            &donation_ack(&codec, 10, 0),
            &current,
            &coins.wire,
            &coins.after,
        )
        .unwrap();
    assert_eq!(rejection.protected(), rejection.unchanged());
    assert!(matches!(rejection.action(), Action::DonateCoin { .. }));
    assert!(rejection.independent_evidence()["business"]["after"].is_object());
    for changed in [
        after(&codec, [1, 0, 0], &[], 3000),
        after(&codec, [0, 0, 0], &[1], 3000),
    ] {
        assert!(plan
            .verify_rejection(
                &codec,
                &donation_ack(&codec, 10, 0),
                &changed,
                &coins.wire,
                &coins.after
            )
            .is_err());
    }
    assert!(plan
        .verify_rejection(
            &codec,
            &donation_ack(&codec, 10, 2),
            &current,
            &coins.wire,
            &coins.after
        )
        .is_err());
    let changed = coins_with_nonce(
        20000,
        &[(9, 10305, json!({"assets":[{"label":1,"val":0}]}))],
        coins.plan.session_nonce(),
    );
    assert!(plan
        .verify_rejection(
            &codec,
            &donation_ack(&codec, 10, 0),
            &current,
            &coins.wire,
            &changed.after
        )
        .is_err());
}

#[test]
fn partial_box_failure_does_not_erase_an_earlier_verified_prefix_or_pick_a_later_box() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let planner = planner(json!({}));
    let coins = coins(10000, 20000);
    let original = before(&codec, [1, 0, 0], &[], 3000);
    let first = action(&planner, &original, Some(&coins.plan));
    let first_after = after(&codec, [1, 0, 0], &[1], 3000);
    let first_proof = first
        .verify_success(
            &codec,
            &box_ack(&codec, 10, 1, 1),
            &first_after,
            &coins.wire,
            &coins.after,
            8,
        )
        .unwrap();
    let second = action(&planner, &first_after, None);
    assert!(matches!(
        second.action(),
        Action::DonationBox { box_id: 2, .. }
    ));
    assert!(second.ack(&codec, &box_ack(&codec, 20, 2, 2), 1).is_err());
    assert_eq!(first_proof.kind(), &BenefitKind::Box { box_id: 1 });
    assert_eq!(first_proof.claimed().1, &[1]);
    assert_eq!(planner.preview(&first_after, None).unwrap().boxes, [2, 3]);
    // This pure planner has no executor: root must stop, not call next on an unknown phase.
}

#[test]
fn parser_and_planner_do_not_emit_commands_for_dry_disabled_or_no_ready_actions() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let observed = before(&codec, [1, 0, 0], &[1, 2, 3], 3000);
    for options in [
        json!({"do_donate":false,"claim":false}),
        json!({"types":[],"claim":false}),
        json!({"do_donate":true,"claim":true,"dry_run":true}),
    ] {
        let planner = planner(options);
        assert!(planner.options().requires_inspection());
        assert!(!matches!(
            planner.next(&observed, None).unwrap(),
            Next::Action(_)
        ));
    }
}
