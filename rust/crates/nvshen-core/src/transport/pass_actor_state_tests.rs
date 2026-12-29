use super::*;
use serde_json::json;

fn packet(codec: &Codec, sequence: u64, command: u16, raw: Value) -> Packet {
    let body =
        crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &raw, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

fn rules() -> Rules {
    Rules::parse(
        &serde_json::from_str::<Value>(include_str!("../../../../data/battlepass-rules.json"))
            .unwrap(),
    )
    .unwrap()
}

fn holiday(rows: &[(u32, u32)]) -> Value {
    json!({"holiday_assets":rows.iter().map(|&(id,val)| json!({"id":id,"val":val}))
        .collect::<Vec<_>>()})
}

fn assets(gold: u32) -> Value {
    json!({"lev":100,"activity":120,"gold":gold,"red_gold":200,"coin":500})
}

fn state(query: u16, end_time: u32) -> Value {
    match query {
        24952 => json!({"period":0,"cur_day":3,"end_time":end_time,"lev":0,
            "rmb_status":0,"win_count":11,"list":[]}),
        29331 => json!({"group_id":44,"end_time":end_time,"activity":120,
            "junior_status":1,"senior_status":1,"reward_list":[]}),
        29620 => json!({"end_time":end_time,"activity":180,
            "junior_status":1,"senior_status":1,"reward_list":[]}),
        25219 => json!({"recruit_list":[{"group_id":1,"free_times":2,"reset_time":9000,
            "baodi_count":7,"lucky_holy_eqm":[{"pos":2,"lucky_holy_eqm":1234}],
            "all_award_count":80,"do_awards":[],"day_count":8,"is_open":1}]}),
        _ => unreachable!(),
    }
}

fn item(id: u32, bid: u32, quantity: u32) -> Value {
    json!({"id":id,"base_id":bid,"quantity":quantity})
}

struct Fixture {
    codec: Codec,
    tracker: PassActorState,
    stamp: ActorStamp,
    at: Instant,
}

impl Fixture {
    fn empty() -> Self {
        let nonce = SessionNonce::generate();
        Self {
            codec: Codec::new(crate::PROTOCOL).unwrap(),
            tracker: PassActorState::new(nonce, rules()),
            stamp: ActorStamp {
                nonce,
                cursor: 0,
                role_sequence: 0,
                inventory_epoch: 0,
                activity_epoch: 0,
                buffered_bytes: 0,
            },
            at: Instant::now(),
        }
    }

    fn new() -> Self {
        let mut fixture = Self::empty();
        fixture
            .feed(
                10301,
                json!({"rid":7,"srv_id":"fixture_s1","name":"fixture"}),
            )
            .unwrap();
        fixture.feed(10302, assets(5000)).unwrap();
        fixture.feed(10350, holiday(&[(991001, 10)])).unwrap();
        fixture
    }

    fn make(&self, command: u16, raw: Value) -> Packet {
        packet(&self.codec, self.stamp.cursor + 1, command, raw)
    }

    fn observe(&mut self, packet: &Packet) -> Result<()> {
        self.at += Duration::from_millis(1);
        self.stamp.cursor = packet.sequence;
        if packet.command == 10301 {
            self.stamp.role_sequence = packet.sequence;
        }
        if [10510, 10511, 10512].contains(&packet.command) {
            self.stamp.inventory_epoch += 1;
        }
        if packet.command == 16607
            && packet
                .data
                .as_ref()
                .and_then(|raw| raw.get("type"))
                .and_then(Value::as_u64)
                == Some(0)
        {
            self.stamp.activity_epoch += 1;
        }
        self.tracker
            .remember(&self.codec, packet, self.at, self.stamp)
    }

    fn feed(&mut self, command: u16, raw: Value) -> Result<Packet> {
        let packet = self.make(command, raw);
        self.observe(&packet)?;
        Ok(packet)
    }

    fn begin(&mut self) -> CollectionOwner {
        self.tracker.begin_resources(self.stamp).unwrap()
    }

    fn page(
        &mut self,
        owner: &CollectionOwner,
        command: u16,
        items: Vec<Value>,
        extra: Option<Vec<Value>>,
    ) {
        self.tracker
            .begin_page(owner, self.stamp, command, self.at)
            .unwrap();
        let mut returned = vec![self
            .feed(
                command,
                json!({"volume":999,"open_times":0,"item_list":items}),
            )
            .unwrap()];
        self.feed(1199, json!({"time":1_800_000_000})).unwrap();
        if let Some(rows) = extra {
            returned.push(
                self.feed(supplement(command).unwrap(), json!({"item_list":rows}))
                    .unwrap(),
            );
        }
        self.at += BAG_QUIET;
        self.tracker
            .finish_page(owner, self.stamp, command, &returned, self.at)
            .unwrap();
    }

    fn pages(&mut self, owner: &CollectionOwner) {
        for command in 10500..=10503 {
            self.page(owner, command, vec![], None);
        }
    }

    fn snapshot(&mut self) -> ResourceObservation {
        let owner = self.begin();
        self.pages(&owner);
        // A real parent must drain its socket here; this fixture has no socket.
        self.tracker
            .finish_resources(&self.codec, &owner, self.stamp)
            .unwrap()
    }
}

#[test]
fn complete_holiday_prefix_survives_more_than_128_unrelated_actor_packets() {
    let mut f = Fixture::new();
    let original = f.tracker.holiday[0].clone();
    for _ in 0..180 {
        f.feed(1199, json!({"time":1_800_000_000})).unwrap();
    }
    f.feed(10351, holiday(&[(991001, 17)])).unwrap();
    let snapshot = f.snapshot();
    assert!(snapshot.actor_cursor() > 128);
    assert_eq!(f.tracker.holiday.len(), 2);
    assert!(same_packet(&original, &f.tracker.holiday[0]));
    assert_eq!(snapshot.resources().holiday_balances()[&991001], 17);
    assert!(snapshot.resources().resource_cursor() < snapshot.actor_cursor());
    f.tracker.check_observation(f.stamp, &snapshot).unwrap();
}

#[test]
fn full_resets_and_absolute_holiday_updates_keep_the_entire_original_chain() {
    let mut f = Fixture::new();
    let before = f.snapshot();
    let prefix = f.tracker.holiday.clone();
    f.feed(10351, holiday(&[(991001, 3), (991002, 9)])).unwrap();
    f.feed(10350, holiday(&[(991002, 4)])).unwrap();
    f.feed(10351, holiday(&[(991002, 7)])).unwrap();
    let after = f.snapshot();
    assert_eq!(f.tracker.holiday.len(), 4);
    assert!(same_packet(&prefix[0], &f.tracker.holiday[0]));
    assert_eq!(before.resources().holiday_balances()[&991001], 10);
    assert!(!after.resources().holiday_balances().contains_key(&991001));
    assert_eq!(after.resources().holiday_balances()[&991002], 7);
}

#[test]
fn holiday_update_before_baseline_poison_cannot_be_healed_by_later_full() {
    let mut f = Fixture::empty();
    assert_eq!(
        f.feed(10351, holiday(&[(1, 10)])).unwrap_err(),
        ObservationError::HolidayBaseline
    );
    assert_eq!(
        f.feed(10350, holiday(&[(1, 10)])).unwrap_err(),
        ObservationError::HolidayBaseline
    );
    assert_eq!(
        f.tracker.begin_resources(f.stamp).unwrap_err(),
        ObservationError::HolidayBaseline
    );
    assert!(f.tracker.holiday.is_empty());
}

#[test]
fn malformed_duplicate_zero_id_and_body_data_tail_faults_poison_holiday_history() {
    for fault in [
        "zero",
        "duplicate",
        "body",
        "data",
        "no-data",
        "tail",
        "decoded-tail",
    ] {
        let mut f = Fixture::new();
        let raw = match fault {
            "zero" => holiday(&[(0, 1)]),
            "duplicate" => holiday(&[(1, 2), (1, 3)]),
            _ => holiday(&[(1, 2)]),
        };
        let mut native = f.make(10351, raw);
        match fault {
            "body" => native.body = vec![255].into(),
            "data" => native.data = Some(holiday(&[(1, 99)])),
            "no-data" => native.data = None,
            "tail" => native.tail = vec![1].into(),
            "decoded-tail" => {
                let mut body = native.body.to_vec();
                body.push(0);
                native.body = body.into();
            }
            _ => (),
        }
        assert!(f.observe(&native).is_err(), "{fault}");
        assert_eq!(f.tracker.holiday.len(), 1, "{fault}");
        assert!(f.feed(10350, holiday(&[])).is_err(), "{fault}");
        assert!(f.tracker.begin_resources(f.stamp).is_err(), "{fault}");
    }
}

#[test]
fn native_holiday_packet_limit_refuses_instead_of_evicting_old_history() {
    let mut f = Fixture::new();
    for _ in 1..HISTORY_PACKETS {
        f.feed(10351, holiday(&[])).unwrap();
    }
    assert_eq!(f.tracker.holiday.len(), HISTORY_PACKETS);
    assert_eq!(
        f.feed(10350, holiday(&[])).unwrap_err(),
        ObservationError::Limit
    );
    assert_eq!(f.tracker.holiday.len(), HISTORY_PACKETS);
    assert_eq!(f.tracker.holiday[0].command, 10350);
    assert!(f.tracker.begin_resources(f.stamp).is_err());
}

#[test]
fn native_holiday_byte_limit_refuses_without_truncation_or_reset_healing() {
    let mut f = Fixture::new();
    let rows: Vec<_> = (1..=u16::MAX).map(|id| json!({"id":id,"val":1})).collect();
    let template = f.make(10350, json!({"holiday_assets":rows}));
    let mut accepted = 0;
    loop {
        let mut native = template.clone();
        native.sequence = f.stamp.cursor + 1;
        let would_exceed = f.tracker.holiday_bytes + native.body.len() > BATCH_BYTES;
        let result = f.observe(&native);
        if would_exceed {
            assert_eq!(result.unwrap_err(), ObservationError::Limit);
            break;
        }
        result.unwrap();
        accepted += 1;
        assert!(accepted < HISTORY_PACKETS);
    }
    assert_eq!(f.tracker.holiday.len(), accepted + 1);
    assert!(f.tracker.holiday_bytes <= BATCH_BYTES);
    assert!(f.feed(10350, holiday(&[])).is_err());
}

#[test]
fn missing_prefix_skipped_duplicate_and_regressing_receive_cursors_poison() {
    for fault in ["prefix", "gap", "duplicate", "time"] {
        let mut f = if fault == "prefix" {
            Fixture::empty()
        } else {
            Fixture::new()
        };
        let mut native = f.make(1199, json!({"time":1_800_000_000}));
        match fault {
            "prefix" | "gap" => native.sequence += 1,
            "duplicate" => native.sequence -= 1,
            _ => f.at -= Duration::from_secs(1),
        }
        assert!(f.observe(&native).is_err(), "{fault}");
        assert!(f.tracker.begin_resources(f.stamp).is_err(), "{fault}");
    }
}

#[test]
fn unchanged_full_assets_support_item_only_reads_and_identical_absolute_pushes() {
    let mut f = Fixture::new();
    let first = f.snapshot();
    let full = f.tracker.assets.clone().unwrap();
    f.feed(
        10305,
        json!({"assets":[{"label":3,"val":5000},{"label":4,"val":200}]}),
    )
    .unwrap();
    f.tracker.check_observation(f.stamp, &first).unwrap();
    let second = f.snapshot();
    assert_eq!(
        first.resources().assets_cursor(),
        second.resources().assets_cursor()
    );
    assert!(same_packet(&full, f.tracker.assets.as_ref().unwrap()));
    assert_eq!(second.resources().assets().total_diamonds().unwrap(), 5200);
}

#[test]
fn partial_currency_change_stays_dirty_even_if_a_push_returns_to_original_value() {
    let mut f = Fixture::new();
    let retained = f.tracker.assets.clone().unwrap();
    f.feed(10305, json!({"assets":[{"label":3,"val":4900}]}))
        .unwrap();
    assert_eq!(
        f.tracker.begin_resources(f.stamp).unwrap_err(),
        ObservationError::Assets
    );
    f.feed(10305, json!({"assets":[{"label":3,"val":5000}]}))
        .unwrap();
    assert_eq!(
        f.tracker.begin_resources(f.stamp).unwrap_err(),
        ObservationError::Assets
    );
    assert!(same_packet(&retained, f.tracker.assets.as_ref().unwrap()));
    f.feed(10302, assets(5000)).unwrap();
    let repaired = f.snapshot();
    assert!(repaired.resources().assets_cursor() > retained.sequence);
}

#[test]
fn unknown_duplicate_malformed_or_missing_asset_baselines_require_a_real_full_packet() {
    for fault in [
        "unknown",
        "duplicate",
        "tail",
        "before-full",
        "malformed-full",
    ] {
        let mut f = if fault == "before-full" {
            Fixture::empty()
        } else {
            Fixture::new()
        };
        if fault == "before-full" {
            f.feed(
                10301,
                json!({"rid":7,"srv_id":"fixture_s1","name":"fixture"}),
            )
            .unwrap();
            f.feed(10350, holiday(&[(991001, 10)])).unwrap();
        }
        let raw = match fault {
            "unknown" => json!({"assets":[{"label":255,"val":1}]}),
            "duplicate" => json!({"assets":[{"label":3,"val":5000},{"label":3,"val":5000}]}),
            _ => json!({"assets":[{"label":3,"val":5000}]}),
        };
        let command = if fault == "malformed-full" {
            10302
        } else {
            10305
        };
        let mut native = f.make(command, if command == 10302 { assets(5000) } else { raw });
        if matches!(fault, "tail" | "malformed-full") {
            native.tail = vec![1].into();
        }
        let _ = f.observe(&native);
        assert_eq!(
            f.tracker.begin_resources(f.stamp).unwrap_err(),
            ObservationError::Assets,
            "{fault}"
        );
        f.feed(10302, assets(5000)).unwrap();
        f.snapshot();
    }
}

#[test]
fn all_four_owned_pages_reuse_native_multipart_merge_and_exact_related_counts() {
    let mut f = Fixture::new();
    let owner = f.begin();
    f.page(
        &owner,
        10500,
        vec![item(1, 72005, 10)],
        Some(vec![item(1, 72005, 10), item(2, 72005, 3)]),
    );
    f.page(
        &owner,
        10501,
        vec![item(1, 72005, 7)],
        Some(vec![item(2, 40101, 2)]),
    );
    f.page(&owner, 10502, vec![item(1, 10004, 4)], None);
    f.page(&owner, 10503, vec![item(1, 72005, 9)], None);
    let snapshot = f
        .tracker
        .finish_resources(&f.codec, &owner, f.stamp)
        .unwrap();
    assert_eq!(snapshot.resources().bag_totals()[&72005], 29);
    assert_eq!(snapshot.resources().bag_totals()[&40101], 2);
    assert_eq!(snapshot.resources().bag_totals()[&10004], 4);
    assert_eq!(snapshot.resources().pages()[0].packet_count(), 2);
    assert_eq!(snapshot.resources().pages()[1].packet_count(), 2);
    assert_eq!(snapshot.resources().pages()[2].packet_count(), 1);
}

#[test]
fn incomplete_out_of_order_overlapping_and_foreign_page_collections_refuse() {
    for fault in ["missing", "order", "overlap", "foreign"] {
        let mut f = Fixture::new();
        let owner = f.begin();
        let error = match fault {
            "missing" => {
                f.page(&owner, 10500, vec![], None);
                f.tracker
                    .finish_resources(&f.codec, &owner, f.stamp)
                    .unwrap_err()
            }
            "order" => f
                .tracker
                .begin_page(&owner, f.stamp, 10501, f.at)
                .unwrap_err(),
            "overlap" => {
                f.tracker.begin_page(&owner, f.stamp, 10500, f.at).unwrap();
                f.tracker
                    .begin_page(&owner, f.stamp, 10500, f.at)
                    .unwrap_err()
            }
            _ => {
                let foreign = CollectionOwner {
                    tracker: Uuid::new_v4(),
                    nonce: f.stamp.nonce,
                    number: owner.number,
                };
                f.tracker
                    .begin_page(&foreign, f.stamp, 10500, f.at)
                    .unwrap_err()
            }
        };
        assert!(
            matches!(
                error,
                ObservationError::Ownership | ObservationError::Foreign
            ),
            "{fault}"
        );
        assert!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .is_err(),
            "{fault}"
        );
    }
}

