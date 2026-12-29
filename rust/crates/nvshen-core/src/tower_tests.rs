use super::*;
use crate::{assets::WalletTracker, codec};
use std::time::Instant;

const NOW: i64 = 1_793_621_877;

fn codec() -> Codec {
    Codec::new(crate::PROTOCOL).unwrap()
}

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "TowerFixture".into(),
        level: 70,
    }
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

fn quota_value(count: u8, bought: u8, max: u32) -> Value {
    json!({
        "result": 1, "msg": "", "max_tower": max, "count": count,
        "buy_count": bought,
        "award_list": [{"id": 10, "status": 0}, {"id": 20, "status": 1}]
    })
}

fn daily_value(value: u32, finish: u8) -> Value {
    json!({"quest_list": [{
        "id": QUEST_ID, "finish": finish, "accept_time": 1_793_600_000_u32,
        "progress": [{
            "id": 1, "finish": u8::from(value == DAILY_GOAL),
            "target": 0, "target_val": DAILY_GOAL, "value": value,
            "ext_data": [{"key": 1, "value": 7}]
        }]
    }]})
}

fn ack(codec: &Codec, command: u16, result: u8, count: u8, bought: u8) -> TowerAck {
    TowerAck::from_packet(
        codec,
        &packet(
            codec,
            8,
            command,
            json!({"result": result, "msg": "", "count": count, "buy_count": bought}),
        ),
    )
    .unwrap()
}

struct Fixture {
    nonce: SessionNonce,
    base: u64,
    quota: Value,
    daily: Value,
    combat: u8,
    gold: u32,
    red: u32,
    now: i64,
    selected: Role,
}

impl Fixture {
    fn new(nonce: SessionNonce, base: u64, count: u8, bought: u8, progress: u32) -> Self {
        Self {
            nonce,
            base,
            quota: quota_value(count, bought, 77),
            daily: daily_value(progress, u8::from(progress == DAILY_GOAL)),
            combat: 0,
            gold: 1000,
            red: 0,
            now: NOW,
            selected: role(),
        }
    }

    fn build(&self, codec: &Codec) -> Result<TowerInspection, TowerError> {
        let role = packet(
            codec,
            self.base + 1,
            10301,
            json!({
                "rid": self.selected.rid, "srv_id": self.selected.server_id,
                "name": self.selected.name, "lev": self.selected.level
            }),
        );
        let quota = packet(codec, self.base + 2, 11320, self.quota.clone());
        let daily = packet(codec, self.base + 3, 10400, self.daily.clone());
        let combat = packet(
            codec,
            self.base + 4,
            20030,
            json!({"is_in_combat": self.combat}),
        );
        let wallet = packet(
            codec,
            self.base + 5,
            10302,
            json!({"gold": self.gold, "red_gold": self.red, "coin": 20000}),
        );
        let clock = packet(codec, self.base + 6, 1199, json!({"time": self.now}));
        let mut tracker = WalletTracker::new(self.nonce);
        tracker.full(wallet.sequence, wallet.data.as_ref(), Instant::now());
        TowerInspection::from_packets(
            codec,
            &self.selected,
            crate::spending::server_day(self.now).map_err(|_| TowerError::Day)?,
            &tracker.snapshot(),
            TowerPackets {
                role: &role,
                quota: &quota,
                daily: &daily,
                combat: &combat,
                wallet: &wallet,
                clock: &clock,
            },
        )
    }
}

fn planner(options: Value) -> TowerPlanner {
    TowerPlanner::new(
        TowerRules::bundled().unwrap(),
        TowerOptions::parse(Some(&options)).unwrap(),
    )
}

fn sweep(planner: &TowerPlanner, inspection: &TowerInspection) -> PlannedSweep {
    match planner
        .next(Some(inspection), &ConfirmedPrefix::empty())
        .unwrap()
    {
        Next::Sweep(step) => *step,
        other => panic!("expected a pure sweep proposal, got {other:?}"),
    }
}

fn buy(planner: &TowerPlanner, inspection: &TowerInspection) -> PlannedBuy {
    match planner
        .next(Some(inspection), &ConfirmedPrefix::empty())
        .unwrap()
    {
        Next::BuyFirst(step) => *step,
        other => panic!("expected a pure first-buy proposal, got {other:?}"),
    }
}

#[test]
fn options_keep_all_six_original_defaults_zero_and_false() {
    let defaults = TowerOptions::parse(None).unwrap();
    assert_eq!(
        defaults.saved_values(),
        json!({
            "times": 3, "max_buy": 1, "daily_only": true,
            "sweep_to": 0, "dry_run": false, "mode": "sweep"
        })
    );
    let zero = TowerOptions::parse(Some(&json!({
        "times": 0, "max_buy": 0, "daily_only": false,
        "sweep_to": 0, "dry_run": false, "mode": "sweep"
    })))
    .unwrap();
    assert_eq!(zero.times, 0);
    assert_eq!(zero.max_buy, 0);
    assert!(!zero.daily_only);
    assert!(!zero.dry_run);
    assert!(!zero.requires_native_queries());
}

