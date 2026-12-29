use super::super::{Next, Planner, Rules};
use super::*;
use crate::{assets::CoinTracker, codec};
use serde_json::{json, Value};

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

fn role_value(gid: u32) -> Value {
    json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":70,
        "gid":gid,"gsrv_id":if gid == 0 { "" } else { "ns_300" }})
}

fn guild_value(gid: u32) -> Value {
    json!({"gid":gid,"gsrv_id":if gid == 0 { "" } else { "ns_300" }})
}

fn own_value(own: [u8; 3], claimed: &[u8], activity: u32) -> Value {
    json!({
        "donate_list":own.into_iter().enumerate()
            .map(|(index,num)| json!({"type":index+1,"num":num})).collect::<Vec<_>>(),
        "boxes":claimed.iter().map(|id| json!({"box_id":id})).collect::<Vec<_>>(),
        "donate_exp":activity,"day_send_num":0,"day_recv_num":0,
    })
}

struct Harness {
    codec: Codec,
    tracker: DonationTracker,
    coins: CoinTracker,
    sequence: u64,
}

impl Harness {
    fn new(own: [u8; 3], claimed: &[u8], activity: u32) -> Self {
        let nonce = SessionNonce::generate();
        let mut result = Self {
            codec: Codec::new(crate::PROTOCOL).unwrap(),
            tracker: DonationTracker::new(nonce),
            coins: CoinTracker::new(nonce),
            sequence: 0,
        };
        result.push(10301, role_value(9));
        result.push(13518, guild_value(9));
        result.push(13523, own_value(own, claimed, activity));
        result.push(10302, json!({"coin":21056,"gold":500,"red_gold":30}));
        result
    }

    fn offer(&mut self, packet: &Packet, at: Instant) {
        self.tracker.remember(&self.codec, packet, at);
        self.coins.remember(&self.codec, packet, at);
        self.sequence = self.sequence.max(packet.sequence);
    }

    fn push(&mut self, command: u16, values: Value) -> Packet {
        let packet = packet(&self.codec, self.sequence + 1, command, values);
        self.offer(&packet, Instant::now());
        packet
    }

    fn action(&self, options: Value) -> PlannedAction {
        let planner = Planner::new(Rules::bundled().unwrap(), Some(&options)).unwrap();
        let facts = self.tracker.snapshot().inspection(&self.codec).unwrap();
        match planner.next(&facts, Some(&self.coins.snapshot())).unwrap() {
            Next::Action(action) => *action,
            other => panic!("expected original planned action: {other:?}"),
        }
    }

    fn refresh(&mut self, own: [u8; 3], claimed: &[u8], activity: u32) {
        self.push(13518, guild_value(9));
        self.push(13523, own_value(own, claimed, activity));
        let coin = self.coins.snapshot().values().unwrap().coin().value();
        self.push(10302, json!({"coin":coin,"gold":500,"red_gold":30}));
    }

    fn predicate(&self, action: &PlannedAction) -> Result<OriginalActionPredicate, NativeError> {
        action.retained_predicate(
            &self.codec,
            &self.tracker.snapshot(),
            &self.coins.snapshot(),
        )
    }

    fn check(&self, predicate: &OriginalActionPredicate) -> Result<(), NativeError> {
        predicate.check(
            &self.codec,
            &self.tracker.snapshot(),
            &self.coins.snapshot(),
        )
    }
}

fn prepared_donation() -> (Harness, OriginalActionPredicate) {
    let mut harness = Harness::new([0, 0, 0], &[], 0);
    let action = harness.action(json!({"do_donate":true,"claim":true}));
    harness.refresh([0, 0, 0], &[], 0);
    let predicate = harness.predicate(&action).unwrap();
    (harness, predicate)
}

