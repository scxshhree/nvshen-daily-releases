use super::*;
use crate::{
    assets::diamond_history::{DiamondHistoryError, DiamondProof, DiamondTracker},
    codec,
    tower::{ConfirmedPrefix, ProposedOutcome, TowerOptions, TowerRules},
};
use std::time::Duration;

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

fn role_value() -> Value {
    json!({"rid":7,"srv_id":"ns_300","name":"TowerFixture","lev":70})
}

fn quota_value(count: u8, bought: u8) -> Value {
    json!({
        "result":1,"msg":"","max_tower":77,"count":count,"buy_count":bought,
        "award_list":[{"id":10,"status":0},{"id":20,"status":1}]
    })
}

fn daily_value(value: u32) -> Value {
    json!({"quest_list":[{
        "id":90012,"finish":u8::from(value == 3),"accept_time":1_793_600_000_u32,
        "progress":[{
            "id":1,"finish":u8::from(value == 3),"target":0,"target_val":3,
            "value":value,"ext_data":[{"key":1,"value":7}]
        }]
    }]})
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

struct Harness {
    codec: Codec,
    tracker: TowerTracker,
    wallet: WalletTracker,
    diamonds: DiamondTracker,
    sequence: u64,
    at: Instant,
}

impl Harness {
    fn new(nonce: SessionNonce) -> Self {
        Self {
            codec: codec(),
            tracker: TowerTracker::new(nonce),
            wallet: WalletTracker::new(nonce),
            diamonds: DiamondTracker::new(nonce),
            sequence: 0,
            at: Instant::now(),
        }
    }

    fn remember(&mut self, packet: Packet, at: Instant) {
        self.sequence = self.sequence.max(packet.sequence);
        self.at = self.at.max(at);
        self.tracker.remember(&self.codec, &packet, at);
        self.diamonds.remember(&self.codec, &packet, at);
        let value = packet
            .tail
            .is_empty()
            .then_some(packet.data.as_ref())
            .flatten();
        if packet.command == 10302 {
            self.wallet.full(packet.sequence, value, at);
        } else if packet.command == 10305 {
            self.wallet.apply(packet.sequence, value, at);
        }
    }

    fn feed(&mut self, command: u16, value: Value) -> Packet {
        let packet = packet(&self.codec, self.sequence + 1, command, value);
        self.remember(packet.clone(), self.at + Duration::from_millis(1));
        packet
    }

    fn full_set(&mut self, count: u8, bought: u8, progress: u32, gold: u32) {
        self.feed(10301, role_value());
        self.feed(11320, quota_value(count, bought));
        self.feed(10400, daily_value(progress));
        self.feed(20030, json!({"is_in_combat":0}));
        self.feed(10302, json!({"gold":gold,"red_gold":0,"coin":20000}));
        self.feed(1199, json!({"time":NOW}));
    }

    fn inspect(&self) -> Result<OriginalInspection, NativeError> {
        self.tracker.snapshot().inspection(
            &self.codec,
            &role(),
            crate::spending::server_day(NOW).unwrap(),
            &self.wallet.snapshot(),
        )
    }

    fn irrelevant(&mut self) {
        self.feed(13575, json!({"donate_exp":0}));
    }
}

enum Plan {
    Sweep(OriginalSweep),
    Buy(OriginalBuy),
}

struct Case {
    harness: Harness,
    before: TowerSnapshot,
    before_wallet: WalletSnapshot,
    before_diamonds: crate::assets::diamond_history::DiamondSnapshot,
    handoff: TowerSnapshot,
    handoff_wallet: WalletSnapshot,
    plan: Plan,
    ack: Option<Packet>,
}

impl Case {
    fn new(count: u8, bought: u8, progress: u32) -> Self {
        let mut harness = Harness::new(SessionNonce::generate());
        harness.full_set(count, bought, progress, 1000);
        let inspection = harness.inspect().unwrap();
        let plan = match inspection
            .plan(
                TowerRules::bundled().unwrap(),
                TowerOptions::parse(None).unwrap(),
            )
            .unwrap()
        {
            NativeNext::Sweep(step) => Plan::Sweep(step),
            NativeNext::BuyFirst(step) => Plan::Buy(step),
            other => panic!("expected a proposal, got {other:?}"),
        };
        let before = harness.tracker.snapshot();
        let before_wallet = harness.wallet.snapshot();
        Self {
            before_diamonds: harness.diamonds.snapshot(),
            handoff: before.clone(),
            handoff_wallet: before_wallet.clone(),
            harness,
            before,
            before_wallet,
            plan,
            ack: None,
        }
    }

    fn acknowledge(&mut self, result: u8, count: u8, bought: u8) {
        let command = match &self.plan {
            Plan::Sweep(_) => 11324,
            Plan::Buy(_) => 11321,
        };
        self.ack = Some(self.harness.feed(
            command,
            json!({"result":result,"msg":"","count":count,"buy_count":bought}),
        ));
    }

    fn observe(&self) -> Result<TowerWindow, NativeError> {
        self.observe_with(
            self.ack.as_ref().unwrap(),
            &self.handoff,
            &self.handoff_wallet,
        )
    }

    fn observe_with(
        &self,
        ack: &Packet,
        handoff: &TowerSnapshot,
        handoff_wallet: &WalletSnapshot,
    ) -> Result<TowerWindow, NativeError> {
        let request = match &self.plan {
            Plan::Sweep(step) => step.request_preview(&self.harness.codec).unwrap(),
            Plan::Buy(step) => step.request_preview(&self.harness.codec).unwrap(),
        };
        let after = self.harness.tracker.snapshot();
        let wallet = self.harness.wallet.snapshot();
        let inputs = WindowInputs {
            before: &self.before,
            handoff,
            before_wallet: &self.before_wallet,
            handoff_wallet,
            after_wallet: &wallet,
            request: &request,
            ack,
        };
        match &self.plan {
            Plan::Sweep(step) => after.sweep_window(&self.harness.codec, step, inputs),
            Plan::Buy(step) => after.first_buy_window(&self.harness.codec, step, inputs),
        }
    }
}

#[test]
fn coherent_original_slots_are_actual_complete_frames_with_common_wallet_time() {
    let mut harness = Harness::new(SessionNonce::generate());
    harness.full_set(2, 0, 0, 1000);
    let original = harness.inspect().unwrap();
    let snapshot = harness.tracker.snapshot();
    snapshot.check_coherence(&harness.codec, &original).unwrap();
    assert_eq!(snapshot.cursor(), 6);
    let clock = snapshot.inspection_event(original.inspection()).unwrap();
    assert!(clock.slots.matches(original.inspection()));
    let wallet = snapshot.slots.wallet.as_ref().unwrap();
    assert_eq!(
        snapshot
            .wallet
            .values()
            .unwrap()
            .full_baseline()
            .observed_at(),
        wallet.observed_at()
    );
    assert_eq!(
        digest(&wallet.packet().body),
        original.inspection().full_wallet.body_sha256
    );
    assert_eq!(
        wallet.packet().data.as_ref(),
        Some(&original.inspection().full_wallet.data)
    );
    harness.irrelevant();
    let current = harness.inspect().unwrap();
    assert!(same_inspection(original.inspection(), current.inspection()));
    assert_eq!(current.inspection().cursor(), 6);
    assert_eq!(harness.tracker.snapshot().cursor(), 7);
}

#[test]
fn replaced_latest_slot_cannot_be_spliced_into_an_old_clock_observation() {
    let mut harness = Harness::new(SessionNonce::generate());
    harness.full_set(2, 0, 0, 1000);
    let original = harness.inspect().unwrap();
    harness.feed(11320, quota_value(2, 0));
    assert!(harness.inspect().is_err());
    assert!(matches!(
        harness
            .tracker
            .snapshot()
            .check_coherence(&harness.codec, &original),
        Err(NativeError::Coherence)
    ));
    harness.full_set(2, 0, 0, 1000);
    let rebuilt = harness.inspect().unwrap();
    assert_ne!(
        rebuilt.inspection().quota.full.sequence,
        original.inspection().quota.full.sequence
    );
}

#[test]
fn foreign_trackers_with_the_same_nonce_do_not_share_history_or_windows() {
    let nonce = SessionNonce::generate();
    let mut first = Harness::new(nonce);
    let mut second = Harness::new(nonce);
    first.full_set(2, 0, 0, 1000);
    second.full_set(2, 0, 0, 1000);
    assert!(matches!(
        second
            .tracker
            .snapshot()
            .history_since(&first.tracker.snapshot()),
        Err(NativeError::Foreign)
    ));
    let mut case = Case::new(2, 0, 0);
    case.acknowledge(1, 1, 0);
    case.harness.full_set(1, 0, 1, 1000);
    let foreign = second.tracker.snapshot();
    assert!(case
        .observe_with(
            case.ack.as_ref().unwrap(),
            &foreign,
            &second.wallet.snapshot()
        )
        .is_err());
}

#[test]
fn equal_nonce_equal_raw_facts_cannot_replace_the_original_coherence_carrier() {
    let nonce = SessionNonce::generate();
    let mut first = Harness::new(nonce);
    let mut second = Harness::new(nonce);
    second.at = first.at;
    first.full_set(2, 0, 0, 1000);
    second.full_set(2, 0, 0, 1000);
    let original = first.inspect().unwrap();
    let equal = second.inspect().unwrap();
    assert_eq!(
        original.inspection().evidence(),
        equal.inspection().evidence()
    );
    assert_eq!(first.wallet.snapshot(), second.wallet.snapshot());
    assert_ne!(original.origin, equal.origin);
    first
        .tracker
        .snapshot()
        .check_coherence(&first.codec, &original)
        .unwrap();
    assert!(matches!(
        second
            .tracker
            .snapshot()
            .check_coherence(&second.codec, &original),
        Err(NativeError::Foreign)
    ));
}

#[test]
fn equal_nonce_whole_foreign_before_handoff_after_chain_cannot_replace_a_captured_plan() {
    let nonce = SessionNonce::generate();
    let mut first = Harness::new(nonce);
    let mut second = Harness::new(nonce);
    second.at = first.at;
    first.full_set(2, 0, 0, 1000);
    second.full_set(2, 0, 0, 1000);
    let original = first.inspect().unwrap();
    let equal = second.inspect().unwrap();
    assert_eq!(
        original.inspection().evidence(),
        equal.inspection().evidence()
    );
    let NativeNext::Sweep(planned) = original
        .plan(
            TowerRules::bundled().unwrap(),
            TowerOptions::parse(None).unwrap(),
        )
        .unwrap()
    else {
        panic!("expected original sweep")
    };
    let NativeNext::Sweep(own_plan) = equal
        .plan(
            TowerRules::bundled().unwrap(),
            TowerOptions::parse(None).unwrap(),
        )
        .unwrap()
    else {
        panic!("expected equal-fact sweep")
    };
    let before = second.tracker.snapshot();
    let wallet_before = second.wallet.snapshot();
    let ack = second.feed(11324, json!({"result":1,"msg":"","count":1,"buy_count":0}));
    second.full_set(1, 0, 1, 1000);
    let after = second.tracker.snapshot();
    let wallet_after = second.wallet.snapshot();
    let request = planned.request_preview(&second.codec).unwrap();
    let inputs = || WindowInputs {
        before: &before,
        handoff: &before,
        before_wallet: &wallet_before,
        handoff_wallet: &wallet_before,
        after_wallet: &wallet_after,
        request: &request,
        ack: &ack,
    };
    assert!(matches!(
        after.sweep_window(&second.codec, &planned, inputs()),
        Err(NativeError::Foreign)
    ));
    let accepted = after
        .sweep_window(&second.codec, &own_plan, inputs())
        .unwrap();
    assert_eq!(accepted.proposal.outcome, ProposedOutcome::SweepObserved);
    assert_eq!(accepted.evidence()["settlementAuthorized"], false);
}

#[test]
fn foreign_actor_wallet_nonce_values_or_receive_time_cannot_supply_capture() {
    let mut harness = Harness::new(SessionNonce::generate());
    harness.full_set(2, 0, 0, 1000);
    let original = harness.tracker.snapshot();
    for (nonce, gold, at) in [
        (
            SessionNonce::generate(),
            1000,
            harness.at - Duration::from_millis(1),
        ),
        (original.nonce, 999, harness.at - Duration::from_millis(1)),
        (original.nonce, 1000, harness.at + Duration::from_secs(1)),
    ] {
        let mut foreign = WalletTracker::new(nonce);
        let full = original.slots.wallet.as_ref().unwrap();
        let mut value = full.packet.data.clone().unwrap();
        value["gold"] = json!(gold);
        foreign.full(full.packet.sequence, Some(&value), at);
        assert!(original
            .inspection(
                &harness.codec,
                &role(),
                crate::spending::server_day(NOW).unwrap(),
                &foreign.snapshot()
            )
            .is_err());
    }
}

#[test]
fn malformed_raw_tail_body_or_data_heals_current_facts_but_not_the_past_window() {
    for fault in ["tail", "body", "data", "quota", "daily", "wallet", "ack"] {
        let mut case = Case::new(2, 0, 0);
        let sequence = case.harness.sequence + 1;
        let mut broken = packet(&case.harness.codec, sequence, 11320, quota_value(2, 0));
        match fault {
            "tail" => broken.tail = vec![1].into(),
            "body" => broken.body = vec![1].into(),
            "data" => broken.data.as_mut().unwrap()["count"] = json!(1),
            "quota" => {
                broken = packet(
                    &case.harness.codec,
                    sequence,
                    11320,
                    json!({"result":1,"count":6,"buy_count":0}),
                )
            }
            "daily" => {
                broken = packet(
                    &case.harness.codec,
                    sequence,
                    10400,
                    json!({"quest_list":[]}),
                )
            }
            "wallet" => {
                broken = packet(
                    &case.harness.codec,
                    sequence,
                    10305,
                    json!({"assets":[{"label":3,"val":900},{"label":3,"val":1000}]}),
                )
            }
            "ack" => {
                broken = packet(
                    &case.harness.codec,
                    sequence,
                    11324,
                    json!({"result":1,"count":6,"buy_count":0}),
                )
            }
            _ => unreachable!(),
        }
        case.harness
            .remember(broken, case.harness.at + Duration::from_millis(1));
        assert!(case.harness.inspect().is_err(), "{fault}");
        case.acknowledge(1, 1, 0);
        case.harness.full_set(1, 0, 1, 1000);
        assert!(case.harness.inspect().is_ok(), "{fault}");
        assert!(
            case.harness
                .tracker
                .snapshot()
                .history_since(&case.before)
                .unwrap()
                .iter()
                .any(|event| event.invalidation().is_some()),
            "{fault}"
        );
        assert!(case.observe().is_err(), "{fault}");
    }
}

#[test]
fn sequence_gap_duplicate_regression_and_observation_time_regression_remain_visible() {
    for fault in ["gap", "duplicate", "regression", "time"] {
        let mut harness = Harness::new(SessionNonce::generate());
        harness.full_set(2, 0, 0, 1000);
        let before = harness.tracker.snapshot();
        let sequence = match fault {
            "gap" => 8,
            "duplicate" => 6,
            "regression" => 3,
            _ => 7,
        };
        let at = if fault == "time" {
            harness.at - Duration::from_secs(1)
        } else {
            harness.at + Duration::from_millis(1)
        };
        harness.remember(
            packet(&harness.codec, sequence, 13575, json!({"donate_exp":0})),
            at,
        );
        assert!(harness.inspect().is_err(), "{fault}");
        harness.full_set(2, 0, 0, 1000);
        assert!(harness.inspect().is_ok(), "{fault}");
        let history = harness.tracker.snapshot().history_since(&before).unwrap();
        assert!(
            history.iter().any(|event| event.invalidation().is_some()),
            "{fault}"
        );
    }
}

#[test]
fn irrelevant_packets_have_real_contiguous_events_without_new_fact_slots() {
    let mut harness = Harness::new(SessionNonce::generate());
    harness.full_set(2, 0, 0, 1000);
    let before = harness.tracker.snapshot();
    for _ in 0..5 {
        harness.irrelevant();
    }
    let after = harness.tracker.snapshot();
    let history = after.history_since(&before).unwrap();
    assert_eq!(history.len(), 5);
    assert_eq!(
        history.iter().map(TowerEvent::sequence).collect::<Vec<_>>(),
        vec![7, 8, 9, 10, 11]
    );
    assert!(history.iter().all(|event| event.retained().is_none()
        && event.invalidation().is_none()
        && event.slots == history[0].slots));
    assert!(harness.inspect().is_ok());
}

#[test]
fn history_count_eviction_refuses_old_windows_and_fresh_full_set_recovers_current() {
    let mut harness = Harness::new(SessionNonce::generate());
    harness.full_set(2, 0, 0, 1000);
    let before = harness.tracker.snapshot();
    for _ in 0..129 {
        harness.irrelevant();
    }
    let after = harness.tracker.snapshot();
    assert!(after.history.len() <= HISTORY_LIMIT);
    assert!(matches!(
        after.history_since(&before),
        Err(NativeError::History)
    ));
    assert!(harness.inspect().is_err());
    harness.full_set(2, 0, 0, 1000);
    assert!(harness.inspect().is_ok());
    assert!(matches!(
        harness.tracker.snapshot().history_since(&before),
        Err(NativeError::History)
    ));
}

fn large_quota(rows: u32, message: usize) -> Value {
    json!({
        "result":1,"msg":"x".repeat(message),"max_tower":77,"count":2,"buy_count":0,
        "award_list":(1..=rows).map(|id| json!({"id":id,"status":0})).collect::<Vec<_>>()
    })
}

#[test]
fn retained_byte_eviction_is_bounded_and_an_oversized_fact_is_an_invalidation() {
    let mut harness = Harness::new(SessionNonce::generate());
    harness.full_set(2, 0, 0, 1000);
    let before = harness.tracker.snapshot();
    for _ in 0..10 {
        harness.feed(11320, large_quota(24000, 50000));
    }
    let after = harness.tracker.snapshot();
    assert!(after.retained_bytes() <= HISTORY_BYTES);
    assert!(matches!(
        after.history_since(&before),
        Err(NativeError::History)
    ));
    let oversized = packet(
        &harness.codec,
        harness.sequence + 1,
        11320,
        large_quota(50000, 40000),
    );
    assert!(oversized.body.len() > FACT_BYTES);
    harness.remember(oversized, harness.at + Duration::from_millis(1));
    let invalid = harness.tracker.snapshot();
    assert_eq!(
        invalid.last_invalidation().unwrap().kind,
        InvalidationKind::RetentionLimit
    );
    assert!(harness.inspect().is_err());
    assert!(invalid.retained_bytes() <= HISTORY_BYTES);
    harness.full_set(2, 0, 0, 1000);
    assert!(harness.inspect().is_ok());
}

#[test]
fn exact_one_sweep_observation_uses_parent_ack_post_and_keeps_all_write_gaps() {
    let mut case = Case::new(2, 0, 0);
    case.harness.irrelevant();
    case.handoff = case.harness.tracker.snapshot();
    case.handoff_wallet = case.harness.wallet.snapshot();
    case.acknowledge(1, 1, 0);
    case.harness.full_set(1, 0, 1, 1000);
    let window = case.observe().unwrap();
    assert_eq!(window.proposal.outcome, ProposedOutcome::SweepObserved);
    let evidence = window.evidence();
    assert_eq!(evidence["settlementAuthorized"], false);
    assert_eq!(evidence["originalActorHandoffEstablished"], false);
    assert_eq!(evidence["grossDiamondHistoryEstablished"], false);
    assert_eq!(evidence["confirmedPrefixAdvanced"], false);
    assert!(window.quota_transition.unwrap() > case.ack.as_ref().unwrap().sequence);
    assert!(window.daily_transition.unwrap() > case.ack.as_ref().unwrap().sequence);
    assert!(!window.proposal.missing_authority().is_empty());
    assert_eq!(ConfirmedPrefix::empty().done(), 0);
}

#[test]
fn tower_pre_ack_wallet_requires_exact_first_debit() {
    for (gold,query) in [(980,false),(1000,true),(960,true)] {
        let mut case=Case::new(0,0,2);
        case.harness.feed(10302,json!({"gold":gold,"red_gold":0,"coin":20000}));
        case.acknowledge(1,1,1);
        assert_eq!(case.harness.tracker.purchase_needs_wallet_read(),query);
        if !query {
            case.harness.full_set(1,1,2,gold);
            assert_eq!(case.observe().unwrap().proposal.outcome,ProposedOutcome::FirstPurchaseObserved);
            DiamondProof::first_tower_buy(&case.before_diamonds,case.ack.as_ref().unwrap().sequence,
                &case.harness.diamonds.snapshot()).unwrap();
        }
    }
}

#[test]
fn first_twenty_purchase_is_only_a_purchase_observation_not_a_sweep_or_funding() {
    let mut case = Case::new(0, 0, 2);
    case.acknowledge(1, 1, 1);
    case.harness.full_set(1, 1, 2, 980);
    let window = case.observe().unwrap();
    assert_eq!(
        window.proposal.outcome,
        ProposedOutcome::FirstPurchaseObserved
    );
    assert_eq!(window.proposal.expected_gold_debit, 20);
    assert!(window.quota_transition.is_some());
    assert!(window.daily_transition.is_none());
    assert_eq!(window.evidence()["fundingAuthorized"], false);
    let diamonds = case.harness.diamonds.snapshot();
    assert!(DiamondProof::first_tower_buy(
        &case.before_diamonds,
        case.ack.as_ref().unwrap().sequence,
        &diamonds
    )
    .is_ok());
    assert_eq!(ConfirmedPrefix::empty().done(), 0);
    assert_eq!(ConfirmedPrefix::empty().bought(), 0);
}

#[test]
fn native_business_window_does_not_substitute_net_twenty_for_gross_diamond_proof() {
    let mut case = Case::new(0, 0, 1);
    case.acknowledge(1, 1, 1);
    case.harness
        .feed(10305, json!({"assets":[{"label":3,"val":900}]}));
    case.harness
        .feed(10305, json!({"assets":[{"label":3,"val":980}]}));
    case.harness.full_set(1, 1, 1, 980);
    let window = case.observe().unwrap();
    assert_eq!(window.evidence()["grossDiamondHistoryEstablished"], false);
    assert!(matches!(
        DiamondProof::first_tower_buy(
            &case.before_diamonds,
            case.ack.as_ref().unwrap().sequence,
            &case.harness.diamonds.snapshot()
        ),
        Err(DiamondHistoryError::Amounts)
    ));
}

#[test]
fn rejection_needs_exact_unchanged_independent_states_and_cannot_advance_prefix() {
    let mut case = Case::new(2, 0, 0);
    case.acknowledge(0, 2, 0);
    case.harness.full_set(2, 0, 0, 1000);
    let window = case.observe().unwrap();
    assert_eq!(window.proposal.outcome, ProposedOutcome::RejectionObserved);
    assert!(window.quota_transition.is_none() && window.daily_transition.is_none());
    assert_eq!(window.evidence()["settlementAuthorized"], false);
    let mut changed = Case::new(2, 0, 0);
    changed.acknowledge(0, 2, 0);
    changed.harness.full_set(1, 0, 1, 1000);
    assert!(changed.observe().is_err());
}

#[test]
fn quota_and_daily_changed_then_restored_are_not_hidden_by_good_final_states() {
    for fact in ["quota", "daily", "floor", "award", "accept", "event"] {
        let mut case = Case::new(2, 0, 0);
        case.acknowledge(1, 1, 0);
        if fact == "quota" {
            case.harness.feed(11320, quota_value(0, 0));
        } else if fact == "daily" {
            case.harness.feed(10400, daily_value(2));
        } else if ["floor", "award"].contains(&fact) {
            let mut value = quota_value(1, 0);
            if fact == "floor" {
                value["max_tower"] = json!(78);
            } else {
                value["award_list"][0]["status"] = json!(2);
            }
            case.harness.feed(11320, value);
        } else {
            let mut value = daily_value(1);
            if fact == "accept" {
                value["quest_list"][0]["accept_time"] = json!(1);
            } else {
                value["quest_list"][0]["progress"][0]["target"] = json!(9);
            }
            case.harness.feed(10400, value);
        }
        case.harness.full_set(1, 0, 1, 1000);
        assert!(case.harness.inspect().is_ok(), "{fact}");
        assert!(case.observe().is_err(), "{fact}");
    }
}

#[test]
fn expected_state_cannot_transition_back_to_original_then_return_to_expected() {
    for fact in ["quota", "daily"] {
        let mut case = Case::new(2, 0, 0);
        case.acknowledge(1, 1, 0);
        if fact == "quota" {
            case.harness.feed(11320, quota_value(1, 0));
            case.harness.feed(11320, quota_value(2, 0));
        } else {
            case.harness.feed(10400, daily_value(1));
            case.harness.feed(10400, daily_value(0));
        }
        case.harness.full_set(1, 0, 1, 1000);
        assert!(case.observe().is_err(), "{fact}");
    }
}

#[test]
fn role_day_combat_or_wallet_round_trip_before_wire_stops_the_original_action() {
    for fact in ["role", "day", "combat", "wallet"] {
        let mut case = Case::new(2, 0, 0);
        match fact {
            "role" => {
                let mut other = role_value();
                other["rid"] = json!(8);
                case.harness.feed(10301, other);
                case.harness.feed(10301, role_value());
            }
            "day" => {
                case.harness.feed(1199, json!({"time":NOW + 86400}));
                case.harness.feed(1199, json!({"time":NOW}));
            }
            "combat" => {
                case.harness.feed(20030, json!({"is_in_combat":1}));
                case.harness.feed(20030, json!({"is_in_combat":0}));
            }
            "wallet" => {
                case.harness
                    .feed(10305, json!({"assets":[{"label":3,"val":900}]}));
                case.harness
                    .feed(10305, json!({"assets":[{"label":3,"val":1000}]}));
            }
            _ => unreachable!(),
        }
        case.harness.full_set(2, 0, 0, 1000);
        case.handoff = case.harness.tracker.snapshot();
        case.handoff_wallet = case.harness.wallet.snapshot();
        case.acknowledge(1, 1, 0);
        case.harness.full_set(1, 0, 1, 1000);
        assert!(case.harness.inspect().is_ok(), "{fact}");
        assert!(case.observe().is_err(), "{fact}");
    }
}

#[test]
fn a_quota_or_daily_transition_before_exact_ack_is_not_a_causal_post_state() {
    for fact in ["quota", "daily"] {
        let mut case = Case::new(2, 0, 0);
        if fact == "quota" {
            case.harness.feed(11320, quota_value(1, 0));
        } else {
            case.harness.feed(10400, daily_value(1));
        }
        case.acknowledge(1, 1, 0);
        case.harness.full_set(1, 0, 1, 1000);
        assert!(case.observe().is_err(), "{fact}");
    }
}

#[test]
fn exact_ack_must_be_retained_after_handoff_without_substitution_or_another_ack() {
    for fault in ["body", "command", "stale", "duplicate", "unknown"] {
        let mut case = Case::new(2, 0, 0);
        case.acknowledge(if fault == "unknown" { 2 } else { 1 }, 1, 0);
        let mut passed = case.ack.as_ref().unwrap().clone();
        match fault {
            "body" => passed.body = vec![1].into(),
            "command" => passed.command = 11321,
            "stale" => passed.sequence = case.handoff.cursor(),
            "duplicate" => {
                case.harness
                    .feed(11324, json!({"result":1,"msg":"","count":1,"buy_count":0}));
            }
            _ => {}
        }
        case.harness.full_set(1, 0, 1, 1000);
        assert!(
            case.observe_with(&passed, &case.handoff, &case.handoff_wallet)
                .is_err(),
            "{fault}"
        );
    }
}

#[test]
fn wrong_handoff_request_or_stale_independent_post_facts_remain_parent_refusals() {
    let mut case = Case::new(2, 0, 0);
    case.acknowledge(1, 1, 0);
    case.harness.full_set(1, 0, 1, 1000);
    let after = case.harness.tracker.snapshot();
    let after_wallet = case.harness.wallet.snapshot();
    let Plan::Sweep(step) = &case.plan else {
        panic!("expected sweep")
    };
    let wrong = super::super::request(&case.harness.codec, 11324, json!({"tower":76})).unwrap();
    assert!(after
        .sweep_window(
            &case.harness.codec,
            step,
            WindowInputs {
                before: &case.before,
                handoff: &case.handoff,
                before_wallet: &case.before_wallet,
                handoff_wallet: &case.handoff_wallet,
                after_wallet: &after_wallet,
                request: &wrong,
                ack: case.ack.as_ref().unwrap(),
            }
        )
        .is_err());
    let mut stale = Case::new(2, 0, 0);
    stale.acknowledge(1, 1, 0);
    stale.harness.feed(11320, quota_value(1, 0));
    stale.harness.feed(10400, daily_value(1));
    assert!(stale.observe().is_err());
}

#[test]
fn unchanged_normalized_award_order_and_unrelated_daily_rows_do_not_fake_changes() {
    let mut case = Case::new(2, 0, 0);
    case.acknowledge(1, 1, 0);
    let mut reordered = quota_value(1, 0);
    reordered["award_list"].as_array_mut().unwrap().reverse();
    case.harness.feed(11320, reordered);
    let mut unrelated = daily_value(1);
    unrelated["quest_list"].as_array_mut().unwrap().push(json!({
        "id":90013,"finish":0,"accept_time":1,"progress":[]
    }));
    case.harness.feed(10400, unrelated);
    case.harness.full_set(1, 0, 1, 1000);
    assert!(case.observe().is_ok());
}

#[test]
fn unrelated_purchase_counter_growth_reset_or_second_price_cannot_be_observed_as_one_action() {
    for fault in ["count", "bought", "progress", "second_price"] {
        let mut case = Case::new(0, 0, 1);
        case.acknowledge(1, 1, 1);
        let (count, bought, progress, gold) = match fault {
            "count" => (2, 1, 1, 980),
            "bought" => (1, 2, 1, 980),
            "progress" => (1, 1, 2, 980),
            _ => (1, 1, 1, 970),
        };
        case.harness.full_set(count, bought, progress, gold);
        assert!(case.observe().is_err(), "{fault}");
    }
}

#[test]
fn server_close_frame_invalidates_current_and_any_older_continuous_window() {
    let mut case = Case::new(2, 0, 0);
    let closed = packet(
        &case.harness.codec,
        case.harness.sequence + 1,
        10310,
        json!({"is_show":1,"msg":"fixture"}),
    );
    case.harness
        .remember(closed, case.harness.at + Duration::from_millis(1));
    assert!(case.harness.inspect().is_err());
    assert_eq!(
        case.harness
            .tracker
            .snapshot()
            .last_invalidation()
            .unwrap()
            .kind,
        InvalidationKind::Disconnected
    );
    case.acknowledge(1, 1, 0);
    case.harness.full_set(1, 0, 1, 1000);
    assert!(case.observe().is_err());
}
