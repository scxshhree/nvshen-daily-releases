use super::*;
use serde_json::json;

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body =
        crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

fn row(id: u32, bid: u32, quantity: u32) -> Value {
    json!({"id":id,"base_id":bid,"quantity":quantity})
}

fn holiday(codec: &Codec, sequence: u64, command: u16, rows: &[(u32, u32)]) -> Packet {
    packet(
        codec,
        sequence,
        command,
        json!({"holiday_assets":rows.iter().map(|&(id,val)|json!({"id":id,"val":val}))
            .collect::<Vec<_>>()}),
    )
}

fn asset_fields() -> AssetFields {
    AssetFields::from_config(
        &serde_json::from_str::<Value>(include_str!("../../../data/asset-labels.json")).unwrap(),
    )
    .unwrap()
}

struct Fixture {
    nonce: SessionNonce,
    epoch: u64,
    pages: Vec<Vec<Packet>>,
    assets: Packet,
    holiday: Vec<Packet>,
}

impl Fixture {
    fn new(
        codec: &Codec,
        nonce: SessionNonce,
        page_start: u64,
        assets_sequence: u64,
        gold: u32,
        red_gold: u32,
    ) -> Self {
        let pages = (0..4)
            .map(|index| {
                vec![packet(
                    codec,
                    page_start + index + 1,
                    10500 + index as u16,
                    json!({"volume":999,"open_times":0,"item_list":[]}),
                )]
            })
            .collect();
        Self {
            nonce,
            epoch: 0,
            pages,
            assets: packet(
                codec,
                assets_sequence,
                10302,
                json!({"lev":100,"activity":120,"gold":gold,"red_gold":red_gold}),
            ),
            holiday: vec![holiday(codec, 1, 10350, &[(991001, 10)])],
        }
    }

    fn set_page(&mut self, codec: &Codec, page: usize, items: Vec<Value>) {
        let sequence = self.pages[page][0].sequence;
        self.pages[page] = vec![packet(
            codec,
            sequence,
            10500 + page as u16,
            json!({"volume":999,"open_times":0,"item_list":items}),
        )];
    }

    fn parse(&self, codec: &Codec) -> Result<ResourceSnapshot> {
        let pages: Vec<_> = self
            .pages
            .iter()
            .enumerate()
            .map(|(index, packets)| BagPageInput {
                command: 10500 + index as u16,
                batch: batch(packets),
            })
            .collect();
        let cursor = self
            .pages
            .iter()
            .flat_map(|page| page.iter())
            .chain(std::iter::once(&self.assets))
            .chain(self.holiday.iter())
            .map(|packet| packet.sequence)
            .max()
            .unwrap();
        ResourceSnapshot::parse(
            codec,
            ResourceInput {
                session_nonce: self.nonce,
                resource_cursor: cursor,
                inventory_epoch_before: self.epoch,
                inventory_epoch_after: self.epoch,
                pages: &pages,
                assets: &self.assets,
                holiday_history: batch(&self.holiday),
            },
        )
    }
}

fn batch(packets: &[Packet]) -> PacketBatch<'_> {
    PacketBatch {
        first_sequence: packets.first().map_or(0, |p| p.sequence),
        last_sequence: packets.last().map_or(0, |p| p.sequence),
        expected_packets: packets.len(),
        buffered_bytes: 0,
        packets,
    }
}

fn earned(expected: &[(u32, u64)]) -> ExpectedDelivery {
    ExpectedDelivery::from_tiers(
        asset_fields(),
        &[TierExpectation {
            reward_id: 1,
            junior_owned: false,
            senior_owned: true,
            junior_claimed: false,
            senior_claimed: false,
            junior_items: &[],
            senior_items: expected,
        }],
    )
    .unwrap()
}

