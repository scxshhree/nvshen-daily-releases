use super::*;
use crate::codec;
use serde_json::{json, Value};
use std::time::Duration;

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

struct Fixture {
    codec: Codec,
    tracker: DiamondTracker,
    start: Instant,
}

impl Fixture {
    fn empty(nonce: SessionNonce) -> Self {
        Self {
            codec: Codec::new(crate::PROTOCOL).unwrap(),
            tracker: DiamondTracker::new(nonce),
            start: Instant::now(),
        }
    }

    fn new(gold: u32, red_gold: u32) -> Self {
        let mut fixture = Self::empty(SessionNonce::generate());
        fixture.full(gold, red_gold);
        fixture
    }

    fn snapshot(&self) -> DiamondSnapshot {
        self.tracker.snapshot()
    }

    fn remember(&mut self, command: u16, value: Value) -> u64 {
        let sequence = self.snapshot().cursor() + 1;
        let packet = packet(&self.codec, sequence, command, value);
        let at = self.start + Duration::from_millis(sequence);
        self.tracker.remember(&self.codec, &packet, at);
        sequence
    }

    fn full(&mut self, gold: u32, red_gold: u32) -> u64 {
        self.remember(10302, json!({"gold":gold, "red_gold":red_gold}))
    }

    fn update(&mut self, rows: Value) -> u64 {
        self.remember(10305, json!({"assets":rows}))
    }

    fn ack(&mut self) -> u64 {
        self.remember(11080, json!({"result":1, "msg":""}))
    }
}

#[test]
fn first_tower_buy_requires_exact_gross_twenty_and_a_new_full_read() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":3, "val":80}]));
    fixture.full(80, 0);
    let after = fixture.snapshot();
    let proof = DiamondProof::first_tower_buy(&before, ack, &after).unwrap();
    assert_eq!(proof.kind(), DiamondProofKind::FirstTowerBuy);
    assert_eq!(proof.session_nonce(), before.session_nonce());
    assert_eq!(proof.before_cursor(), 1);
    assert_eq!(proof.ack_cursor(), 2);
    assert_eq!(proof.after_cursor(), 4);
    assert_eq!(proof.original_baseline().sequence(), 1);
    assert_eq!(proof.after_baseline().sequence(), 4);
    assert_eq!(proof.before().gold(), 100);
    assert_eq!(proof.before().red_gold(), 0);
    assert_eq!(proof.after().gold(), 80);
    assert_eq!(proof.after().red_gold(), 0);
    assert_eq!(proof.changes().gold_decrease(), 20);
    assert_eq!(proof.changes().gold_increase(), 0);
    assert_eq!(proof.changes().red_gold_decrease(), 0);
    assert_eq!(proof.changes().red_gold_increase(), 0);
    assert_eq!(after.history().len(), 3);
    assert_eq!(
        after.observed_at(),
        Some(fixture.start + Duration::from_millis(4))
    );
    assert!(after.last_invalidation().is_none());
}

#[test]
fn native_partial_before_ack_is_counted_without_claiming_ack_authority() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    fixture.update(json!([{"label":3, "val":80}]));
    let partial = fixture.snapshot();
    assert_eq!(partial.values().unwrap().full_baseline().sequence(), 1);
    assert_eq!(partial.values().unwrap().gold().observation().sequence(), 2);
    assert_eq!(
        partial
            .values()
            .unwrap()
            .red_gold()
            .observation()
            .sequence(),
        1
    );
    let ack = fixture.ack();
    fixture.full(80, 0);
    let after = fixture.snapshot();
    let proof = DiamondProof::first_tower_buy(&before, ack, &after).unwrap();
    assert_eq!(proof.changes().gold_decrease(), 20);
    let events = after.history_since(&before).unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].observation.sequence(), 2);
    assert!(!events[0].full);
    assert_eq!(events[1].observation.sequence(), 4);
    assert!(events[1].full);
}