#[test]
fn native_raw_facts_keep_complete_packets_actual_nonce_and_all_receive_cursors() {
    let (mut harness, predicate) = prepared_donation();
    let at = Instant::now();
    let push = packet(
        &harness.codec,
        harness.sequence + 1,
        13575,
        json!({"donate_exp":1000}),
    );
    harness.offer(&push, at);
    harness.push(1199, json!({"time":1793621877u32}));
    let snapshot = harness.tracker.snapshot();
    assert_eq!(snapshot.cursor(), 9);
    assert_eq!(
        snapshot.session_nonce(),
        harness.coins.snapshot().session_nonce()
    );
    let retained = snapshot.packets().shared().unwrap();
    assert_eq!(retained.packet().body, push.body);
    assert_eq!(retained.packet().data, push.data);
    assert_eq!(retained.packet().tail, push.tail);
    assert_eq!(retained.observed_at(), at);
    assert_eq!(snapshot.packets().role().unwrap().packet().sequence, 1);
    assert_eq!(snapshot.packets().guild().unwrap().packet().sequence, 5);
    assert_eq!(snapshot.packets().own().unwrap().packet().sequence, 6);
    let inspection = snapshot.inspection(&harness.codec).unwrap();
    assert_eq!(inspection.state().unwrap().full_sequence(), 6);
    assert_eq!(inspection.state().unwrap().activity(), 1000);
    assert_eq!(inspection.state().unwrap().own_counts(), [0, 0, 0]);
    assert_eq!(snapshot.history_after(7).unwrap().len(), 2);
    assert_eq!(
        predicate.original_packets().own().unwrap().observed_at(),
        snapshot.retained_at(3).unwrap().observed_at(),
    );
    assert_eq!(
        predicate.prepared_packets().own().unwrap().observed_at(),
        snapshot.retained_at(6).unwrap().observed_at(),
    );
    harness.check(&predicate).unwrap();
}

#[test]
fn original_predicate_production_requires_both_exact_fresh_business_reads_and_coin_baseline() {
    let mut harness = Harness::new([0, 0, 0], &[], 0);
    let action = harness.action(json!({"do_donate":true}));
    assert!(harness.predicate(&action).is_err());
    harness.push(13575, json!({"donate_exp":1000}));
    assert!(
        harness.predicate(&action).is_err(),
        "shared activity is not a fresh own reply"
    );
    harness.push(13518, guild_value(9));
    assert!(
        harness.predicate(&action).is_err(),
        "guild refresh cannot reuse an older own packet"
    );
    harness.push(13523, own_value([0, 0, 0], &[], 1000));
    assert!(
        harness.predicate(&action).is_err(),
        "donation needs a new full coin observation"
    );
    harness.push(10302, json!({"coin":21056,"gold":500,"red_gold":30}));
    let predicate = harness.predicate(&action).unwrap();
    assert_eq!(predicate.captured_cursor(), 8);
    harness.check(&predicate).unwrap();
}

#[test]
fn actual_shared_floor_must_precede_both_new_full_business_packets() {
    let mut harness = Harness::new([0, 0, 0], &[], 0);
    harness.push(13575, json!({"donate_exp":999}));
    let action = harness.action(json!({"do_donate":true}));
    harness.push(13523, own_value([0, 0, 0], &[], 999));
    harness.push(10302, json!({"coin":21056}));
    assert!(
        harness.predicate(&action).is_err(),
        "overview2 is below original shared floor5"
    );
    harness.refresh([0, 0, 0], &[], 999);
    harness.predicate(&action).unwrap();
}

#[test]
fn monotonic_shared_growth_keeps_original_action_and_never_changes_own_proof() {
    let (mut harness, predicate) = prepared_donation();
    for activity in [50, 1000, 2000, 3000] {
        harness.push(13575, json!({"donate_exp":activity}));
        harness.check(&predicate).unwrap();
    }
    let latest = harness
        .tracker
        .snapshot()
        .inspection(&harness.codec)
        .unwrap();
    assert_eq!(latest.state().unwrap().own_total(), 0);
    assert_eq!(latest.state().unwrap().full_sequence(), 6);
    assert!(latest.state().unwrap().claimed().is_empty());
    assert!(matches!(predicate.action(), Action::DonateCoin { .. }));
    assert_eq!(predicate.action().values(), json!({"type":1}));
    assert_eq!(
        predicate.planned_coin().values().unwrap().coin().value(),
        21056
    );
    assert_eq!(
        predicate
            .original_packets()
            .own()
            .unwrap()
            .packet()
            .sequence,
        3
    );
    assert_eq!(
        predicate
            .prepared_packets()
            .own()
            .unwrap()
            .packet()
            .sequence,
        6
    );
}

#[test]
fn shared_growth_keeps_the_original_lowest_box_without_retargeting_or_double_donation() {
    let mut harness = Harness::new([1, 0, 0], &[], 1000);
    let action = harness.action(json!({"do_donate":true,"claim":true}));
    harness.refresh([1, 0, 0], &[], 1000);
    let predicate = harness.predicate(&action).unwrap();
    assert_eq!(predicate.action().values(), json!({"box_id":1}));
    harness.push(13575, json!({"donate_exp":3000}));
    harness.check(&predicate).unwrap();
    assert!(matches!(
        predicate.action(),
        Action::DonationBox { box_id: 1, .. }
    ));
    harness.push(13523, own_value([1, 0, 0], &[1], 3000));
    assert_eq!(
        harness.check(&predicate),
        Err(NativeError::ProtectedChanged)
    );
}