#[test]
fn options_reject_bool_float_string_null_negative_overflow_and_hidden_challenge() {
    for value in [
        json!({"times": true}),
        json!({"times": 1.0}),
        json!({"times": "1"}),
        json!({"times": null}),
        json!({"times": -1}),
        json!({"times": 4}),
        json!({"max_buy": 2}),
        json!({"max_buy": false}),
        json!({"sweep_to": -1}),
        json!({"sweep_to": 2001}),
        json!({"sweep_to": 1.5}),
        json!({"daily_only": 1}),
        json!({"dry_run": "false"}),
        json!({"mode": "challenge"}),
        json!({"mode": null}),
        Value::Null,
        json!([]),
    ] {
        assert!(TowerOptions::parse(Some(&value)).is_err(), "{value}");
    }
    assert_eq!(
        TowerOptions::parse(Some(&json!({"sweep_to": 2000})))
            .unwrap()
            .sweep_to,
        2000
    );
}

#[test]
fn canonical_does_not_read_an_unselected_alias_and_explicit_adapter_preserves_precedence() {
    let rows = json!({"fx_tower": ["bad"], "tower": {"times": 0, "daily_only": false}});
    let original = rows.clone();
    let canonical = TowerOptions::canonical(&rows).unwrap();
    assert_eq!(canonical.times, 0);
    assert!(!canonical.daily_only);
    assert!(TowerOptions::fast_alias(&rows).is_err());
    assert_eq!(rows, original);
    let merged = TowerOptions::fast_alias(&json!({
        "fx_tower": {"times": 3, "max_buy": 1, "daily_only": true, "dry_run": true},
        "tower": {"times": 0, "max_buy": 0, "daily_only": false}
    }))
    .unwrap();
    assert_eq!(merged.times, 0);
    assert_eq!(merged.max_buy, 0);
    assert!(!merged.daily_only);
    assert!(merged.dry_run);
    assert!(TowerOptions::canonical(&json!({"tower": null})).is_err());
}

#[test]
fn zero_times_returns_before_native_inspection_and_keeps_an_empty_prefix() {
    let planner = planner(json!({"times": 0, "daily_only": false}));
    let prefix = ConfirmedPrefix::empty();
    assert!(matches!(
        planner.next(None, &prefix).unwrap(),
        Next::Idle(IdleReason::ZeroRequested)
    ));
    assert_eq!(prefix.done(), 0);
    assert_eq!(prefix.bought(), 0);
    assert!(prefix.anchor.is_none());
}

#[test]
fn bundled_rules_keep_two_free_first_twenty_only_and_ambiguous_reset() {
    let rules = TowerRules::bundled().unwrap();
    assert_eq!(rules.free_attempts, 2);
    assert_eq!(rules.daily_goal, 3);
    assert_eq!(rules.first_buy_cost, 20);
    assert!(uppercase_sha256(rules.revision()));
    assert_eq!(rules.contract_sha256(), digest(CONTRACT.as_bytes()));
    let value: Value = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(value["tower"]["reset"]["resolvedHour"], Value::Null);
    assert_eq!(value["tower"]["reset"]["ambiguous"], true);
    assert_eq!(value["daily"]["rawTarget"], 0);
    assert_eq!(value["daily"]["targetVal"], 3);
}

#[test]
fn contract_rejects_semantic_source_currency_schema_and_protocol_drift() {
    let codec = codec();
    let original: Value = serde_json::from_str(CONTRACT).unwrap();
    for (path, replacement) in [
        (vec!["schema"], json!(2)),
        (vec!["tower", "freeAttempts"], json!(3)),
        (vec!["tower", "reset", "resolvedHour"], json!(5)),
        (vec!["daily", "targetVal"], json!(0)),
        (vec!["currency", "purchaseLabel"], json!("coin")),
        (vec!["currency", "assetIdToLabel", "3"], json!("coin")),
        (
            vec![
                "authority",
                "sources",
                "src_lua/config/star_tower_data.lua",
                "sha256",
            ],
            json!("0".repeat(64)),
        ),
        (vec!["protocols", "send", "11324"], json!([])),
    ] {
        let mut value = original.clone();
        let mut selected = &mut value;
        for key in path {
            selected = &mut selected[key];
        }
        *selected = replacement;
        assert!(TowerRules::from_export(&value.to_string(), &codec).is_err());
    }
    let mut value = original;
    value["protocols"]["recv"]["11324"][0]["name"] = json!("code");
    assert!(TowerRules::from_export(&value.to_string(), &codec).is_err());
}