#[test]
fn four_pages_multipart_merge_all_bids_and_page_scoped_instance_ids() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let mut fixture = Fixture::new(&codec, nonce, 10, 2, 5000, 100);
    // Space sequences for multipart packets while preserving page-query order.
    for (index, page) in fixture.pages.iter_mut().enumerate() {
        page[0].sequence = 11 + 10 * index as u64;
    }
    fixture.set_page(&codec, 0, vec![row(1, 72005, 10)]);
    fixture.pages[0].push(packet(
        &codec,
        12,
        10504,
        json!({"item_list":[row(1,72005,10),row(2,216001,15),row(3,72005,3)]}),
    ));
    fixture.set_page(&codec, 1, vec![row(1, 72005, 7)]);
    fixture.pages[1].push(packet(
        &codec,
        22,
        10505,
        json!({"item_list":[row(2,40101,2)]}),
    ));
    fixture.set_page(&codec, 2, vec![row(1, 10004, 4)]);
    fixture.set_page(&codec, 3, vec![row(1, 72005, 9)]);
    let snapshot = fixture.parse(&codec).unwrap();
    assert_eq!(snapshot.pages().len(), 4);
    assert_eq!(snapshot.bag_totals()[&72005], 29);
    assert_eq!(snapshot.bag_totals()[&216001], 15);
    assert_eq!(snapshot.bag_totals()[&40101], 2);
    assert_eq!(snapshot.bag_totals()[&10004], 4);
    assert_eq!(snapshot.pages()[0].instances().len(), 3);
    assert_eq!(snapshot.pages()[0].packet_count(), 2);
    assert_eq!(snapshot.pages()[1].packet_count(), 2);
    assert_eq!(snapshot.pages()[0].capacity(), 999);
    assert_eq!(snapshot.pages()[0].open_times(), 0);
    assert_eq!(snapshot.pages()[3].command(), 10503);
    assert_eq!(snapshot.pages()[3].last_sequence(), 41);
}

#[test]
fn duplicate_instances_conflicts_duplicate_bases_and_prebase_supplements_refuse() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for fault in [
        "samePacket",
        "conflict",
        "baseAgain",
        "supplementFirst",
        "zeroId",
    ] {
        let mut fixture = Fixture::new(&codec, SessionNonce::generate(), 20, 2, 10, 5);
        // Later base pages must remain after the second first-page packet.
        for (index, page) in fixture.pages.iter_mut().enumerate() {
            page[0].sequence = 21 + 10 * index as u64;
        }
        fixture.set_page(&codec, 0, vec![row(1, 72005, 10)]);
        match fault {
            "samePacket" => fixture.set_page(&codec, 0, vec![row(1, 72005, 10), row(1, 72005, 10)]),
            "zeroId" => fixture.set_page(&codec, 0, vec![row(0, 72005, 10)]),
            "baseAgain" => {
                fixture.pages[0].push(packet(&codec, 22, 10500, json!({"item_list":[]})))
            }
            "supplementFirst" => fixture.pages[0].insert(
                0,
                packet(&codec, 20, 10504, json!({"item_list":[row(2,72005,1)]})),
            ),
            _ => fixture.pages[0].push(packet(
                &codec,
                22,
                10504,
                json!({"item_list":[row(1,72005,9)]}),
            )),
        }
        assert!(fixture.parse(&codec).is_err(), "{fault}");
    }
}

#[test]
fn missing_page_foreign_frame_and_non_native_body_data_tail_are_not_empty_success() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for fault in [
        "missingPage",
        "foreign",
        "tail",
        "body",
        "data",
        "unknownPageField",
        "unknownItemField",
    ] {
        let mut fixture = Fixture::new(&codec, SessionNonce::generate(), 20, 2, 10, 5);
        match fault {
            "missingPage" => {
                fixture.pages.pop();
            }
            "foreign" => fixture.pages[0][0] = packet(&codec, 21, 1199, json!({"time":1})),
            "tail" => fixture.pages[0][0].tail = vec![1].into(),
            "body" => fixture.pages[0][0].body = vec![0].into(),
            "data" => fixture.pages[0][0].data.as_mut().unwrap()["volume"] = json!(1),
            "unknownPageField" => {
                fixture.pages[0][0].data.as_mut().unwrap()["unknown"] = json!(0);
            }
            _ => {
                fixture.set_page(&codec, 0, vec![row(1, 72005, 1)]);
                fixture.pages[0][0].data.as_mut().unwrap()["item_list"][0]["unknown"] = json!(0);
            }
        }
        assert!(fixture.parse(&codec).is_err(), "{fault}");
    }
}