#[test]
fn any_own_type_claimed_or_day_counter_change_refuses_and_cannot_be_hidden_by_returning() {
    for fault in ["type1", "type2", "type3", "claimed", "daySend", "dayRecv"] {
        let (mut harness, predicate) = prepared_donation();
        let mut changed = own_value([0, 0, 0], &[], 0);
        match fault {
            "type1" => changed["donate_list"][0]["num"] = json!(1),
            "type2" => changed["donate_list"][1]["num"] = json!(1),
            "type3" => changed["donate_list"][2]["num"] = json!(1),
            "claimed" => changed["boxes"] = json!([{"box_id":1}]),
            "daySend" => changed["day_send_num"] = json!(1),
            "dayRecv" => changed["day_recv_num"] = json!(1),
            _ => unreachable!(),
        }
        harness.push(13523, changed);
        assert_eq!(
            harness.check(&predicate),
            Err(NativeError::ProtectedChanged),
            "{fault}"
        );
        harness.push(13523, own_value([0, 0, 0], &[], 0));
        assert_eq!(
            harness.check(&predicate),
            Err(NativeError::ProtectedChanged),
            "{fault}"
        );
    }
}

#[test]
fn later_complete_native_own_reply_is_allowed_only_when_all_protected_fields_stay_equal() {
    let (mut harness, predicate) = prepared_donation();
    harness.push(13518, guild_value(9));
    assert!(
        harness.check(&predicate).is_err(),
        "new overview cannot reuse older own state"
    );
    harness.push(13523, own_value([0, 0, 0], &[], 1000));
    harness.check(&predicate).unwrap();
    harness.push(10302, json!({"coin":21056}));
    harness.check(&predicate).unwrap();
}

#[test]
fn latest_malformed_role_guild_own_and_shared_facts_never_fall_back_to_previous_valid_packets() {
    for command in [10301, 13518, 13523, 13575] {
        for fault in ["body", "data", "tail"] {
            let (mut harness, predicate) = prepared_donation();
            let values = match command {
                10301 => role_value(9),
                13518 => guild_value(9),
                13523 => own_value([0, 0, 0], &[], 0),
                13575 => json!({"donate_exp":1000}),
                _ => unreachable!(),
            };
            let mut bad = packet(&harness.codec, harness.sequence + 1, command, values);
            match fault {
                "body" => bad.body = vec![0].into(),
                "data" => bad.data = Some(json!({})),
                _ => bad.tail = vec![7].into(),
            }
            harness.offer(&bad, Instant::now());
            let snapshot = harness.tracker.snapshot();
            assert!(
                snapshot.inspection(&harness.codec).is_err(),
                "{command}:{fault}"
            );
            assert!(snapshot.last_invalidation().is_some(), "{command}:{fault}");
            assert_eq!(
                harness.check(&predicate),
                Err(NativeError::Invalidated),
                "{command}:{fault}"
            );
            let latest = match command {
                10301 => snapshot.packets().role(),
                13518 => snapshot.packets().guild(),
                13523 => snapshot.packets().own(),
                _ => snapshot.packets().shared(),
            }
            .unwrap();
            assert_eq!(latest.packet().sequence, bad.sequence);
            assert_eq!(latest.packet().body, bad.body);
        }
    }
}

#[test]
fn unknown_or_duplicated_native_donation_types_and_boxes_invalidate_the_latest_own_fact() {
    for fault in ["unknownType", "duplicateType", "unknownBox", "duplicateBox"] {
        let (mut harness, predicate) = prepared_donation();
        let mut values = own_value([0, 0, 0], &[], 0);
        match fault {
            "unknownType" => values["donate_list"][0]["type"] = json!(4),
            "duplicateType" => values["donate_list"][1]["type"] = json!(1),
            "unknownBox" => values["boxes"] = json!([{"box_id":4}]),
            "duplicateBox" => values["boxes"] = json!([{"box_id":1},{"box_id":1}]),
            _ => unreachable!(),
        }
        harness.push(13523, values);
        assert!(
            harness
                .tracker
                .snapshot()
                .inspection(&harness.codec)
                .is_err(),
            "{fault}"
        );
        assert_eq!(
            harness.check(&predicate),
            Err(NativeError::Invalidated),
            "{fault}"
        );
    }
}