#[test]
fn raw_quota_bounds_and_normalized_awards_are_exact() {
    let codec = codec();
    let first =
        Quota::from_packet(&codec, &packet(&codec, 2, 11320, quota_value(5, 3, 77))).unwrap();
    assert_eq!(first.count(), 5);
    assert_eq!(first.buy_count(), 3);
    let mut reordered = quota_value(5, 3, 77);
    reordered["award_list"].as_array_mut().unwrap().reverse();
    let second = Quota::from_packet(&codec, &packet(&codec, 3, 11320, reordered)).unwrap();
    assert!(first.same_state(&second));
    for value in [
        json!({"result": 0, "count": 2}),
        json!({"result": 1, "count": 6}),
        json!({"result": 1, "buy_count": 4}),
        json!({"result": 1, "award_list": [{"id": 0, "status": 0}]}),
        json!({"result": 1, "award_list": [{"id": 1, "status": 3}]}),
        json!({"result": 1, "award_list": [{"id": 1, "status": 0}, {"id": 1, "status": 1}]}),
    ] {
        assert!(Quota::from_packet(&codec, &packet(&codec, 4, 11320, value)).is_err());
    }
}

#[test]
fn every_fact_rejects_zero_cursor_wrong_command_body_data_mismatch_and_tail() {
    let codec = codec();
    let original = packet(&codec, 2, 11320, quota_value(2, 0, 77));
    let mut broken = original.clone();
    broken.sequence = 0;
    assert!(Quota::from_packet(&codec, &broken).is_err());
    broken = original.clone();
    broken.command = 11321;
    assert!(Quota::from_packet(&codec, &broken).is_err());
    broken = original.clone();
    broken.data.as_mut().unwrap()["count"] = json!(1);
    assert!(Quota::from_packet(&codec, &broken).is_err());
    broken = original.clone();
    broken.tail = vec![1].into();
    assert!(Quota::from_packet(&codec, &broken).is_err());
    broken = original.clone();
    let mut bytes = broken.body.to_vec();
    bytes.push(1);
    broken.body = bytes.into();
    assert!(Quota::from_packet(&codec, &broken).is_err());
    broken = original;
    broken.body = vec![1].into();
    assert!(Quota::from_packet(&codec, &broken).is_err());
}

#[test]
fn daily_goal_uses_raw_target_val_and_retains_the_distinct_event_target() {
    let codec = codec();
    let zero_event =
        DailyProgress::from_packet(&codec, &packet(&codec, 3, 10400, daily_value(1, 0))).unwrap();
    assert_eq!(zero_event.remaining(), 2);
    assert_eq!(zero_event.objective.progress[0].target, 0);
    let mut other_event = daily_value(1, 0);
    other_event["quest_list"][0]["progress"][0]["target"] = json!(17);
    assert!(DailyProgress::from_packet(&codec, &packet(&codec, 4, 10400, other_event)).is_ok());
    let mut wrong_goal = daily_value(1, 0);
    wrong_goal["quest_list"][0]["progress"][0]["target"] = json!(3);
    wrong_goal["quest_list"][0]["progress"][0]["target_val"] = json!(0);
    assert!(DailyProgress::from_packet(&codec, &packet(&codec, 5, 10400, wrong_goal)).is_err());
}

#[test]
fn daily_refuses_missing_duplicate_incomplete_and_malformed_objectives() {
    let codec = codec();
    let mut duplicate = daily_value(0, 0);
    let row = duplicate["quest_list"][0].clone();
    duplicate["quest_list"].as_array_mut().unwrap().push(row);
    let mut no_progress = daily_value(0, 0);
    no_progress["quest_list"][0]["progress"] = json!([]);
    let mut wrong_goal = daily_value(0, 0);
    wrong_goal["quest_list"][0]["progress"][0]["target_val"] = json!(4);
    let mut unready_at_goal = daily_value(3, 0);
    unready_at_goal["quest_list"][0]["progress"][0]["finish"] = json!(0);
    let mut duplicated_extra = daily_value(0, 0);
    duplicated_extra["quest_list"][0]["progress"][0]["ext_data"] =
        json!([{"key": 1, "value": 7}, {"key": 1, "value": 8}]);
    for value in [
        json!({"quest_list": []}),
        duplicate,
        no_progress,
        wrong_goal,
        unready_at_goal,
        duplicated_extra,
    ] {
        assert!(DailyProgress::from_packet(&codec, &packet(&codec, 3, 10400, value)).is_err());
    }
}

#[test]
fn ready_or_claimed_daily_never_plans_a_purchase_even_when_progress_is_omitted() {
    let codec = codec();
    let planner = planner(json!({}));
    let nonce = SessionNonce::generate();
    for finish in [1, 2] {
        let mut fixture = Fixture::new(nonce, 0, 0, 0, 3);
        fixture.daily["quest_list"][0]["finish"] = json!(finish);
        fixture.daily["quest_list"][0]["progress"] = json!([]);
        let inspection = fixture.build(&codec).unwrap();
        assert_eq!(inspection.daily.remaining(), 0);
        assert!(matches!(
            planner
                .next(Some(&inspection), &ConfirmedPrefix::empty())
                .unwrap(),
            Next::Idle(IdleReason::DailyReadyOrClaimed)
        ));
    }
}