#[test]
fn actual_returned_page_list_must_match_receive_owned_body_data_tail_sequence_and_count() {
    for fault in ["missing", "body", "data", "tail", "sequence", "command"] {
        let mut f = Fixture::new();
        let owner = f.begin();
        f.tracker.begin_page(&owner, f.stamp, 10500, f.at).unwrap();
        let original = f
            .feed(10500, json!({"volume":999,"open_times":0,"item_list":[]}))
            .unwrap();
        let mut returned = vec![original];
        match fault {
            "missing" => returned.clear(),
            "body" => returned[0].body = vec![0].into(),
            "data" => returned[0].data = Some(json!({})),
            "tail" => returned[0].tail = vec![1].into(),
            "sequence" => returned[0].sequence += 1,
            _ => returned[0].command = 10501,
        }
        f.at += BAG_QUIET;
        assert_eq!(
            f.tracker
                .finish_page(&owner, f.stamp, 10500, &returned, f.at)
                .unwrap_err(),
            ObservationError::Ownership,
            "{fault}"
        );
    }
}

#[test]
fn prebase_supplements_duplicate_bases_and_wrong_page_traffic_fail_owned_window() {
    for fault in ["supplement-first", "base-again", "wrong-page"] {
        let mut f = Fixture::new();
        let owner = f.begin();
        f.tracker.begin_page(&owner, f.stamp, 10500, f.at).unwrap();
        if fault != "supplement-first" {
            f.feed(10500, json!({"volume":999,"open_times":0,"item_list":[]}))
                .unwrap();
        }
        let result = match fault {
            "supplement-first" => f.feed(10504, json!({"item_list":[]})),
            "base-again" => f.feed(10500, json!({"volume":999,"open_times":0,"item_list":[]})),
            _ => f.feed(10501, json!({"volume":999,"open_times":0,"item_list":[]})),
        };
        assert!(result.is_err(), "{fault}");
        assert!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .is_err(),
            "{fault}"
        );
    }
}