#[test]
fn declared_packet_boundaries_count_partial_bytes_and_inventory_epoch_are_bound() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let fixture = Fixture::new(&codec, SessionNonce::generate(), 20, 2, 10, 5);
    for fault in [
        "first", "last", "count", "partial", "cursor", "epoch", "order",
    ] {
        let mut pages: Vec<_> = fixture
            .pages
            .iter()
            .enumerate()
            .map(|(index, packets)| BagPageInput {
                command: 10500 + index as u16,
                batch: batch(packets),
            })
            .collect();
        let mut cursor = 24;
        let mut end_epoch = 0;
        match fault {
            "first" => pages[0].batch.first_sequence += 1,
            "last" => pages[0].batch.last_sequence += 1,
            "count" => pages[0].batch.expected_packets += 1,
            "partial" => pages[0].batch.buffered_bytes = 1,
            "cursor" => cursor += 1,
            "epoch" => end_epoch = 1,
            _ => pages.swap(0, 1),
        }
        assert!(
            ResourceSnapshot::parse(
                &codec,
                ResourceInput {
                    session_nonce: fixture.nonce,
                    resource_cursor: cursor,
                    inventory_epoch_before: 0,
                    inventory_epoch_after: end_epoch,
                    pages: &pages,
                    assets: &fixture.assets,
                    holiday_history: batch(&fixture.holiday),
                }
            )
            .is_err(),
            "{fault}"
        );
    }
}

#[test]
fn holiday_full_then_absolute_updates_require_unique_positive_ids_and_valid_packets() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut good = Fixture::new(&codec, SessionNonce::generate(), 20, 2, 10, 5);
    good.holiday
        .push(holiday(&codec, 3, 10351, &[(991001, 20), (991002, 7)]));
    let snapshot = good.parse(&codec).unwrap();
    assert_eq!(snapshot.holiday_balances()[&991001], 20);
    assert_eq!(snapshot.holiday_balances()[&991002], 7);
    for fault in [
        "missing",
        "updateFirst",
        "duplicateId",
        "zeroId",
        "foreign",
        "tail",
        "body",
    ] {
        let mut fixture = Fixture::new(&codec, SessionNonce::generate(), 20, 2, 10, 5);
        match fault {
            "missing" => fixture.holiday.clear(),
            "updateFirst" => fixture.holiday[0] = holiday(&codec, 1, 10351, &[(991001, 1)]),
            "duplicateId" => {
                fixture.holiday[0] = holiday(&codec, 1, 10350, &[(991001, 1), (991001, 2)]);
            }
            "zeroId" => fixture.holiday[0] = holiday(&codec, 1, 10350, &[(0, 1)]),
            "foreign" => fixture.holiday[0] = packet(&codec, 1, 1199, json!({"time":1})),
            "tail" => fixture.holiday[0].tail = vec![0].into(),
            _ => fixture.holiday[0].body = vec![0].into(),
        }
        assert!(fixture.parse(&codec).is_err(), "{fault}");
    }
}

#[test]
fn full_assets_native_widths_all_fields_and_unknowns_are_checked() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let fixture = Fixture::new(&codec, SessionNonce::generate(), 20, 2, u32::MAX, u32::MAX);
    let snapshot = fixture.parse(&codec).unwrap();
    assert_eq!(snapshot.assets().total_diamonds().unwrap(), 8589934590);
    assert_eq!(snapshot.assets().amount("hero_exp").unwrap(), 0);
    assert!(snapshot.assets().amount("partner_exp").is_err());
    for fault in [
        "missing",
        "unknown",
        "width",
        "bool",
        "tail",
        "truncated",
        "wrongCommand",
    ] {
        let mut bad = Fixture::new(&codec, fixture.nonce, 20, 2, 10, 5);
        match fault {
            "missing" => {
                bad.assets
                    .data
                    .as_mut()
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove("hero_exp");
            }
            "unknown" => bad.assets.data.as_mut().unwrap()["unknown"] = json!(0),
            "width" => bad.assets.data.as_mut().unwrap()["lev"] = json!(65536),
            "bool" => bad.assets.data.as_mut().unwrap()["gold"] = json!(true),
            "tail" => bad.assets.tail = vec![0].into(),
            "truncated" => bad.assets.body = vec![0].into(),
            _ => bad.assets.command = 10305,
        }
        assert!(bad.parse(&codec).is_err(), "{fault}");
    }
}