#[test]
fn malformed_and_regressed_shared_pushes_need_a_full_own_reply_to_restore_eligibility() {
    for malformed in [false, true] {
        let (mut harness, predicate) = prepared_donation();
        harness.push(13575, json!({"donate_exp":2000}));
        if malformed {
            let mut bad = packet(
                &harness.codec,
                harness.sequence + 1,
                13575,
                json!({"donate_exp":2100}),
            );
            bad.body = vec![0].into();
            harness.offer(&bad, Instant::now());
        } else {
            harness.push(13575, json!({"donate_exp":1500}));
        }
        harness.push(13575, json!({"donate_exp":3000}));
        assert!(harness
            .tracker
            .snapshot()
            .inspection(&harness.codec)
            .is_err());
        harness.push(13523, own_value([0, 0, 0], &[], 3000));
        assert!(harness
            .tracker
            .snapshot()
            .inspection(&harness.codec)
            .is_ok());
        assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
    }
}

#[test]
fn malformed_own_healing_does_not_uncontaminate_the_original_action_but_new_plan_can_start() {
    let (mut harness, predicate) = prepared_donation();
    let mut bad = packet(
        &harness.codec,
        harness.sequence + 1,
        13523,
        own_value([0, 0, 0], &[], 0),
    );
    bad.tail = vec![1].into();
    harness.offer(&bad, Instant::now());
    harness.refresh([0, 0, 0], &[], 0);
    assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
    let next = harness.action(json!({"do_donate":true}));
    harness.refresh([0, 0, 0], &[], 0);
    let restored = harness.predicate(&next).unwrap();
    harness.check(&restored).unwrap();
    assert!(harness.tracker.snapshot().last_invalidation().is_some());
}

#[test]
fn role_or_guild_switch_and_return_cannot_hide_an_intervening_context_change() {
    for command in [10301, 13518] {
        let (mut harness, predicate) = prepared_donation();
        harness.push(
            command,
            if command == 10301 {
                role_value(10)
            } else {
                guild_value(10)
            },
        );
        assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
        harness.push(10301, role_value(9));
        harness.refresh([0, 0, 0], &[], 0);
        assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
    }
    for field in ["rid", "srv_id", "name"] {
        let (mut harness, predicate) = prepared_donation();
        let mut changed = role_value(9);
        changed[field] = match field {
            "rid" => json!(8),
            "srv_id" => json!("ns_301"),
            _ => json!("Other"),
        };
        harness.push(10301, changed);
        assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
    }
}

#[test]
fn actual_nonce_and_current_coin_observation_are_required_even_for_zero_cost_box_predicates() {
    let (harness, predicate) = prepared_donation();
    let mut other = Harness::new([0, 0, 0], &[], 0);
    other.refresh([0, 0, 0], &[], 0);
    assert_eq!(other.check(&predicate), Err(NativeError::Session));
    let mut box_harness = Harness::new([1, 0, 0], &[], 1000);
    let planner = Planner::new(Rules::bundled().unwrap(), Some(&json!({"claim":true}))).unwrap();
    let inspection = box_harness
        .tracker
        .snapshot()
        .inspection(&box_harness.codec)
        .unwrap();
    let Next::Action(unbound) = planner.next(&inspection, None).unwrap() else {
        panic!("box plan")
    };
    box_harness.refresh([1, 0, 0], &[], 1000);
    assert!(
        box_harness.predicate(&unbound).is_err(),
        "no original nonce-bound coin observation"
    );
    let facts = harness.tracker.snapshot();
    assert!(predicate
        .check(&harness.codec, &facts, &other.coins.snapshot())
        .is_err());
}

#[test]
fn coin_changes_and_restore_or_invalid_native_assets_never_preserve_the_pinned_coin() {
    for invalid in [false, true] {
        let (mut harness, predicate) = prepared_donation();
        if invalid {
            let mut bad = packet(
                &harness.codec,
                harness.sequence + 1,
                10305,
                json!({"assets":[{"label":1,"val":21056}]}),
            );
            bad.body = vec![0].into();
            harness.offer(&bad, Instant::now());
        } else {
            harness.push(10305, json!({"assets":[{"label":1,"val":20000}]}));
        }
        assert!(harness.check(&predicate).is_err());
        harness.push(10302, json!({"coin":21056}));
        assert!(harness.check(&predicate).is_err());
    }
}

#[test]
fn a_good_coin_snapshot_from_an_older_cursor_is_not_a_joint_actor_observation() {
    let (mut harness, predicate) = prepared_donation();
    let old = harness.coins.snapshot();
    harness.push(1199, json!({"time":1793621877u32}));
    assert_eq!(
        predicate.check(&harness.codec, &harness.tracker.snapshot(), &old),
        Err(NativeError::Cursor)
    );
    harness.check(&predicate).unwrap();
}