#[test]
fn premature_quiet_result_stays_failed_until_explicit_abort_and_fresh_owner() {
    let mut f = Fixture::new();
    let owner = f.begin();
    f.tracker.begin_page(&owner, f.stamp, 10500, f.at).unwrap();
    let returned = vec![f
        .feed(10500, json!({"volume":999,"open_times":0,"item_list":[]}))
        .unwrap()];
    assert_eq!(
        f.tracker
            .finish_page(&owner, f.stamp, 10500, &returned, f.at)
            .unwrap_err(),
        ObservationError::Quiet
    );
    f.at += BAG_QUIET;
    assert!(f
        .tracker
        .finish_page(&owner, f.stamp, 10500, &returned, f.at)
        .is_err());
    f.tracker.abort_resources(&owner).unwrap();
    let fresh = f.begin();
    assert_ne!(owner.number, fresh.number);
    assert!(f.tracker.begin_page(&owner, f.stamp, 10500, f.at).is_err());
    f.tracker.abort_resources(&fresh).unwrap();
    f.snapshot();
}

#[test]
fn late_bag_packets_between_pages_or_at_final_drain_invalidate_unfinished_resources() {
    for phase in ["between", "active-next", "final"] {
        let mut f = Fixture::new();
        let owner = f.begin();
        f.page(&owner, 10500, vec![], None);
        match phase {
            "active-next" => f.tracker.begin_page(&owner, f.stamp, 10501, f.at).unwrap(),
            "final" => {
                for command in 10501..=10503 {
                    f.page(&owner, command, vec![], None);
                }
            }
            _ => (),
        }
        assert!(f.feed(10504, json!({"item_list":[]})).is_err(), "{phase}");
        assert!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .is_err(),
            "{phase}"
        );
    }
}