#[test]
fn activation_exact_combined_debit_accepts_any_gold_red_allocation() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 1000, 100)
        .parse(&codec)
        .unwrap();
    for (gold, red) in [(900, 100), (1000, 0), (950, 50), (100, 900), (0, 1000)] {
        let after = Fixture::new(&codec, nonce, 30, 22, gold, red)
            .parse(&codec)
            .unwrap();
        let observed = observe_activation_debit(&before, &after, 20, 100).unwrap();
        assert_eq!(observed.cost(), 100);
        assert_eq!(observed.before_total(), 1100);
        assert_eq!(observed.after_total(), 1000);
        assert_eq!(observed.assets_cursor(), 22);
    }
    for (gold, red, cost) in [
        (1000, 100, 100),
        (899, 100, 100),
        (1000, 0, 0),
        (900, 100, 101),
    ] {
        let after = Fixture::new(&codec, nonce, 30, 22, gold, red)
            .parse(&codec)
            .unwrap();
        assert!(observe_activation_debit(&before, &after, 20, cost).is_err());
    }
}

#[test]
fn activation_requires_a_fresh_post_wire_full_asset_observation_and_same_history() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 1000, 100)
        .parse(&codec)
        .unwrap();
    for fault in [
        "oldAssets",
        "atWire",
        "foreignSession",
        "holidayRewrite",
        "wireShift",
    ] {
        let mut fixture = Fixture::new(&codec, nonce, 30, 22, 1000, 0);
        let mut wire = 20;
        match fault {
            "oldAssets" => fixture.assets.sequence = 2,
            "atWire" => fixture.assets.sequence = 20,
            "foreignSession" => fixture.nonce = SessionNonce::generate(),
            "holidayRewrite" => fixture.holiday[0] = holiday(&codec, 1, 10350, &[(991001, 20)]),
            _ => wire = 32,
        }
        let after = fixture.parse(&codec).unwrap();
        assert!(
            observe_activation_debit(&before, &after, wire, 100).is_err(),
            "{fault}"
        );
    }
}

#[test]
fn reward_mapping_uses_full_original_asset_fields_and_does_not_fallback_to_bag() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let mut final_fixture = Fixture::new(&codec, nonce, 30, 22, 5000, 100);
    final_fixture.assets = packet(
        &codec,
        22,
        10302,
        json!({"lev":100,"activity":120,"gold":5000,"red_gold":100,"hero_exp":50}),
    );
    final_fixture.set_page(&codec, 0, vec![row(1, 10001, 100), row(2, 6, 999)]);
    final_fixture
        .holiday
        .push(holiday(&codec, 23, 10351, &[(991001, 20)]));
    let after = final_fixture.parse(&codec).unwrap();
    observe_final_delivery(
        &before,
        &after,
        20,
        None,
        &earned(&[(22, 50), (10001, 100), (991001, 10)]),
    )
    .unwrap();
    assert!(matches!(
        observe_final_delivery(&before, &after, 20, None, &earned(&[(6, 1)])),
        Err(ResourceObservationError::UnknownAsset(field)) if field == "partner_exp"
    ));
    let mut partial =
        serde_json::from_str::<Value>(include_str!("../../../data/asset-labels.json")).unwrap();
    partial.as_object_mut().unwrap().remove("22");
    assert!(AssetFields::from_config(&partial).is_err());
    assert!(AssetFields::from_config(&json!({"3":"gold"})).is_err());
    assert!(AssetFields::from_config(&json!({"03":"gold"})).is_err());
}

#[test]
fn item_only_owned_delivery_can_retain_assets_but_not_ignore_missing_items() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before_fixture = Fixture::new(&codec, nonce, 10, 2, 5000, 100);
    let before = before_fixture.parse(&codec).unwrap();
    let expected = earned(&[(27914, 50), (72004, 20)]);
    let mut after_fixture = Fixture::new(&codec, nonce, 30, 2, 5000, 100);
    after_fixture.set_page(&codec, 0, vec![row(1, 27914, 50), row(2, 72004, 20)]);
    let after = after_fixture.parse(&codec).unwrap();
    let observed = observe_final_delivery(&before, &after, 20, None, &expected).unwrap();
    assert_eq!(observed.minimum_total_diamonds(), 5100);
    assert_eq!(observed.expected_items()[&27914], 50);
    assert!(observed.missing_tracks()[&1].senior());
    assert!(!observed.missing_tracks()[&1].junior());
    after_fixture.set_page(&codec, 0, vec![row(1, 27914, 50), row(2, 72004, 19)]);
    assert!(matches!(
        observe_final_delivery(
            &before,
            &after_fixture.parse(&codec).unwrap(),
            20,
            None,
            &expected
        ),
        Err(ResourceObservationError::MissingDelivery(72004))
    ));
}