#[test]
fn unchanged_sweep_validates_but_ignores_native_nonwallet_labels() {
    assert_eq!(crate::assets::labels()[&3], "gold");
    assert_eq!(crate::assets::labels()[&4], "red_gold");
    assert_eq!(crate::assets::labels()[&15], "red_gold_or_gold");
    let mut fixture = Fixture::new(100, 50);
    let before = fixture.snapshot();
    fixture.update(json!([
        {"label":1, "val":0},
        {"label":2, "val":4294967295_u32},
        {"label":255, "val":900}
    ]));
    let ack = fixture.ack();
    fixture.full(100, 50);
    let after = fixture.snapshot();
    let proof = DiamondProof::unchanged_sweep(&before, ack, &after).unwrap();
    assert_eq!(proof.kind(), DiamondProofKind::UnchangedSweep);
    assert_eq!(proof.changes(), &DiamondChanges::default());
    let events = after.history_since(&before).unwrap();
    assert_eq!(events[0].before, events[0].after);
    assert_eq!(events[0].after.unwrap().gold(), 100);
    assert_eq!(events[0].after.unwrap().red_gold(), 50);
    assert!(events[0].invalidation.is_none());
}

#[test]
fn a_full_only_transition_records_the_decrease_instead_of_requiring_a_partial() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.full(80, 0);
    let after = fixture.snapshot();
    let events = after.history_since(&before).unwrap();
    assert_eq!(events.len(), 1);
    assert!(events[0].full);
    assert_eq!(events[0].before.unwrap().gold(), 100);
    assert_eq!(events[0].after.unwrap().gold(), 80);
    assert!(DiamondProof::first_tower_buy(&before, ack, &after).is_ok());
    assert_eq!(
        DiamondProof::unchanged_sweep(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
}

#[test]
fn net_twenty_from_one_hundred_debit_and_eighty_income_is_refused() {
    let mut fixture = Fixture::new(200, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":3, "val":100}]));
    fixture.update(json!([{"label":3, "val":180}]));
    fixture.full(180, 0);
    let after = fixture.snapshot();
    let window = compare(&before, ack, &after).unwrap();
    assert_eq!(window.changes.gold_decrease(), 100);
    assert_eq!(window.changes.gold_increase(), 80);
    assert_eq!(window.before.gold() - window.after.gold(), 20);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
}

#[test]
fn income_followed_by_a_larger_debit_is_not_a_twenty_diamond_purchase() {
    let mut fixture = Fixture::new(200, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":3, "val":280}]));
    fixture.update(json!([{"label":3, "val":180}]));
    fixture.full(180, 0);
    let after = fixture.snapshot();
    let window = compare(&before, ack, &after).unwrap();
    assert_eq!(window.changes.gold_increase(), 80);
    assert_eq!(window.changes.gold_decrease(), 100);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
}

#[test]
fn changed_then_restored_pairs_are_retained_and_refuse_unchanged_sweep() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":3, "val":99}, {"label":4, "val":1}]));
    fixture.update(json!([{"label":3, "val":100}, {"label":4, "val":0}]));
    fixture.full(100, 0);
    let after = fixture.snapshot();
    let window = compare(&before, ack, &after).unwrap();
    assert_eq!(window.before, window.after);
    assert_eq!(window.changes.gold_decrease(), 1);
    assert_eq!(window.changes.gold_increase(), 1);
    assert_eq!(window.changes.red_gold_decrease(), 1);
    assert_eq!(window.changes.red_gold_increase(), 1);
    let events = after.history_since(&before).unwrap();
    assert_ne!(events[0].after, events[1].after);
    assert_eq!(
        DiamondProof::unchanged_sweep(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
}

#[test]
fn red_gold_changes_alone_also_prevent_an_unchanged_sweep() {
    let mut fixture = Fixture::new(100, 20);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":4, "val":19}]));
    fixture.full(100, 19);
    let after = fixture.snapshot();
    let window = compare(&before, ack, &after).unwrap();
    assert_eq!(window.changes.gold_decrease(), 0);
    assert_eq!(window.changes.red_gold_decrease(), 1);
    assert_eq!(
        DiamondProof::unchanged_sweep(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
}

#[test]
fn first_buy_enforces_exact_affordability_red_zero_and_twenty_not_nineteen_or_twenty_one() {
    for (gold, red, end_gold, end_red, accepted) in [
        (20, 0, 0, 0, true),
        (19, 0, 0, 0, false),
        (100, 0, 81, 0, false),
        (100, 0, 79, 0, false),
        (100, 0, 100, 0, false),
        (100, 1, 80, 1, true),
        (100, 0, 80, 1, false),
        (100, 1, 81, 0, true),
        (500, 100, 500, 80, true),
        (500, 100, 500, 81, false),
        (500, 100, 520, 60, false),
        (u32::MAX, 0, u32::MAX - 20, 0, true),
    ] {
        let mut fixture = Fixture::new(gold, red);
        let before = fixture.snapshot();
        let ack = fixture.ack();
        fixture.full(end_gold, end_red);
        assert_eq!(
            DiamondProof::first_tower_buy(&before, ack, &fixture.snapshot()).is_ok(),
            accepted,
            "{gold}/{red} -> {end_gold}/{end_red}"
        );
    }
}

#[test]
fn partial_without_a_new_full_read_does_not_finish_a_window() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":3, "val":80}]));
    let after = fixture.snapshot();
    assert_eq!(after.values().unwrap().gold().value(), 80);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &after),
        Err(DiamondHistoryError::Baseline)
    );
}

#[test]
fn a_full_baseline_at_or_before_ack_is_not_a_post_ack_full_read() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    fixture.full(80, 0);
    let ack = fixture.ack();
    fixture.ack();
    let after = fixture.snapshot();
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &after),
        Err(DiamondHistoryError::Baseline)
    );
    assert_eq!(
        DiamondProof::first_tower_buy(&before, 2, &after),
        Err(DiamondHistoryError::Baseline)
    );
}