#[test]
fn late_state_holiday_full_assets_currency_role_and_native_epochs_invalidate_collection() {
    for cause in [
        "state",
        "holiday",
        "full",
        "currency",
        "role",
        "inventory",
        "activity",
    ] {
        let mut f = Fixture::new();
        f.feed(29620, state(29620, 100)).unwrap();
        let owner = f.begin();
        f.page(&owner, 10500, vec![], None);
        let _ = match cause {
            "state" => f.feed(29620, state(29620, 100)),
            "holiday" => f.feed(10351, holiday(&[(991001, 10)])),
            "full" => f.feed(10302, assets(5000)),
            "currency" => f.feed(10305, json!({"assets":[{"label":3,"val":4999}]})),
            "role" => f.feed(
                10301,
                json!({"rid":7,"srv_id":"fixture_s1","name":"fixture"}),
            ),
            "inventory" => f.feed(10510, json!({})),
            _ => f.feed(16607, json!({"type":0})),
        };
        assert!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .is_err(),
            "{cause}"
        );
    }
}

#[test]
fn local_inventory_or_activity_epoch_changes_are_checked_without_a_received_packet() {
    for inventory in [true, false] {
        let mut f = Fixture::new();
        let owner = f.begin();
        f.pages(&owner);
        if inventory {
            f.stamp.inventory_epoch += 1;
        } else {
            f.stamp.activity_epoch += 1;
        }
        assert_eq!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .unwrap_err(),
            ObservationError::Changed
        );
        f.tracker.abort_resources(&owner).unwrap();
        f.snapshot();
    }
}