#[test]
fn combat_requires_fresh_explicit_zero_and_refuses_unknown_values() {
    let codec = codec();
    assert!(
        CombatState::from_packet(
            &codec,
            &packet(&codec, 4, 20030, json!({"is_in_combat": 0}))
        )
        .unwrap()
        .idle
    );
    assert!(
        !CombatState::from_packet(
            &codec,
            &packet(&codec, 4, 20030, json!({"is_in_combat": 1}))
        )
        .unwrap()
        .idle
    );
    assert!(CombatState::from_packet(
        &codec,
        &packet(&codec, 4, 20030, json!({"is_in_combat": 2}))
    )
    .is_err());
    let mut fixture = Fixture::new(SessionNonce::generate(), 0, 2, 0, 0);
    fixture.combat = 1;
    assert!(matches!(
        planner(json!({}))
            .next(
                Some(&fixture.build(&codec).unwrap()),
                &ConfirmedPrefix::empty()
            )
            .unwrap(),
        Next::Blocked(BlockReason::InCombat)
    ));
}

#[test]
fn inspection_refuses_role_wallet_clock_and_order_mismatch() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let original = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let bad_role = packet(
        &codec,
        1,
        10301,
        json!({"rid": 8, "srv_id": "ns_300", "name": "Other"}),
    );
    let quota = packet(&codec, 2, 11320, quota_value(2, 0, 77));
    let daily = packet(&codec, 3, 10400, daily_value(0, 0));
    let combat = packet(&codec, 4, 20030, json!({"is_in_combat": 0}));
    let wallet = packet(&codec, 5, 10302, json!({"gold": 1000, "red_gold": 0}));
    let clock = packet(&codec, 6, 1199, json!({"time": NOW}));
    let mut tracker = WalletTracker::new(nonce);
    tracker.full(5, wallet.data.as_ref(), Instant::now());
    let make = |r, q, w, c, snapshot: &WalletSnapshot, day| {
        TowerInspection::from_packets(
            &codec,
            &role(),
            day,
            snapshot,
            TowerPackets {
                role: r,
                quota: q,
                daily: &daily,
                combat: &combat,
                wallet: w,
                clock: c,
            },
        )
    };
    assert!(make(
        &bad_role,
        &quota,
        &wallet,
        &clock,
        &tracker.snapshot(),
        original.original_day
    )
    .is_err());
    let valid_role = packet(
        &codec,
        1,
        10301,
        json!({
            "rid": 7, "srv_id": "ns_300", "name": "TowerFixture"
        }),
    );
    assert!(make(
        &valid_role,
        &quota,
        &wallet,
        &clock,
        &tracker.snapshot(),
        original.original_day + 1
    )
    .is_err());
    let mut reordered = quota.clone();
    reordered.sequence = 5;
    assert!(make(
        &valid_role,
        &reordered,
        &wallet,
        &clock,
        &tracker.snapshot(),
        original.original_day
    )
    .is_err());
    tracker.full(7, wallet.data.as_ref(), Instant::now());
    assert!(make(
        &valid_role,
        &quota,
        &wallet,
        &clock,
        &tracker.snapshot(),
        original.original_day
    )
    .is_err());
}

#[test]
fn positive_quota_is_required_for_every_sweep_and_zero_never_implicitly_buys() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let planner = planner(json!({"max_buy": 0}));
    for count in [1, 2, 5] {
        let inspection = Fixture::new(nonce, 0, count, 0, 0).build(&codec).unwrap();
        let step = sweep(&planner, &inspection);
        assert_eq!(step.request_preview(&codec).unwrap().command, 11324);
        assert!(!step.missing_authority().is_empty());
    }
    let zero = Fixture::new(nonce, 0, 0, 0, 0).build(&codec).unwrap();
    assert!(matches!(
        planner
            .next(Some(&zero), &ConfirmedPrefix::empty())
            .unwrap(),
        Next::Idle(IdleReason::NoFreeQuotaAndBuyingDisabled)
    ));
}

#[test]
fn only_first_daily_twenty_purchase_is_proposed_without_coin_or_red_fallback() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let planner = planner(json!({}));
    let mut fixture = Fixture::new(nonce, 0, 0, 0, 2);
    fixture.gold = 20;
    let step = buy(&planner, &fixture.build(&codec).unwrap());
    assert_eq!(step.request_preview(&codec).unwrap().values, json!({}));
    assert!(step
        .missing_authority()
        .contains(&MissingAuthority::CoupledTwentyDiamondFunding));
    for already_bought in [1, 2, 3] {
        let inspection = Fixture::new(nonce, 0, 0, already_bought, 2)
            .build(&codec)
            .unwrap();
        assert!(matches!(
            planner
                .next(Some(&inspection), &ConfirmedPrefix::empty())
                .unwrap(),
            Next::Idle(IdleReason::FirstDailyPurchaseAlreadyUsed)
        ));
    }
    fixture.red = 1;
    assert!(matches!(
        planner
            .next(
                Some(&fixture.build(&codec).unwrap()),
                &ConfirmedPrefix::empty()
            )
            .unwrap(),
        Next::BuyFirst(_)
    ));
    fixture.red = 0;
    fixture.gold = 19;
    assert!(matches!(
        planner
            .next(
                Some(&fixture.build(&codec).unwrap()),
                &ConfirmedPrefix::empty()
            )
            .unwrap(),
        Next::Idle(IdleReason::InsufficientGold {
            required: 20,
            available: 19
        })
    ));
}