#[test]
fn comparison_uses_original_current_cursor_not_its_older_full_baseline() {
    let mut fixture = Fixture::new(100, 0);
    fixture.update(json!([{"label":3, "val":80}]));
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.full(80, 0);
    fixture.ack();
    let after = fixture.snapshot();
    let proof = DiamondProof::unchanged_sweep(&before, ack, &after).unwrap();
    assert_eq!(proof.before_cursor(), 2);
    assert_eq!(proof.original_baseline().sequence(), 1);
    assert_eq!(proof.after_cursor(), 5);
    assert_eq!(proof.after_baseline().sequence(), 4);
    assert_eq!(proof.before().gold(), 80);
    assert_eq!(proof.changes().gold_decrease(), 0);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &after),
        Err(DiamondHistoryError::Amounts)
    );
}

#[test]
fn ack_must_be_strictly_between_original_and_after_cursors() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    fixture.ack();
    fixture.full(80, 0);
    let after = fixture.snapshot();
    for ack in [0, before.cursor(), after.cursor(), after.cursor() + 1] {
        assert_eq!(
            DiamondProof::first_tower_buy(&before, ack, &after),
            Err(DiamondHistoryError::Window)
        );
    }
    assert_eq!(
        DiamondProof::first_tower_buy(&after, 2, &before),
        Err(DiamondHistoryError::Window)
    );
    assert!(before.history_since(&before).unwrap().is_empty());
    assert_eq!(
        DiamondProof::unchanged_sweep(&before, 2, &before),
        Err(DiamondHistoryError::Window)
    );
}

#[test]
fn zero_cursor_snapshot_cannot_be_used_as_an_original_baseline() {
    let mut fixture = Fixture::empty(SessionNonce::generate());
    let before = fixture.snapshot();
    fixture.full(100, 0);
    let ack = fixture.ack();
    fixture.full(80, 0);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &fixture.snapshot()),
        Err(DiamondHistoryError::Window)
    );
}

#[test]
fn neither_foreign_session_nor_same_nonce_foreign_tracker_can_splice_snapshots() {
    let nonce = SessionNonce::generate();
    let mut first = Fixture::empty(nonce);
    first.full(100, 0);
    let before = first.snapshot();
    for other_nonce in [nonce, SessionNonce::generate()] {
        let mut other = Fixture::empty(other_nonce);
        other.full(100, 0);
        let ack = other.ack();
        other.full(80, 0);
        let after = other.snapshot();
        assert_eq!(
            after.history_since(&before),
            Err(DiamondHistoryError::Foreign)
        );
        assert_eq!(
            DiamondProof::first_tower_buy(&before, ack, &after),
            Err(DiamondHistoryError::Foreign)
        );
    }
}

#[test]
fn bootstrap_partials_do_not_create_or_heal_a_full_baseline() {
    let mut fixture = Fixture::empty(SessionNonce::generate());
    fixture.update(json!([{"label":3, "val":100}, {"label":4, "val":0}]));
    let before = fixture.snapshot();
    assert!(before.values().is_none());
    assert_eq!(
        before.last_invalidation().unwrap().kind,
        DiamondInvalidationKind::MissingBaseline
    );
    fixture.update(json!([{"label":3, "val":80}, {"label":4, "val":0}]));
    assert!(fixture.snapshot().values().is_none());
    let ack = fixture.ack();
    fixture.full(80, 0);
    let healed = fixture.snapshot();
    assert_eq!(healed.values().unwrap().full_baseline().sequence(), 4);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &healed),
        Err(DiamondHistoryError::Baseline)
    );
    assert_eq!(
        healed.last_invalidation().unwrap().observation.sequence(),
        2
    );
    let next_ack = fixture.ack();
    fixture.full(80, 0);
    assert!(DiamondProof::unchanged_sweep(&healed, next_ack, &fixture.snapshot()).is_ok());
}