#[test]
fn original_planner_packet_must_match_the_retained_native_fact_not_just_selected_identity() {
    let mut harness = Harness::new([0, 0, 0], &[], 0);
    let facts = harness.tracker.snapshot();
    let mut guild = guild_value(9);
    guild["exp"] = json!(999);
    let forged = packet(&harness.codec, 2, 13518, guild);
    let inspection = Inspection::from_packets(
        &harness.codec,
        &Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 70,
        },
        facts.packets().role().unwrap().packet(),
        &forged,
        Some(facts.packets().own().unwrap().packet()),
    )
    .unwrap();
    let planner =
        Planner::new(Rules::bundled().unwrap(), Some(&json!({"do_donate":true}))).unwrap();
    let Next::Action(action) = planner
        .next(&inspection, Some(&harness.coins.snapshot()))
        .unwrap()
    else {
        panic!("donation plan")
    };
    harness.refresh([0, 0, 0], &[], 0);
    assert_eq!(harness.predicate(&action).err(), Some(NativeError::History));
}

#[test]
fn missing_evicted_and_gapped_windows_refuse_instead_of_using_older_valid_native_facts() {
    for fault in ["eviction", "gap", "regression", "zero", "limit"] {
        let (mut harness, predicate) = prepared_donation();
        match fault {
            "eviction" => {
                for _ in 0..130 {
                    harness.push(1199, json!({"time":1793621877u32}));
                }
                assert!(harness
                    .tracker
                    .snapshot()
                    .inspection(&harness.codec)
                    .is_ok());
                assert_eq!(harness.check(&predicate), Err(NativeError::History));
            }
            "limit" => {
                let mut too_large = packet(
                    &harness.codec,
                    harness.sequence + 1,
                    13523,
                    own_value([0, 0, 0], &[], 0),
                );
                too_large.body = vec![0; FACT_BYTES + 1].into();
                harness.offer(&too_large, Instant::now());
                assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
            }
            _ => {
                let sequence = match fault {
                    "gap" => harness.sequence + 2,
                    "zero" => 0,
                    _ => 1,
                };
                let unexpected = packet(
                    &harness.codec,
                    sequence,
                    1199,
                    json!({"time":1793621877u32}),
                );
                harness.offer(&unexpected, Instant::now());
                assert!(harness
                    .tracker
                    .snapshot()
                    .inspection(&harness.codec)
                    .is_err());
                assert_eq!(harness.check(&predicate), Err(NativeError::Invalidated));
            }
        }
    }
}

#[test]
fn byte_eviction_refuses_a_window_even_before_the_event_count_limit() {
    let (mut harness, predicate) = prepared_donation();
    let mut role = role_value(9);
    role["signature"] = json!("a".repeat(65535));
    for _ in 0..20 {
        harness.push(10301, role.clone());
    }
    let snapshot = harness.tracker.snapshot();
    assert!(snapshot.history.len() < HISTORY_LIMIT);
    assert!(snapshot.history_bytes <= HISTORY_BYTES);
    assert_eq!(harness.check(&predicate), Err(NativeError::History));
}

#[test]
fn explicit_no_guild_is_current_idle_inspection_and_cannot_produce_a_donation_predicate() {
    let nonce = SessionNonce::generate();
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut tracker = DonationTracker::new(nonce);
    tracker.remember(
        &codec,
        &packet(&codec, 1, 10301, role_value(0)),
        Instant::now(),
    );
    tracker.remember(
        &codec,
        &packet(&codec, 2, 13518, guild_value(0)),
        Instant::now(),
    );
    let inspection = tracker.snapshot().inspection(&codec).unwrap();
    assert!(inspection.guild().is_none());
    assert!(inspection.state().is_none());
    let planner =
        Planner::new(Rules::bundled().unwrap(), Some(&json!({"do_donate":true}))).unwrap();
    assert!(matches!(
        planner.next(&inspection, None).unwrap(),
        Next::Idle(_)
    ));
}

#[test]
fn missing_latest_facts_are_not_rebuilt_from_other_snapshots_or_a_shared_activity_push() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut tracker = DonationTracker::new(SessionNonce::generate());
    assert!(tracker.snapshot().inspection(&codec).is_err());
    for (sequence, command, values) in [
        (1, 13575, json!({"donate_exp":3000})),
        (2, 10301, role_value(9)),
        (3, 13518, guild_value(9)),
    ] {
        tracker.remember(
            &codec,
            &packet(&codec, sequence, command, values),
            Instant::now(),
        );
        assert!(tracker.snapshot().inspection(&codec).is_err());
    }
    tracker.remember(
        &codec,
        &packet(&codec, 4, 13523, own_value([0, 2, 0], &[1], 3000)),
        Instant::now(),
    );
    let inspection = tracker.snapshot().inspection(&codec).unwrap();
    assert_eq!(inspection.state().unwrap().own_counts(), [0, 2, 0]);
    assert_eq!(inspection.state().unwrap().claimed(), [1]);
    assert_eq!(inspection.state().unwrap().full_sequence(), 4);
}