#[test]
fn manual_daily_false_uses_native_quota_after_daily_claimed_and_readonly_preview_keeps_it() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let mut before = Fixture::new(nonce, 0, 2, 0, 3);
    before.daily["quest_list"][0]["finish"] = json!(2);
    before.daily["quest_list"][0]["progress"] = json!([]);
    let inspection = before.build(&codec).unwrap();
    let normal = planner(json!({"daily_only":false,"times":2,"max_buy":0}));
    let step = sweep(&normal, &inspection);
    let mut post = Fixture::new(nonce, 10, 1, 0, 3);
    post.daily = before.daily.clone();
    let after = post.build(&codec).unwrap();
    let proposal = step.check_post(&codec, &step.request_preview(&codec).unwrap(), 6,
        &ack(&codec,11324,1,1,0), &after).unwrap();
    assert_eq!(proposal.outcome, ProposedOutcome::SweepObserved);
    let mut wrong = post;
    wrong.quota["count"] = json!(2);
    assert!(step.check_post(&codec, &step.request_preview(&codec).unwrap(), 6,
        &ack(&codec,11324,1,1,0), &wrong.build(&codec).unwrap()).is_err());
    let preview = planner(json!({"daily_only":false,"dry_run":true}));
    let Next::Preview(result) = preview.next(Some(&inspection), &ConfirmedPrefix::empty()).unwrap() else { panic!("readonly projection"); };
    assert_eq!(result.evidence()["savedOptions"]["daily_only"],false);
    assert_eq!(result.evidence()["possibleNext"]["kind"],"sweep");
    assert_eq!(result.evidence()["mutationAuthorized"],false);
}

#[test]
fn dry_preview_and_planned_request_are_never_action_permits() {
    let codec = codec();
    let inspection = Fixture::new(SessionNonce::generate(), 0, 0, 0, 2)
        .build(&codec)
        .unwrap();
    let Next::Preview(preview) = planner(json!({"dry_run": true}))
        .next(Some(&inspection), &ConfirmedPrefix::empty())
        .unwrap()
    else {
        panic!("expected preview");
    };
    let value = preview.evidence();
    assert_eq!(value["possibleNext"]["kind"], "buyFirst");
    assert_eq!(value["possibleNext"]["gold"], 20);
    assert_eq!(value["mutationAuthorized"], false);
    assert_eq!(value["taskCompleted"], false);
    assert!(!value["missingAuthority"].as_array().unwrap().is_empty());
    let request = buy(&planner(json!({})), &inspection)
        .request_preview(&codec)
        .unwrap();
    assert_eq!(request.evidence()["mutationAuthorized"], false);
    assert_eq!(inspection.evidence()["actorCoherenceEstablished"], false);
}

#[test]
fn target_is_an_already_cleared_immutable_floor_and_zero_selects_observed_maximum() {
    let codec = codec();
    let inspection = Fixture::new(SessionNonce::generate(), 0, 2, 0, 0)
        .build(&codec)
        .unwrap();
    let step = sweep(&planner(json!({"sweep_to": 0})), &inspection);
    assert_eq!(
        step.request_preview(&codec).unwrap().values,
        json!({"tower": 77})
    );
    assert!(matches!(
        planner(json!({"sweep_to": 78}))
            .next(Some(&inspection), &ConfirmedPrefix::empty())
            .unwrap(),
        Next::Blocked(BlockReason::UnclearedTarget)
    ));
    let mut empty = Fixture::new(inspection.nonce, 0, 2, 0, 0);
    empty.quota["max_tower"] = json!(0);
    assert!(matches!(
        planner(json!({}))
            .next(
                Some(&empty.build(&codec).unwrap()),
                &ConfirmedPrefix::empty()
            )
            .unwrap(),
        Next::Idle(IdleReason::NoClearedFloor)
    ));
}

#[test]
fn bounded_prefix_keeps_purchase_separate_from_done_and_stops_at_daily_goal() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let planner = planner(json!({}));
    let before = Fixture::new(nonce, 0, 0, 0, 2).build(&codec).unwrap();
    let mut prefix = planner.start(&before).unwrap();
    assert_eq!(prefix.done(), 0);
    assert_eq!(prefix.bought(), 0);
    // Fixture-only counters exercise predicates; no runtime advancement API exists.
    prefix.bought = 1;
    let purchased = Fixture::new(nonce, 10, 1, 1, 2).build(&codec).unwrap();
    assert!(matches!(
        planner.next(Some(&purchased), &prefix).unwrap(),
        Next::Sweep(_)
    ));
    assert_eq!(prefix.done(), 0);
    prefix.done = 1;
    let completed = Fixture::new(nonce, 20, 0, 1, 3).build(&codec).unwrap();
    assert!(matches!(
        planner.next(Some(&completed), &prefix).unwrap(),
        Next::Idle(IdleReason::DailyReadyOrClaimed)
    ));
}