#[test]
fn receive_hook_requires_post_native_epoch_updates_and_exact_actual_role_cursor() {
    for command in [10510, 16607, 10301] {
        let mut f = Fixture::new();
        let native = f.make(
            command,
            if command == 16607 {
                json!({"type":0})
            } else {
                json!({})
            },
        );
        let mut stamp = f.stamp;
        stamp.cursor = native.sequence;
        assert_eq!(
            f.tracker
                .remember(&f.codec, &native, f.at + Duration::from_millis(1), stamp)
                .unwrap_err(),
            ObservationError::History
        );
    }
}

#[test]
fn partial_buffers_failed_input_and_foreign_nonce_cannot_publish_collections() {
    for cause in [
        "partial-before",
        "partial-finish",
        "failed-input",
        "foreign",
    ] {
        let mut f = Fixture::new();
        if cause == "partial-before" {
            f.stamp.buffered_bytes = 3;
            assert_eq!(
                f.tracker.begin_resources(f.stamp).unwrap_err(),
                ObservationError::Partial
            );
            continue;
        }
        let owner = f.begin();
        f.pages(&owner);
        match cause {
            "partial-finish" => f.stamp.buffered_bytes = 2,
            "failed-input" => f.tracker.invalidate_input().unwrap(),
            _ => f.stamp.nonce = SessionNonce::generate(),
        }
        assert!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .is_err(),
            "{cause}"
        );
    }
}