fn original_prefix() -> (Harness, Packet, Packet, Packet) {
    let nonce = SessionNonce::generate();
    let mut harness = Harness {
        codec: Codec::new(crate::PROTOCOL).unwrap(),
        tracker: DonationTracker::new(nonce),
        coins: CoinTracker::new(nonce),
        sequence: 0,
    };
    let role = harness.push(10301, role_value(9));
    let guild = harness.push(13518, guild_value(9));
    let own = harness.push(13523, own_value([0, 0, 0], &[], 0));
    (harness, role, guild, own)
}

fn action_from_original_packets(
    harness: &Harness,
    role: &Packet,
    guild: &Packet,
    own: &Packet,
    shared: Option<&Packet>,
) -> PlannedAction {
    let mut inspection = Inspection::from_packets(
        &harness.codec,
        &Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 70,
        },
        role,
        guild,
        Some(own),
    )
    .unwrap();
    if let Some(shared) = shared {
        inspection = inspection
            .with_shared_activity(&SharedActivity::from_packet(&harness.codec, shared).unwrap())
            .unwrap();
    }
    let planner = Planner::new(
        Rules::bundled().unwrap(),
        Some(&json!({"do_donate":true,"claim":false})),
    )
    .unwrap();
    let Next::Action(action) = planner
        .next(&inspection, Some(&harness.coins.snapshot()))
        .unwrap()
    else {
        panic!("original packet donation plan")
    };
    *action
}

fn exact_preflight_and_original_raw_facts_pass(harness: &Harness, action: &PlannedAction) {
    let snapshot = harness.tracker.snapshot();
    let inspection = snapshot.inspection(&harness.codec).unwrap();
    action
        .check_preflight(&inspection, Some(&harness.coins.snapshot()))
        .unwrap();
    assert!(matches_fact(
        &harness.codec,
        &snapshot,
        &action.before.native_role
    ));
    assert!(matches_fact(
        &harness.codec,
        &snapshot,
        &action.before.overview
    ));
    let state = action.before.state.as_ref().unwrap();
    assert!(matches_fact(&harness.codec, &snapshot, &state.full));
    if let Some(shared) = &state.shared {
        assert!(matches_fact(&harness.codec, &snapshot, &shared.fact));
    }
}

#[test]
fn original_own_change_and_return_before_later_role_cannot_form_a_coherent_action() {
    let (mut harness, _, guild, old_own) = original_prefix();
    assert_eq!(old_own.sequence, 3);
    assert_eq!(
        harness.push(13523, own_value([1, 0, 0], &[], 0)).sequence,
        4
    );
    assert_eq!(
        harness.push(13523, own_value([0, 0, 0], &[], 0)).sequence,
        5
    );
    let role = harness.push(10301, role_value(9));
    assert_eq!(role.sequence, 6);
    assert_eq!(harness.push(10302, json!({"coin":21056})).sequence, 7);
    let action = action_from_original_packets(&harness, &role, &guild, &old_own, None);
    assert_eq!(action.before.cursor(), 6);
    assert_eq!(action.coin.as_ref().unwrap().cursor(), 7);
    harness.refresh([0, 0, 0], &[], 0);
    assert_eq!(harness.sequence, 10);
    exact_preflight_and_original_raw_facts_pass(&harness, &action);
    let snapshot = harness.tracker.snapshot();
    assert_eq!(snapshot.retained_at(4).unwrap().packet().sequence, 4);
    assert_eq!(snapshot.retained_at(5).unwrap().packet().sequence, 5);
    assert_eq!(
        harness.predicate(&action).err(),
        Some(NativeError::Coherence)
    );
}