#[test]
fn invalid_then_healed_windows_stay_invalid_but_later_clean_windows_are_usable() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let ack = fixture.ack();
    fixture.update(json!([{"label":255, "val":1}, {"label":255, "val":2}]));
    let invalid = fixture.snapshot();
    assert!(invalid.values().is_none());
    assert_eq!(
        invalid.last_invalidation().unwrap().kind,
        DiamondInvalidationKind::InvalidUpdate
    );
    fixture.update(json!([{"label":3, "val":80}]));
    assert!(fixture.snapshot().values().is_none());
    fixture.full(80, 0);
    let healed = fixture.snapshot();
    assert_eq!(healed.values().unwrap().gold().value(), 80);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, ack, &healed),
        Err(DiamondHistoryError::Invalidated)
    );
    let events = healed.history_since(&before).unwrap();
    assert_eq!(
        events[0].invalidation,
        Some(DiamondInvalidationKind::InvalidUpdate)
    );
    assert_eq!(
        events[1].invalidation,
        Some(DiamondInvalidationKind::MissingBaseline)
    );
    assert_eq!(events[2].invalidation, None);
    assert_eq!(
        healed.last_invalidation().unwrap().ordinal,
        events[1].ordinal
    );
    let clean_ack = fixture.ack();
    fixture.full(80, 0);
    let clean = fixture.snapshot();
    assert_eq!(clean.last_invalidation(), healed.last_invalidation());
    assert!(DiamondProof::unchanged_sweep(&healed, clean_ack, &clean).is_ok());
}

#[test]
fn duplicate_wallet_nonwallet_and_unknown_labels_all_invalidate_before_ignoring() {
    for label in [1, 3, 4, 15, 255] {
        let mut fixture = Fixture::new(100, 0);
        let before = fixture.snapshot();
        let ack = fixture.ack();
        fixture.update(json!([{"label":label, "val":10}, {"label":label, "val":20}]));
        let invalid = fixture.snapshot();
        assert!(invalid.values().is_none(), "label {label}");
        assert_eq!(
            invalid.last_invalidation().unwrap().kind,
            DiamondInvalidationKind::InvalidUpdate
        );
        assert_eq!(
            invalid.history().back().unwrap().before.unwrap().gold(),
            100
        );
        assert!(invalid.history().back().unwrap().after.is_none());
        fixture.full(100, 0);
        assert_eq!(
            DiamondProof::unchanged_sweep(&before, ack, &fixture.snapshot()),
            Err(DiamondHistoryError::Invalidated),
            "label {label}"
        );
    }
}

#[test]
fn full_and_partial_raw_tail_body_and_data_disagreement_invalidate() {
    for command in [10302, 10305] {
        for variation in 0..8 {
            let mut fixture = Fixture::new(100, 0);
            let before = fixture.snapshot();
            let ack = fixture.ack();
            let value = if command == 10302 {
                json!({"gold":80, "red_gold":0})
            } else {
                json!({"assets":[{"label":3, "val":80}]})
            };
            let mut bad = packet(&fixture.codec, 3, command, value);
            match variation {
                0 => bad.tail = vec![9].into(),
                1 => {
                    let mut body = bad.body.to_vec();
                    body.push(9);
                    bad.body = body.into();
                }
                2 => bad.body = bad.body[..bad.body.len() - 1].to_vec().into(),
                3 => bad.data = None,
                4 => {
                    let data = bad.data.as_mut().unwrap();
                    if command == 10302 {
                        data["gold"] = json!(79);
                    } else {
                        data["assets"][0]["val"] = json!(79);
                    }
                }
                5 => {
                    bad.data
                        .as_mut()
                        .unwrap()
                        .as_object_mut()
                        .unwrap()
                        .remove(if command == 10302 { "gold" } else { "assets" });
                }
                6 => {
                    bad.data.as_mut().unwrap()["extra"] = json!(1);
                }
                7 => {
                    let different = if command == 10302 {
                        json!({"gold":70, "red_gold":0})
                    } else {
                        json!({"assets":[{"label":3, "val":70}]})
                    };
                    bad.body = packet(&fixture.codec, 3, command, different).body;
                }
                _ => unreachable!(),
            }
            fixture.tracker.remember(
                &fixture.codec,
                &bad,
                fixture.start + Duration::from_millis(3),
            );
            let invalid = fixture.snapshot();
            assert!(invalid.values().is_none(), "{command}/{variation}");
            assert_eq!(
                invalid.last_invalidation().unwrap().kind,
                DiamondInvalidationKind::RawPacket,
                "{command}/{variation}"
            );
            fixture.full(80, 0);
            assert_eq!(
                DiamondProof::first_tower_buy(&before, ack, &fixture.snapshot()),
                Err(DiamondHistoryError::Invalidated),
                "{command}/{variation}"
            );
        }
    }
}