#[test]
fn bounded_prefix_refuses_counter_reset_day_session_identity_and_options_drift() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let original_planner = planner(json!({}));
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let mut prefix = original_planner.start(&before).unwrap();
    prefix.done = 1;
    let correct = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    assert!(matches!(
        original_planner.next(Some(&correct), &prefix).unwrap(),
        Next::Sweep(_)
    ));
    let reset = Fixture::new(nonce, 10, 2, 0, 0).build(&codec).unwrap();
    assert!(original_planner.next(Some(&reset), &prefix).is_err());
    let foreign = Fixture::new(SessionNonce::generate(), 10, 1, 0, 1)
        .build(&codec)
        .unwrap();
    assert!(original_planner.next(Some(&foreign), &prefix).is_err());
    let mut new_day = Fixture::new(nonce, 10, 1, 0, 1);
    new_day.now += 86400;
    assert!(original_planner
        .next(Some(&new_day.build(&codec).unwrap()), &prefix)
        .is_err());
    let mut other_role = Fixture::new(nonce, 10, 1, 0, 1);
    other_role.selected.rid = 8;
    assert!(original_planner
        .next(Some(&other_role.build(&codec).unwrap()), &prefix)
        .is_err());
    let changed = planner(json!({"sweep_to": 76}));
    assert!(changed.next(Some(&correct), &prefix).is_err());
}

#[test]
fn requested_limit_is_not_increased_by_native_extra_quota_or_purchase_count() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let planner = planner(json!({"times": 1}));
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let mut prefix = planner.start(&before).unwrap();
    prefix.done = 1;
    let after = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    assert!(matches!(
        planner.next(Some(&after), &prefix).unwrap(),
        Next::Idle(IdleReason::RequestedPrefixComplete)
    ));
    prefix.done = 2;
    assert!(planner.next(Some(&after), &prefix).is_err());
    let mut impossible = ConfirmedPrefix::empty();
    impossible.done = 1;
    assert!(planner.next(Some(&after), &impossible).is_err());
}

#[test]
fn exact_sweep_ack_and_independent_quota_daily_wallet_endpoints_yield_only_a_proposal() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let after = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    let step = sweep(&planner(json!({})), &before);
    let acknowledgement = ack(&codec, 11324, 1, 1, 0);
    assert!(acknowledgement.full.data.get("tower").is_none());
    let proposal = step
        .check_post(
            &codec,
            &step.request_preview(&codec).unwrap(),
            6,
            &acknowledgement,
            &after,
        )
        .unwrap();
    assert_eq!(proposal.outcome, ProposedOutcome::SweepObserved);
    let evidence = proposal.evidence();
    assert_eq!(evidence["expectedGrossGoldDebit"], 0);
    assert_eq!(evidence["settlementAuthorized"], false);
    assert_eq!(evidence["exactItemLootEstablished"], false);
    assert_eq!(evidence["grossWalletHistoryEstablished"], false);
    assert!(proposal
        .missing_authority()
        .contains(&MissingAuthority::GrossDiamondEventWindow));
    assert!(proposal
        .missing_authority()
        .contains(&MissingAuthority::LegacyTowerReceiptAdmission));
    assert_eq!(ConfirmedPrefix::empty().done(), 0);
}

#[test]
fn sweep_post_refuses_wrong_ack_no_delta_daily_jump_and_protected_drift() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let step = sweep(&planner(json!({})), &before);
    let request = step.request_preview(&codec).unwrap();
    let good_after = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    assert!(step
        .check_post(
            &codec,
            &request,
            6,
            &ack(&codec, 11321, 1, 1, 0),
            &good_after
        )
        .is_err());
    assert!(step
        .check_post(
            &codec,
            &request,
            6,
            &ack(&codec, 11324, 1, 2, 0),
            &good_after
        )
        .is_err());
    for progress in [0, 2] {
        let after = Fixture::new(nonce, 10, 1, 0, progress)
            .build(&codec)
            .unwrap();
        assert!(step
            .check_post(&codec, &request, 6, &ack(&codec, 11324, 1, 1, 0), &after)
            .is_err());
    }
    for mutation in ["floor", "award", "accept", "event", "extra", "money"] {
        let mut after = Fixture::new(nonce, 10, 1, 0, 1);
        match mutation {
            "floor" => after.quota["max_tower"] = json!(78),
            "award" => after.quota["award_list"][0]["status"] = json!(2),
            "accept" => after.daily["quest_list"][0]["accept_time"] = json!(1_793_600_001_u32),
            "event" => after.daily["quest_list"][0]["progress"][0]["target"] = json!(1),
            "extra" => {
                after.daily["quest_list"][0]["progress"][0]["ext_data"][0]["value"] = json!(8)
            }
            "money" => after.gold = 980,
            _ => unreachable!(),
        }
        assert!(
            step.check_post(
                &codec,
                &request,
                6,
                &ack(&codec, 11324, 1, 1, 0),
                &after.build(&codec).unwrap(),
            )
            .is_err(),
            "{mutation}"
        );
    }
}