#[test]
fn snapshot_currentness_allows_unrelated_input_but_rejects_changed_or_foreign_observations() {
    let mut f = Fixture::new();
    let snapshot = f.snapshot();
    f.feed(1199, json!({"time":1_800_000_001})).unwrap();
    f.tracker.check_observation(f.stamp, &snapshot).unwrap();
    f.feed(10305, json!({"assets":[{"label":3,"val":4999}]}))
        .unwrap();
    assert_eq!(
        f.tracker.check_observation(f.stamp, &snapshot).unwrap_err(),
        ObservationError::Changed
    );
    let mut foreign = Fixture::new();
    assert_eq!(
        foreign
            .tracker
            .check_observation(foreign.stamp, &snapshot)
            .unwrap_err(),
        ObservationError::Foreign
    );
}

#[test]
fn all_four_states_keep_raw_native_fields_sequence_and_their_own_receive_instant() {
    let mut f = Fixture::new();
    let mut observed = BTreeMap::new();
    for query in QUERIES {
        let native = f.feed(query, state(query, 1234)).unwrap();
        observed.insert(query, (native, f.at));
        f.at += Duration::from_secs(2);
    }
    let snapshot = f.snapshot();
    for query in QUERIES {
        let value = snapshot.state(query).unwrap();
        assert!(same_packet(value.packet(), &observed[&query].0));
        assert_eq!(value.sequence(), observed[&query].0.sequence);
        assert_eq!(value.observed_at(), observed[&query].1);
        assert!(value.observed_at() < f.at);
    }
    assert_eq!(
        snapshot.state(24952).unwrap().state().value()["win_count"],
        11
    );
    assert_eq!(
        snapshot.state(25219).unwrap().state().value()["recruit_list"][0]["baodi_count"],
        7
    );
    assert!(snapshot.state(1199).is_err());
}

#[test]
fn absolute_and_remaining_deadlines_never_share_bag_completion_timestamps() {
    let mut f = Fixture::new();
    for query in [24952, 29331, 29620] {
        f.feed(query, state(query, 1185967)).unwrap();
    }
    let before = f.tracker.state(f.stamp, 29331).unwrap().clone();
    let at = before.observed_at();
    f.at += Duration::from_secs(5);
    let snapshot = f.snapshot();
    let bag_completed_at = f.at;
    assert_eq!(
        snapshot.state(24952).unwrap().deadline(),
        PassDeadline::Absolute(1185967)
    );
    assert_eq!(
        snapshot.state(29331).unwrap().deadline(),
        PassDeadline::Remaining {
            seconds: 1185967,
            observed_at: at
        }
    );
    assert_eq!(snapshot.state(29331).unwrap().observed_at(), at);
    f.at += Duration::from_secs(3);
    f.feed(29331, state(29331, 1185959)).unwrap();
    let after = f.tracker.state(f.stamp, 29331).unwrap().clone();
    assert!(before.elapsed_to(&after).unwrap() >= Duration::from_secs(8));
    assert!(
        before.elapsed_to(&after).unwrap() > after.observed_at().duration_since(bag_completed_at)
    );
    assert!(after.elapsed_to(&before).is_err());
}