#[test]
fn unrelated_bag_and_holiday_decreases_block_even_when_all_expected_items_arrive() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let mut before_fixture = Fixture::new(&codec, nonce, 10, 2, 5000, 100);
    before_fixture.set_page(&codec, 0, vec![row(1, 10004, 3)]);
    let before = before_fixture.parse(&codec).unwrap();
    for fault in ["bag", "holiday"] {
        let mut after_fixture = Fixture::new(&codec, nonce, 30, 2, 5000, 100);
        after_fixture.set_page(
            &codec,
            0,
            vec![
                row(1, 10004, if fault == "bag" { 2 } else { 3 }),
                row(2, 72005, 15),
            ],
        );
        if fault == "holiday" {
            after_fixture
                .holiday
                .push(holiday(&codec, 23, 10351, &[(991001, 9)]));
        }
        let after = after_fixture.parse(&codec).unwrap();
        assert_eq!(
            observe_final_delivery(&before, &after, 20, None, &earned(&[(72005, 15)])),
            Err(ResourceObservationError::UnrelatedReduction)
        );
    }
}

#[test]
fn both_tracks_sum_only_currently_owned_missing_rewards_once() {
    let junior = [(3, 100), (10001, 100)];
    let senior = [(27914, 50), (72004, 20)];
    let both = ExpectedDelivery::from_tiers(
        asset_fields(),
        &[TierExpectation {
            reward_id: 1,
            junior_owned: true,
            senior_owned: true,
            junior_claimed: false,
            senior_claimed: false,
            junior_items: &junior,
            senior_items: &senior,
        }],
    )
    .unwrap();
    assert_eq!(both.diamond_return(), 100);
    assert_eq!(both.expected_items().len(), 4);
    let senior_after_junior = ExpectedDelivery::from_tiers(
        asset_fields(),
        &[TierExpectation {
            reward_id: 1,
            junior_owned: true,
            senior_owned: true,
            junior_claimed: true,
            senior_claimed: false,
            junior_items: &junior,
            senior_items: &senior,
        }],
    )
    .unwrap();
    assert_eq!(senior_after_junior.diamond_return(), 0);
    assert!(!senior_after_junior.expected_items().contains_key(&10001));
    assert_eq!(senior_after_junior.expected_items()[&27914], 50);
    assert!(!senior_after_junior.missing_tracks()[&1].junior());
}

#[test]
fn activation_then_both_tracks_require_refund_and_every_nondiamond_delivery() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let debited = Fixture::new(&codec, nonce, 30, 22, 5000, 0)
        .parse(&codec)
        .unwrap();
    let debit = observe_activation_debit(&before, &debited, 20, 100).unwrap();
    let expected = ExpectedDelivery::from_tiers(
        asset_fields(),
        &[TierExpectation {
            reward_id: 1,
            junior_owned: true,
            senior_owned: true,
            junior_claimed: false,
            senior_claimed: false,
            junior_items: &[(3, 100), (10001, 100)],
            senior_items: &[(27914, 50)],
        }],
    )
    .unwrap();
    for (refund, junior, senior, accepted) in [
        (100, 100, 50, true),
        (99, 100, 50, false),
        (100, 99, 50, false),
        (100, 100, 49, false),
    ] {
        let mut after_fixture = Fixture::new(&codec, nonce, 60, 55, 5000 + refund, 0);
        after_fixture.set_page(
            &codec,
            0,
            vec![row(1, 10001, junior), row(2, 27914, senior)],
        );
        let after = after_fixture.parse(&codec).unwrap();
        assert_eq!(
            observe_final_delivery(&before, &after, 50, Some(&debit), &expected).is_ok(),
            accepted
        );
    }
    let foreign_baseline = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let mut delivered = Fixture::new(&codec, nonce, 60, 55, 5100, 0);
    delivered.set_page(&codec, 0, vec![row(1, 10001, 100), row(2, 27914, 50)]);
    assert!(observe_final_delivery(
        &foreign_baseline,
        &delivered.parse(&codec).unwrap(),
        50,
        Some(&debit),
        &expected,
    )
    .is_err());
}