#[test]
fn actual_latest_own_at_the_original_observation_is_a_valid_new_action() {
    let (mut harness, _, guild, _) = original_prefix();
    harness.push(13523, own_value([1, 0, 0], &[], 0));
    let own = harness.push(13523, own_value([0, 0, 0], &[], 0));
    let role = harness.push(10301, role_value(9));
    harness.push(10302, json!({"coin":21056}));
    assert_eq!(own.sequence, 5);
    assert_eq!(role.sequence, 6);
    let action = action_from_original_packets(&harness, &role, &guild, &own, None);
    let original = harness.tracker.snapshot();
    assert_eq!(
        original.packets().own().unwrap().packet().sequence,
        own.sequence
    );
    assert_eq!(
        original
            .inspection(&harness.codec)
            .unwrap()
            .state()
            .unwrap()
            .full_sequence(),
        5
    );
    harness.refresh([0, 0, 0], &[], 0);
    exact_preflight_and_original_raw_facts_pass(&harness, &action);
    let predicate = harness.predicate(&action).unwrap();
    assert_eq!(
        predicate.original_packets().own().unwrap().packet().body,
        own.body
    );
    assert_eq!(
        predicate.original_packets().own().unwrap().observed_at(),
        original.packets().own().unwrap().observed_at(),
    );
    assert_eq!(
        predicate
            .prepared_packets()
            .own()
            .unwrap()
            .packet()
            .sequence,
        9
    );
    harness.check(&predicate).unwrap();
    harness.push(13575, json!({"donate_exp":1000}));
    harness.check(&predicate).unwrap();
}

#[test]
fn original_malformed_own_or_shared_before_later_role_refuses_but_healed_new_plan_passes() {
    for command in [13523, 13575] {
        let (mut harness, _, guild, old_own) = original_prefix();
        let values = if command == 13523 {
            own_value([0, 0, 0], &[], 0)
        } else {
            json!({"donate_exp":0})
        };
        let mut bad = packet(&harness.codec, 4, command, values);
        bad.tail = vec![1].into();
        harness.offer(&bad, Instant::now());
        let healed = harness.push(13523, own_value([0, 0, 0], &[], 0));
        let role = harness.push(10301, role_value(9));
        harness.push(10302, json!({"coin":21056}));
        assert_eq!(healed.sequence, 5);
        assert_eq!(role.sequence, 6);
        let snapshot = harness.tracker.snapshot();
        assert_eq!(snapshot.last_invalidation().unwrap().sequence(), 4);
        assert!(snapshot.inspection(&harness.codec).is_ok());
        let stale = action_from_original_packets(&harness, &role, &guild, &old_own, None);
        let current = harness.action(json!({"do_donate":true,"claim":false}));
        assert_eq!(current.before.state.as_ref().unwrap().full.sequence, 5);
        harness.refresh([0, 0, 0], &[], 0);
        exact_preflight_and_original_raw_facts_pass(&harness, &stale);
        assert_eq!(
            harness.predicate(&stale).err(),
            Some(NativeError::Coherence),
            "{command}"
        );
        let predicate = harness.predicate(&current).unwrap();
        harness.check(&predicate).unwrap();
    }
}

#[test]
fn an_original_observation_with_an_unhealed_shared_floor_is_not_current_eligibility() {
    let (mut harness, _, guild, own) = original_prefix();
    let mut bad = packet(&harness.codec, 4, 13575, json!({"donate_exp":1000}));
    bad.body = vec![0].into();
    harness.offer(&bad, Instant::now());
    let shared = harness.push(13575, json!({"donate_exp":2000}));
    let role = harness.push(10301, role_value(9));
    harness.push(10302, json!({"coin":21056}));
    assert_eq!(shared.sequence, 5);
    assert!(harness
        .tracker
        .snapshot()
        .inspection(&harness.codec)
        .is_err());
    let stale = action_from_original_packets(&harness, &role, &guild, &own, Some(&shared));
    let snapshot = harness.tracker.snapshot();
    let observation = &snapshot
        .history
        .iter()
        .find(|event| event.sequence == 6)
        .unwrap()
        .observation;
    assert_eq!(observation.own, Some(3));
    assert_eq!(observation.shared, Some(5));
    assert_eq!(observation.eligibility_invalid_at, Some(4));
    harness.refresh([0, 0, 0], &[], 2000);
    exact_preflight_and_original_raw_facts_pass(&harness, &stale);
    assert_eq!(
        harness.predicate(&stale).err(),
        Some(NativeError::Coherence)
    );
    let current = harness.action(json!({"do_donate":true,"claim":false}));
    harness.refresh([0, 0, 0], &[], 2000);
    let predicate = harness.predicate(&current).unwrap();
    harness.check(&predicate).unwrap();
}