#[test]
fn state_malformed_replacement_and_role_or_activity_change_cannot_reuse_old_state() {
    for cause in ["malformed", "role", "activity"] {
        let mut f = Fixture::new();
        f.feed(24952, state(24952, 100)).unwrap();
        match cause {
            "malformed" => {
                let mut raw = state(24952, 100);
                raw["period"] = json!(u16::MAX);
                assert!(f.feed(24952, raw).is_err());
            }
            "role" => {
                f.feed(10301, json!({"rid":7})).unwrap();
            }
            _ => {
                f.feed(16607, json!({"type":0})).unwrap();
            }
        }
        assert!(f.tracker.state(f.stamp, 24952).is_err(), "{cause}");
    }
}

#[test]
fn state_elapsed_rejects_another_family_another_tracker_or_same_observation() {
    let mut f = Fixture::new();
    f.feed(29331, state(29331, 100)).unwrap();
    let before = f.tracker.state(f.stamp, 29331).unwrap().clone();
    f.feed(29620, state(29620, 100)).unwrap();
    let other_family = f.tracker.state(f.stamp, 29620).unwrap().clone();
    assert!(before.elapsed_to(&other_family).is_err());
    assert!(before.elapsed_to(&before).is_err());
    let mut foreign = Fixture::new();
    foreign.feed(29331, state(29331, 100)).unwrap();
    assert!(before
        .elapsed_to(foreign.tracker.state(foreign.stamp, 29331).unwrap())
        .is_err());
}

#[test]
fn unfinished_collection_rejects_second_begin_and_can_only_be_aborted_by_its_owner() {
    let mut f = Fixture::new();
    let owner = f.begin();
    assert_eq!(
        f.tracker.begin_resources(f.stamp).unwrap_err(),
        ObservationError::Ownership
    );
    let foreign = CollectionOwner {
        tracker: f.tracker.identity,
        nonce: SessionNonce::generate(),
        number: owner.number,
    };
    assert_eq!(
        f.tracker.abort_resources(&foreign).unwrap_err(),
        ObservationError::Foreign
    );
    f.tracker.abort_resources(&owner).unwrap();
    f.snapshot();
}

#[test]
fn a_matching_current_asset_push_during_bag_collection_does_not_invent_a_currency_change() {
    let mut f = Fixture::new();
    let owner = f.begin();
    f.page(&owner, 10500, vec![], None);
    f.feed(10305, json!({"assets":[{"label":3,"val":5000}]}))
        .unwrap();
    for command in 10501..=10503 {
        f.page(&owner, command, vec![], None);
    }
    f.tracker
        .finish_resources(&f.codec, &owner, f.stamp)
        .unwrap();
}

#[test]
fn receive_time_cannot_precede_an_opened_or_already_completed_page_boundary() {
    for completed in [false, true] {
        let mut f = Fixture::new();
        let owner = f.begin();
        if completed {
            f.page(&owner, 10500, vec![], None);
        } else {
            f.at += Duration::from_secs(2);
            f.tracker.begin_page(&owner, f.stamp, 10500, f.at).unwrap();
        }
        f.at -= Duration::from_millis(100);
        assert_eq!(
            f.feed(1199, json!({"time":1_800_000_000})).unwrap_err(),
            ObservationError::Time
        );
        assert!(f
            .tracker
            .finish_resources(&f.codec, &owner, f.stamp)
            .is_err());
    }
}

#[test]
fn state_elapsed_rejects_role_or_activity_boundaries_despite_same_session_and_query() {
    for role in [true, false] {
        let mut f = Fixture::new();
        f.feed(29331, state(29331, 100)).unwrap();
        let before = f.tracker.state(f.stamp, 29331).unwrap().clone();
        if role {
            f.feed(10301, json!({"rid":7})).unwrap();
        } else {
            f.feed(16607, json!({"type":0})).unwrap();
        }
        f.feed(29331, state(29331, 99)).unwrap();
        let after = f.tracker.state(f.stamp, 29331).unwrap().clone();
        assert_eq!(
            before.elapsed_to(&after).unwrap_err(),
            ObservationError::Changed
        );
    }
}