#[test]
fn activation_then_delivery_rejects_debit_inventory_epoch_regression() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let mut debited_fixture = Fixture::new(&codec, nonce, 30, 22, 5000, 0);
    debited_fixture.epoch = 1;
    let debited = debited_fixture.parse(&codec).unwrap();
    let debit = observe_activation_debit(&before, &debited, 20, 100).unwrap();
    let mut after_fixture = Fixture::new(&codec, nonce, 60, 55, 5000, 0);
    after_fixture.set_page(&codec, 0, vec![row(1, 72005, 15)]);
    let after = after_fixture.parse(&codec).unwrap();
    assert_eq!(
        observe_final_delivery(&before, &after, 50, Some(&debit), &earned(&[(72005, 15)])),
        Err(ResourceObservationError::ForeignObservation)
    );
}

#[test]
fn activation_then_delivery_rejects_changed_full_assets_at_the_debit_sequence() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let debited = Fixture::new(&codec, nonce, 30, 22, 5000, 0)
        .parse(&codec)
        .unwrap();
    let debit = observe_activation_debit(&before, &debited, 20, 100).unwrap();
    for fault in ["diamonds", "otherAsset"] {
        let mut after_fixture = Fixture::new(&codec, nonce, 60, 22, 5000, 0);
        after_fixture.assets = packet(
            &codec,
            22,
            10302,
            json!({
                "lev":100,
                "activity":120,
                "gold":if fault == "diamonds" { 5001 } else { 5000 },
                "red_gold":0,
                "hero_exp":if fault == "otherAsset" { 1 } else { 0 },
            }),
        );
        after_fixture.set_page(&codec, 0, vec![row(1, 72005, 15)]);
        let after = after_fixture.parse(&codec).unwrap();
        assert_eq!(
            observe_final_delivery(&before, &after, 50, Some(&debit), &earned(&[(72005, 15)])),
            Err(ResourceObservationError::ForeignObservation),
            "{fault}"
        );
    }
}

#[test]
fn activation_then_delivery_rejects_lost_debit_holiday_history_suffix() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let mut debited_fixture = Fixture::new(&codec, nonce, 30, 22, 5000, 0);
    debited_fixture
        .holiday
        .push(holiday(&codec, 23, 10351, &[(991001, 20), (991002, 7)]));
    let debited = debited_fixture.parse(&codec).unwrap();
    let debit = observe_activation_debit(&before, &debited, 20, 100).unwrap();
    let mut after_fixture = Fixture::new(&codec, nonce, 60, 55, 5000, 0);
    after_fixture.set_page(&codec, 0, vec![row(1, 72005, 15)]);
    let after = after_fixture.parse(&codec).unwrap();
    assert_eq!(
        observe_final_delivery(&before, &after, 50, Some(&debit), &earned(&[(72005, 15)])),
        Err(ResourceObservationError::ForeignObservation)
    );
}

#[test]
fn activation_then_delivery_rejects_rewritten_debit_holiday_history_suffix() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let mut debited_fixture = Fixture::new(&codec, nonce, 30, 22, 5000, 0);
    debited_fixture
        .holiday
        .push(holiday(&codec, 23, 10351, &[(991001, 20), (991002, 7)]));
    let debited = debited_fixture.parse(&codec).unwrap();
    let debit = observe_activation_debit(&before, &debited, 20, 100).unwrap();
    let mut after_fixture = Fixture::new(&codec, nonce, 60, 55, 5000, 0);
    after_fixture
        .holiday
        .push(holiday(&codec, 23, 10351, &[(991001, 21), (991002, 7)]));
    after_fixture.set_page(&codec, 0, vec![row(1, 72005, 15)]);
    let after = after_fixture.parse(&codec).unwrap();
    assert_eq!(
        observe_final_delivery(&before, &after, 50, Some(&debit), &earned(&[(72005, 15)])),
        Err(ResourceObservationError::ForeignObservation)
    );
}