#[test]
fn even_an_ignored_unknown_label_requires_complete_raw_packet_agreement() {
    let mut fixture = Fixture::new(100, 0);
    let mut bad = packet(
        &fixture.codec,
        2,
        10305,
        json!({"assets":[{"label":255, "val":1}]}),
    );
    bad.data.as_mut().unwrap()["assets"][0]["val"] = json!(2);
    fixture.tracker.remember(
        &fixture.codec,
        &bad,
        fixture.start + Duration::from_millis(2),
    );
    assert!(fixture.snapshot().values().is_none());
    assert_eq!(
        fixture.snapshot().last_invalidation().unwrap().kind,
        DiamondInvalidationKind::RawPacket
    );
}

#[test]
fn zero_duplicate_regressed_and_gapped_cursors_retain_faults_after_original_cursor() {
    for command in [10302, 11080] {
        for sequence in [0, 1, 2, 3, 5] {
            let mut fixture = Fixture::new(100, 0);
            fixture.ack();
            fixture.full(100, 0);
            let before = fixture.snapshot();
            let value = if command == 10302 {
                json!({"gold":100, "red_gold":0})
            } else {
                json!({"result":1, "msg":""})
            };
            let bad = packet(&fixture.codec, sequence, command, value);
            fixture.tracker.remember(
                &fixture.codec,
                &bad,
                fixture.start + Duration::from_millis(4),
            );
            let invalid = fixture.snapshot();
            assert!(invalid.values().is_none(), "{command}/{sequence}");
            assert_eq!(invalid.cursor(), 3_u64.max(sequence));
            assert_eq!(
                invalid.last_invalidation().unwrap().kind,
                DiamondInvalidationKind::Cursor
            );
            let events = invalid.history_since(&before).unwrap();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].observation.sequence(), sequence);
            assert_eq!(
                events[0].invalidation,
                Some(DiamondInvalidationKind::Cursor)
            );
            let ack = fixture.ack();
            fixture.full(100, 0);
            let healed = fixture.snapshot();
            assert!(healed.values().is_some());
            assert_eq!(
                DiamondProof::unchanged_sweep(&before, ack, &healed),
                Err(DiamondHistoryError::Invalidated),
                "{command}/{sequence}"
            );
        }
    }
}

#[test]
fn nonasset_time_regression_invalidates_and_preserves_the_monotonic_high_water() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let bad = packet(&fixture.codec, 2, 11080, json!({"result":1, "msg":""}));
    fixture
        .tracker
        .remember(&fixture.codec, &bad, fixture.start);
    let invalid = fixture.snapshot();
    assert!(invalid.values().is_none());
    assert_eq!(invalid.cursor(), 2);
    assert_eq!(invalid.observed_at(), before.observed_at());
    assert_eq!(
        invalid.last_invalidation().unwrap().kind,
        DiamondInvalidationKind::ObservationTime
    );
    assert_eq!(
        invalid.history().back().unwrap().observation.observed_at(),
        fixture.start
    );
    let ack = fixture.ack();
    fixture.full(100, 0);
    assert_eq!(
        DiamondProof::unchanged_sweep(&before, ack, &fixture.snapshot()),
        Err(DiamondHistoryError::Invalidated)
    );
}