#[test]
fn an_original_role_context_floor_requires_its_own_later_business_facts() {
    let (mut harness, _, guild, own) = original_prefix();
    harness.push(10301, role_value(10));
    harness.push(10301, role_value(9));
    let role = harness.push(10301, role_value(9));
    harness.push(10302, json!({"coin":21056}));
    assert_eq!(role.sequence, 6);
    assert!(harness
        .tracker
        .snapshot()
        .inspection(&harness.codec)
        .is_err());
    let stale = action_from_original_packets(&harness, &role, &guild, &own, None);
    let snapshot = harness.tracker.snapshot();
    let observation = &snapshot
        .history
        .iter()
        .find(|event| event.sequence == 6)
        .unwrap()
        .observation;
    assert_eq!(observation.guild, Some(2));
    assert_eq!(observation.own, Some(3));
    assert_eq!(observation.business_after, 5);
    harness.refresh([0, 0, 0], &[], 0);
    exact_preflight_and_original_raw_facts_pass(&harness, &stale);
    assert_eq!(
        harness.predicate(&stale).err(),
        Some(NativeError::Coherence)
    );
    let current = harness.action(json!({"do_donate":true,"claim":false}));
    harness.refresh([0, 0, 0], &[], 0);
    let predicate = harness.predicate(&current).unwrap();
    harness.check(&predicate).unwrap();
}

#[test]
fn mixed_stale_role_guild_shared_or_omitted_shared_never_replace_one_original_observation() {
    for fault in ["role", "guild", "shared", "sharedOmitted"] {
        let (mut harness, first_role, first_guild, first_own) = original_prefix();
        let (role, guild, own, shared, activity) = match fault {
            "role" => {
                let mut later = role_value(9);
                later["lev"] = json!(71);
                harness.push(10301, later);
                let guild = harness.push(13518, guild_value(9));
                let own = harness.push(13523, own_value([0, 0, 0], &[], 0));
                (first_role, guild, own, None, 0)
            }
            "guild" => {
                let mut later = guild_value(9);
                later["exp"] = json!(999);
                harness.push(13518, later);
                let own = harness.push(13523, own_value([0, 0, 0], &[], 0));
                let role = harness.push(10301, role_value(9));
                (role, first_guild, own, None, 0)
            }
            _ => {
                let shared = harness.push(13575, json!({"donate_exp":1000}));
                harness.push(13575, json!({"donate_exp":2000}));
                let role = harness.push(10301, role_value(9));
                let selected = if fault == "shared" {
                    Some(shared)
                } else {
                    None
                };
                (role, first_guild, first_own, selected, 2000)
            }
        };
        harness.push(10302, json!({"coin":21056}));
        assert_eq!(harness.sequence, 7);
        let stale = action_from_original_packets(&harness, &role, &guild, &own, shared.as_ref());
        let current = harness.action(json!({"do_donate":true,"claim":false}));
        harness.refresh([0, 0, 0], &[], activity);
        exact_preflight_and_original_raw_facts_pass(&harness, &stale);
        assert_eq!(
            harness.predicate(&stale).err(),
            Some(NativeError::Coherence),
            "{fault}"
        );
        let predicate = harness.predicate(&current).unwrap();
        harness.check(&predicate).unwrap();
    }
}

#[test]
fn an_evicted_original_checkpoint_refuses_even_if_raw_facts_and_later_window_remain() {
    let mut harness = Harness::new([0, 0, 0], &[], 0);
    let original = harness
        .tracker
        .snapshot()
        .inspection(&harness.codec)
        .unwrap();
    assert_eq!(original.cursor(), 3);
    for _ in 0..127 {
        harness.push(1199, json!({"time":1793621877u32}));
    }
    let snapshot = harness.tracker.snapshot();
    assert_eq!(snapshot.cursor(), 131);
    assert_eq!(snapshot.history_floor, original.cursor());
    assert_eq!(
        snapshot.history_after(original.cursor()).unwrap().len(),
        HISTORY_LIMIT
    );
    assert!(snapshot
        .history
        .iter()
        .all(|event| event.sequence > original.cursor()));
    assert!(matches_fact(
        &harness.codec,
        &snapshot,
        &original.native_role
    ));
    assert!(matches_fact(&harness.codec, &snapshot, &original.overview));
    assert!(matches_fact(
        &harness.codec,
        &snapshot,
        &original.state.as_ref().unwrap().full
    ));
    assert_eq!(
        original_facts_retained(&harness.codec, &snapshot, &original),
        Err(NativeError::History),
    );
    harness.refresh([0, 0, 0], &[], 0);
    let current = harness.action(json!({"do_donate":true,"claim":false}));
    assert_eq!(current.before.cursor(), 133);
    assert!(current.before.native_role.sequence < harness.tracker.snapshot().history_floor);
    harness.refresh([0, 0, 0], &[], 0);
    let predicate = harness.predicate(&current).unwrap();
    harness.check(&predicate).unwrap();
}