#[test]
fn activation_then_item_only_delivery_retains_exact_debit_assets_and_history() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let mut debited_fixture = Fixture::new(&codec, nonce, 30, 22, 5000, 0);
    debited_fixture.epoch = 1;
    debited_fixture
        .holiday
        .push(holiday(&codec, 23, 10351, &[(991001, 20), (991002, 7)]));
    let debited = debited_fixture.parse(&codec).unwrap();
    let debit = observe_activation_debit(&before, &debited, 20, 100).unwrap();
    let reparsed_debit =
        observe_activation_debit(&before, &debited_fixture.parse(&codec).unwrap(), 20, 100)
            .unwrap();
    assert_eq!(debit, reparsed_debit);
    let mut after_fixture = Fixture::new(&codec, nonce, 60, 22, 5000, 0);
    after_fixture.epoch = 1;
    after_fixture.assets = debited_fixture.assets.clone();
    after_fixture.holiday = debited_fixture.holiday.clone();
    after_fixture.set_page(&codec, 0, vec![row(1, 72005, 15)]);
    let after = after_fixture.parse(&codec).unwrap();
    let observed =
        observe_final_delivery(&before, &after, 50, Some(&debit), &earned(&[(72005, 15)])).unwrap();
    assert_eq!(observed.minimum_total_diamonds(), 5000);
    assert_eq!(observed.expected_items()[&72005], 15);
    assert_eq!(after.assets_cursor(), debited.assets_cursor());
    assert_eq!(after.assets(), debited.assets());
    assert_eq!(after.holiday_history, debited.holiday_history);
    assert_eq!(after.holiday_balances(), debited.holiday_balances());
}

#[test]
fn retained_assets_and_shifted_page_windows_cannot_prove_currency_delivery() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    let after = Fixture::new(&codec, nonce, 30, 2, 5000, 100)
        .parse(&codec)
        .unwrap();
    assert!(observe_final_delivery(&before, &after, 20, None, &earned(&[(3, 100)])).is_err());
    assert!(observe_final_delivery(&before, &after, 32, None, &earned(&[(72005, 1)])).is_err());
    let mut fields =
        serde_json::from_str::<Value>(include_str!("../../../data/asset-labels.json")).unwrap();
    fields["22"] = json!("gold");
    assert!(AssetFields::from_config(&fields).is_err());
}

#[test]
fn arithmetic_and_invalid_track_selection_never_wrap_or_invent_free_rewards() {
    for fault in [
        "duplicateTier",
        "lockedClaimed",
        "noMissing",
        "zeroBid",
        "zeroAmount",
        "overflow",
    ] {
        let items = match fault {
            "zeroBid" => vec![(0, 1)],
            "zeroAmount" => vec![(72005, 0)],
            "overflow" => vec![(72005, u64::MAX), (72005, 1)],
            _ => vec![(72005, 15)],
        };
        let tier = || TierExpectation {
            reward_id: 1,
            junior_owned: fault != "lockedClaimed",
            senior_owned: false,
            junior_claimed: fault == "lockedClaimed" || fault == "noMissing",
            senior_claimed: false,
            junior_items: &items,
            senior_items: &[],
        };
        let tiers = if fault == "duplicateTier" {
            vec![tier(), tier()]
        } else {
            vec![tier()]
        };
        assert!(
            ExpectedDelivery::from_tiers(asset_fields(), &tiers).is_err(),
            "{fault}"
        );
    }
    let mut totals = BTreeMap::from([(72005, u64::MAX)]);
    assert_eq!(
        add_amount(&mut totals, 72005, 1),
        Err(ResourceObservationError::Overflow)
    );
    assert_eq!(totals[&72005], u64::MAX);
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = SessionNonce::generate();
    let before = Fixture::new(&codec, nonce, 10, 2, 1, 0)
        .parse(&codec)
        .unwrap();
    let after = Fixture::new(&codec, nonce, 30, 22, 1, 0)
        .parse(&codec)
        .unwrap();
    assert_eq!(
        observe_final_delivery(&before, &after, 20, None, &earned(&[(3, u64::MAX)])),
        Err(ResourceObservationError::Overflow)
    );
}