#[test]
fn equal_observation_instants_are_monotonic_and_accepted() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let at = before.observed_at().unwrap();
    let ack = packet(&fixture.codec, 2, 11080, json!({"result":1, "msg":""}));
    fixture.tracker.remember(&fixture.codec, &ack, at);
    let full = packet(&fixture.codec, 3, 10302, json!({"gold":100, "red_gold":0}));
    fixture.tracker.remember(&fixture.codec, &full, at);
    assert!(DiamondProof::unchanged_sweep(&before, 2, &fixture.snapshot()).is_ok());
}

#[test]
fn exactly_retained_history_is_usable_but_an_evicted_transition_is_not_empty() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    for value in 0..127 {
        fixture.update(json!([{"label":1, "val":value}]));
    }
    let ack = fixture.ack();
    fixture.full(100, 0);
    let boundary = fixture.snapshot();
    assert_eq!(boundary.history().len(), HISTORY_LIMIT);
    assert_eq!(boundary.history_floor, before.event_cursor);
    assert_eq!(
        boundary.history_since(&before).unwrap().len(),
        HISTORY_LIMIT
    );
    assert!(DiamondProof::unchanged_sweep(&before, ack, &boundary).is_ok());
    fixture.update(json!([{"label":1, "val":999}]));
    let after = fixture.snapshot();
    assert_eq!(after.history().len(), HISTORY_LIMIT);
    assert_eq!(
        after.history_since(&before),
        Err(DiamondHistoryError::History)
    );
    assert_eq!(
        DiamondProof::unchanged_sweep(&before, ack, &after),
        Err(DiamondHistoryError::History)
    );
    let clean_ack = fixture.ack();
    fixture.full(100, 0);
    assert!(DiamondProof::unchanged_sweep(&after, clean_ack, &fixture.snapshot()).is_ok());
}

#[test]
fn accepted_nonasset_packets_advance_global_cursor_without_evicting_asset_history() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let mut ack = 0;
    for _ in 0..200 {
        ack = fixture.ack();
    }
    assert_eq!(fixture.snapshot().cursor(), 201);
    assert_eq!(fixture.snapshot().history().len(), 1);
    fixture.full(100, 0);
    let after = fixture.snapshot();
    assert_eq!(after.history().len(), 2);
    assert_eq!(after.history_since(&before).unwrap().len(), 1);
    assert!(DiamondProof::unchanged_sweep(&before, ack, &after).is_ok());
}

#[test]
fn snapshots_and_existing_proofs_do_not_change_with_later_packets_or_invalidations() {
    let mut fixture = Fixture::new(100, 0);
    let before = fixture.snapshot();
    let before_copy = before.clone();
    fixture.update(json!([{"label":3, "val":80}]));
    let ack = fixture.ack();
    fixture.full(80, 0);
    let after = fixture.snapshot();
    let after_copy = after.clone();
    let proof = DiamondProof::first_tower_buy(&before, ack, &after).unwrap();
    fixture.update(json!([{"label":3, "val":0}]));
    fixture.update(json!([{"label":255, "val":1}, {"label":255, "val":2}]));
    fixture.full(100, 0);
    assert_eq!(before, before_copy);
    assert_eq!(after, after_copy);
    assert_eq!(before.cursor(), 1);
    assert_eq!(before.history().len(), 1);
    assert_eq!(before.values().unwrap().gold().value(), 100);
    assert_eq!(after.values().unwrap().gold().value(), 80);
    assert!(after.last_invalidation().is_none());
    assert_eq!(proof.before().gold(), 100);
    assert_eq!(proof.after().gold(), 80);
    assert_eq!(
        proof,
        DiamondProof::first_tower_buy(&before, ack, &after).unwrap()
    );
}

#[test]
fn gross_sum_addition_checks_each_currency_and_direction_for_overflow() {
    for increase in [false, true] {
        let mut fixture = Fixture::new(100, 100);
        let before = fixture.snapshot();
        let ack = fixture.ack();
        let end = if increase { 101 } else { 99 };
        fixture.full(end, end);
        let after = fixture.snapshot();
        let window = compare(&before, ack, &after).unwrap();
        for gold in [false, true] {
            let mut changes = DiamondChanges::default();
            match (gold, increase) {
                (true, false) => changes.gold_decrease = u64::MAX,
                (true, true) => changes.gold_increase = u64::MAX,
                (false, false) => changes.red_gold_decrease = u64::MAX,
                (false, true) => changes.red_gold_increase = u64::MAX,
            }
            assert_eq!(
                changes.add(window.before, window.after),
                Err(DiamondHistoryError::Overflow)
            );
        }
    }
}