#[test]
fn immutable_original_target_is_bound_to_request_body_not_invented_ack_fields() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let after = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    let step = sweep(&planner(json!({"sweep_to": 76})), &before);
    let other_floor = request(&codec, 11324, json!({"tower": 75})).unwrap();
    assert!(step
        .check_post(
            &codec,
            &other_floor,
            6,
            &ack(&codec, 11324, 1, 1, 0),
            &after,
        )
        .is_err());
    let mut changed_body = step.request_preview(&codec).unwrap();
    changed_body.body = 75_u32.to_be_bytes().to_vec();
    assert!(step
        .check_post(
            &codec,
            &changed_body,
            6,
            &ack(&codec, 11324, 1, 1, 0),
            &after,
        )
        .is_err());
}

#[test]
fn post_window_requires_real_cursor_order_same_session_same_day_and_nondecreasing_clock() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let step = sweep(&planner(json!({})), &before);
    let request = step.request_preview(&codec).unwrap();
    let acknowledgement = ack(&codec, 11324, 1, 1, 0);
    let after = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    assert!(step
        .check_post(&codec, &request, 5, &acknowledgement, &after)
        .is_err());
    assert!(step
        .check_post(&codec, &request, 8, &acknowledgement, &after)
        .is_err());
    let old = Fixture::new(nonce, 0, 1, 0, 1).build(&codec).unwrap();
    assert!(step
        .check_post(&codec, &request, 6, &acknowledgement, &old)
        .is_err());
    let foreign = Fixture::new(SessionNonce::generate(), 10, 1, 0, 1)
        .build(&codec)
        .unwrap();
    assert!(step
        .check_post(&codec, &request, 6, &acknowledgement, &foreign)
        .is_err());
    let mut next_day = Fixture::new(nonce, 10, 1, 0, 1);
    next_day.now += 86400;
    assert!(step
        .check_post(
            &codec,
            &request,
            6,
            &acknowledgement,
            &next_day.build(&codec).unwrap(),
        )
        .is_err());
    let mut backwards = Fixture::new(nonce, 10, 1, 0, 1);
    backwards.now -= 1;
    assert!(step
        .check_post(
            &codec,
            &request,
            6,
            &acknowledgement,
            &backwards.build(&codec).unwrap(),
        )
        .is_err());
}

#[test]
fn third_daily_sweep_observes_exact_goal_without_submitting_the_quest() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 1, 1, 2).build(&codec).unwrap();
    let after = Fixture::new(nonce, 10, 0, 1, 3).build(&codec).unwrap();
    let step = sweep(&planner(json!({})), &before);
    let proposal = step
        .check_post(
            &codec,
            &step.request_preview(&codec).unwrap(),
            6,
            &ack(&codec, 11324, 1, 0, 1),
            &after,
        )
        .unwrap();
    assert_eq!(proposal.outcome, ProposedOutcome::SweepObserved);
    assert_eq!(proposal.request.command, 11324);
    assert_eq!(proposal.after.daily.remaining(), 0);
}

#[test]
fn exact_first_purchase_requires_unchanged_daily_and_twenty_gold_endpoints_but_no_fake_funding() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 0, 0, 2).build(&codec).unwrap();
    let mut post = Fixture::new(nonce, 10, 1, 1, 2);
    post.gold = 980;
    let after = post.build(&codec).unwrap();
    let step = buy(&planner(json!({})), &before);
    let proposal = step
        .check_post(
            &codec,
            &step.request_preview(&codec).unwrap(),
            6,
            &ack(&codec, 11321, 1, 1, 1),
            &after,
        )
        .unwrap();
    assert_eq!(proposal.outcome, ProposedOutcome::FirstPurchaseObserved);
    assert_eq!(proposal.expected_gold_debit, 20);
    assert!(proposal
        .missing_authority()
        .contains(&MissingAuthority::CoupledTwentyDiamondFunding));
    assert!(proposal
        .missing_authority()
        .contains(&MissingAuthority::GrossDiamondEventWindow));
    assert_eq!(proposal.evidence()["settlementAuthorized"], false);
    assert_eq!(ConfirmedPrefix::empty().done(), 0);
    assert_eq!(ConfirmedPrefix::empty().bought(), 0);
}

#[test]
fn purchase_post_refuses_second_price_wrong_counters_daily_change_and_red_drift() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 0, 0, 1).build(&codec).unwrap();
    let step = buy(&planner(json!({})), &before);
    let request = step.request_preview(&codec).unwrap();
    let acknowledgement = ack(&codec, 11321, 1, 1, 1);
    for mutation in ["cost", "count", "bought", "daily", "red"] {
        let mut post = Fixture::new(nonce, 10, 1, 1, 1);
        post.gold = 980;
        match mutation {
            "cost" => post.gold = 970,
            "count" => post.quota["count"] = json!(2),
            "bought" => post.quota["buy_count"] = json!(2),
            "daily" => post.daily = daily_value(2, 0),
            "red" => post.red = 1,
            _ => unreachable!(),
        }
        assert!(
            step.check_post(
                &codec,
                &request,
                6,
                &acknowledgement,
                &post.build(&codec).unwrap(),
            )
            .is_err(),
            "{mutation}"
        );
    }
}