#[test]
fn native_owned_page_packet_limit_does_not_publish_a_truncated_page() {
    let mut f = Fixture::new();
    let owner = f.begin();
    f.tracker.begin_page(&owner, f.stamp, 10500, f.at).unwrap();
    f.feed(10500, json!({"volume":999,"open_times":0,"item_list":[]}))
        .unwrap();
    for _ in 1..PAGE_PACKETS {
        f.feed(10504, json!({"item_list":[]})).unwrap();
    }
    assert_eq!(
        f.tracker
            .collection
            .as_ref()
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .packets
            .len(),
        PAGE_PACKETS
    );
    assert_eq!(
        f.feed(10504, json!({"item_list":[]})).unwrap_err(),
        ObservationError::Limit
    );
    assert_eq!(
        f.tracker
            .collection
            .as_ref()
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .packets
            .len(),
        PAGE_PACKETS
    );
    assert!(f
        .tracker
        .finish_resources(&f.codec, &owner, f.stamp)
        .is_err());
}

#[test]
fn malformed_activity_notifications_permanently_refuse_old_state_resources_and_collections() {
    for fault in [
        "empty-body",
        "missing-data",
        "mismatched-data",
        "tail",
        "decoded-tail",
    ] {
        let mut f = Fixture::new();
        f.feed(29331, state(29331, 100)).unwrap();
        let published = f.snapshot();
        f.tracker.check_observation(f.stamp, &published).unwrap();
        f.tracker.state(f.stamp, 29331).unwrap();
        let owner = f.begin();
        f.page(&owner, 10500, vec![], None);
        let mut notice = f.make(16607, json!({"type":1}));
        match fault {
            "empty-body" => {
                notice.body = Vec::new().into();
                notice.data = None;
            }
            "missing-data" => notice.data = None,
            "mismatched-data" => notice.data = Some(json!({"type":0})),
            "tail" => notice.tail = vec![1].into(),
            _ => {
                let mut body = notice.body.to_vec();
                body.push(0);
                notice.body = body.into();
            }
        }
        assert_eq!(
            f.observe(&notice).unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
        assert_eq!(
            f.tracker
                .check_observation(f.stamp, &published)
                .unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
        assert_eq!(
            f.tracker.state(f.stamp, 29331).unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
        assert_eq!(
            f.tracker
                .finish_resources(&f.codec, &owner, f.stamp)
                .unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
        f.tracker.abort_resources(&owner).unwrap();
        assert_eq!(
            f.tracker.begin_resources(f.stamp).unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
        assert_eq!(
            f.feed(16607, json!({"type":1})).unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
        assert_eq!(
            f.feed(29331, state(29331, 99)).unwrap_err(),
            ObservationError::Packet,
            "{fault}"
        );
    }
}

#[test]
fn valid_activity_notification_types_preserve_native_reset_and_nonreset_semantics() {
    let mut f = Fixture::new();
    f.feed(29620, state(29620, 100)).unwrap();
    let original = f.snapshot();
    let activity_epoch = f.stamp.activity_epoch;
    f.feed(16607, json!({"type":1})).unwrap();
    assert_eq!(f.stamp.activity_epoch, activity_epoch);
    f.tracker.check_observation(f.stamp, &original).unwrap();
    f.tracker.state(f.stamp, 29620).unwrap();
    let owner = f.begin();
    f.page(&owner, 10500, vec![], None);
    f.feed(16607, json!({"type":255})).unwrap();
    for command in 10501..=10503 {
        f.page(&owner, command, vec![], None);
    }
    let current = f
        .tracker
        .finish_resources(&f.codec, &owner, f.stamp)
        .unwrap();
    f.tracker.check_observation(f.stamp, &current).unwrap();
    f.feed(16607, json!({"type":0})).unwrap();
    assert_eq!(f.stamp.activity_epoch, activity_epoch + 1);
    assert_eq!(
        f.tracker.check_observation(f.stamp, &current).unwrap_err(),
        ObservationError::Changed
    );
    assert_eq!(
        f.tracker.state(f.stamp, 29620).unwrap_err(),
        ObservationError::State
    );
    f.feed(29620, state(29620, 99)).unwrap();
    f.snapshot().state(29620).unwrap();
}