#[test]
fn negative_ack_still_needs_independent_unchanged_facts_and_remains_unsettled() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let after = Fixture::new(nonce, 10, 2, 0, 0).build(&codec).unwrap();
    let step = sweep(&planner(json!({})), &before);
    let request = step.request_preview(&codec).unwrap();
    let rejected = ack(&codec, 11324, 0, 2, 0);
    let proposal = step
        .check_post(&codec, &request, 6, &rejected, &after)
        .unwrap();
    assert_eq!(proposal.outcome, ProposedOutcome::RejectionObserved);
    assert_eq!(proposal.evidence()["settlementAuthorized"], false);
    let changed = Fixture::new(nonce, 10, 1, 0, 1).build(&codec).unwrap();
    assert!(step
        .check_post(&codec, &request, 6, &rejected, &changed)
        .is_err());
    let unknown = ack(&codec, 11324, 2, 2, 0);
    assert!(matches!(
        step.check_post(&codec, &request, 6, &unknown, &after),
        Err(TowerError::UnknownResult)
    ));
}

#[test]
fn acknowledgement_is_result_based_and_complete_raw_not_a_code_or_reward_list() {
    let codec = codec();
    let original = packet(
        &codec,
        8,
        11324,
        json!({"result": 1, "count": 1, "buy_count": 0}),
    );
    let mut wrong_key = original.clone();
    let object = wrong_key.data.as_mut().unwrap().as_object_mut().unwrap();
    object.remove("result");
    object.insert("code".into(), json!(1));
    assert!(TowerAck::from_packet(&codec, &wrong_key).is_err());
    let mut fake_loot = original.clone();
    fake_loot.data.as_mut().unwrap()["rewards"] = json!([{"id": 1, "num": 99}]);
    assert!(TowerAck::from_packet(&codec, &fake_loot).is_err());
    let mut tailed = original;
    tailed.tail = vec![0].into();
    assert!(TowerAck::from_packet(&codec, &tailed).is_err());
}

#[test]
fn award_reordering_does_not_falsely_invalidate_a_positive_post_state() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(nonce, 0, 2, 0, 0).build(&codec).unwrap();
    let mut after = Fixture::new(nonce, 10, 1, 0, 1);
    after.quota["award_list"].as_array_mut().unwrap().reverse();
    let step = sweep(&planner(json!({})), &before);
    assert!(step
        .check_post(
            &codec,
            &step.request_preview(&codec).unwrap(),
            6,
            &ack(&codec, 11324, 1, 1, 0),
            &after.build(&codec).unwrap(),
        )
        .is_ok());
}

#[test]
fn first_purchase_accepts_red_gold_priority_twenty_debit_and_rejects_wrong_total_delta() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let mut pre = Fixture::new(nonce, 0, 0, 0, 1);
    pre.gold = 500;
    pre.red = 100;
    let before = pre.build(&codec).unwrap();
    let step = buy(&planner(json!({})), &before);
    let request = step.request_preview(&codec).unwrap();
    let acknowledgement = ack(&codec, 11321, 1, 1, 1);

    let mut post = Fixture::new(nonce, 10, 1, 1, 1);
    post.gold = 500;
    post.red = 80;
    let proposal = step
        .check_post(&codec, &request, 6, &acknowledgement, &post.build(&codec).unwrap())
        .unwrap();
    assert_eq!(proposal.outcome, ProposedOutcome::FirstPurchaseObserved);

    let mut wrong_total = Fixture::new(nonce, 10, 1, 1, 1);
    wrong_total.gold = 500;
    wrong_total.red = 81;
    assert!(step
        .check_post(&codec, &request, 6, &acknowledgement, &wrong_total.build(&codec).unwrap())
        .is_err());

    let mut cross_inflated = Fixture::new(nonce, 10, 1, 1, 1);
    cross_inflated.gold = 520;
    cross_inflated.red = 60;
    assert!(step
        .check_post(&codec, &request, 6, &acknowledgement, &cross_inflated.build(&codec).unwrap())
        .is_err());
}

#[test]
fn tower_original_unknown_metadata_preserves_false_zero_null_without_changing_known_actions(){
    let raw=json!({"times":1,"max_buy":0,"daily_only":false,"future":{"off":false,"zero":0,"null":null,"empty":[]},"challenge":true,"buy_extra":999});
    let options=TowerOptions::parse(Some(&raw)).unwrap();let saved=options.saved_values();
    assert_eq!(saved["future"],raw["future"]);assert_eq!(saved["challenge"],true);assert_eq!(saved["buy_extra"],999);
    assert_eq!(TowerOptions::parse(Some(&saved)).unwrap(),options);
    let codec=codec();let inspection=Fixture::new(SessionNonce::generate(),0,2,0,3).build(&codec).unwrap();
    let next=TowerPlanner::new(TowerRules::bundled().unwrap(),options).next(Some(&inspection),&ConfirmedPrefix::empty()).unwrap();
    assert!(matches!(next,Next::Sweep(_)));
    let mut invalid=raw;invalid["times"]=json!(true);assert!(TowerOptions::parse(Some(&invalid)).is_err());
}
