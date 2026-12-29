use super::*;
use crate::assets::{CoinTracker, WalletTracker};

const NOW: u32 = 1_793_621_877;

fn item(id: u32, base_id: u32, quantity: u32) -> Value {
    json!({
        "id":id,"base_id":base_id,"bind":1,"quantity":quantity,"pos":7,
        "expire_type":0,"expire_time":0,
        "main_attr":[{"attr_id":3,"attr_val":8}],"enchant":11,
        "attr":[{"attr_id":4,"attr_val":9}],"extra_attr":[{"attr_id":5,"attr_val":10}],
        "score":12,"all_score":13,"extra":[{"extra_k":14,"extra_v":15}],
        "gemstones":[{"lev":2}],"holy_eqm_attr":[{"pos":1,"attr_id":16,"attr_val":17}]
    })
}

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body = crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
        .unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

fn quest() -> Value {
    json!({"quest_list":[{
        "id":90024,"finish":0,"accept_time":NOW,
        "progress":[{
            "id":1,"finish":0,"target":0,"target_val":1,"value":0,"ext_data":[]
        }]
    }]})
}

struct Fixture {
    codec: Codec,
    tracker: EquipmentTracker,
    coins: CoinTracker,
    wallet: WalletTracker,
    sequence: u64,
}

impl Fixture {
    fn fresh() -> Self {
        let nonce = SessionNonce::generate();
        let mut value = Self {
            codec: Codec::new(crate::PROTOCOL).unwrap(),
            tracker: EquipmentTracker::new(nonce),
            coins: CoinTracker::new(nonce),
            wallet: WalletTracker::new(nonce),
            sequence: 0,
        };
        value.push(10301, json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
        value.push(1199, json!({"time":NOW}));
        value.tracker.operation = Some(Operation {
            id: Uuid::new_v4(),
            start: value.sequence,
            roots: Rules::bundled().unwrap().roots,
            collector: None,
            bag: None,
            prefix: Vec::new(),
            pending: None,
            frozen: false,
            disposition: Disposition::Observed,
        });
        value.push(10400, quest());
        value
    }

    fn push_packet(&mut self, packet: Packet) {
        let at = Instant::now();
        self.sequence = packet.sequence;
        self.tracker.remember(&self.codec, &packet, at);
        self.coins.remember(&self.codec, &packet, at);
        match packet.command {
            10302 => self.wallet.full(packet.sequence, packet.data.as_ref(), at),
            10305 => self.wallet.apply(packet.sequence, packet.data.as_ref(), at),
            _ => {}
        }
    }

    fn push(&mut self, command: u16, value: Value) {
        self.push_packet(packet(&self.codec, self.sequence + 1, command, value));
    }

    fn bag(&mut self, rows: Vec<Value>, supplement: Option<Vec<Value>>) {
        self.tracker.begin_bag(0).unwrap();
        self.push(10501, json!({"volume":200,"open_times":2,"item_list":rows}));
        if let Some(rows) = supplement {
            self.push(10505, json!({"item_list":rows}));
        }
        self.push(10302, json!({"lev":80,"coin":50000,"gold":100,"red_gold":7}));
        self.push(1199, json!({"time":NOW}));
        self.tracker.freeze_bag(0).unwrap();
    }

    fn preview(&mut self, root: u32, status: u8, capacity: u16, coin: u32) {
        self.tracker.issue_ticket(root).unwrap();
        self.push(11079, json!({
            "type":status,"coin":coin,"list":[{"bid":root,"num":capacity}]
        }));
    }

    fn snapshot(&self) -> Result<NativeSnapshot, NativeError> {
        self.tracker.snapshot(self.coins.snapshot(), self.wallet.snapshot())
    }
}

#[test]
fn equipment_native_full_schema_material_metadata_and_quiet_refusal() {
    let first = item(17, 40101, 1);
    let second = item(18, 40101, 2);
    let mut fixture = Fixture::fresh();
    fixture.bag(vec![first.clone()], Some(vec![second.clone()]));
    fixture.preview(40102, 0, 1, 1056);
    fixture.tracker.finish(Disposition::Observed).unwrap();
    let observation = fixture.snapshot().unwrap();
    assert_eq!(observation.validate_wallet(&fixture.codec), Ok(50000));
    let bag = observation.bag.as_ref().unwrap();
    assert_eq!(bag.completeness(), EquipmentCompleteness::QuietWindowOnly);
    assert!(bag.require_complete().is_err());
    let evidence = observation.evidence(None);
    assert_eq!(evidence["selectedRoot"], 40102);
    assert_eq!(evidence["materialWitness"]["observedUnits"], 3);
    assert_eq!(evidence["materialWitness"]["observedSufficient"], true);
    assert_eq!(evidence["materialWitness"]["instances"][0]["native"], first);
    assert_eq!(evidence["materialWitness"]["instances"][1]["native"], second);
    assert_eq!(evidence["materialWitness"]["instances"][0]["storage"], 3);
    assert_eq!(evidence["materialWitness"]["sourcePackets"].as_array().unwrap().len(), 2);
    assert!(evidence["materialWitness"]["sourcePackets"][0]["bodySha256"]
        .as_str().unwrap().len() == 64);
}

#[test]
fn equipment_native_root_prefix_empty_bag_preserves_earlier_ready_root() {
    for rows in [vec![], vec![item(9, 40201, 99)], vec![item(10, 40101, 2)]] {
        let mut fixture = Fixture::fresh();
        fixture.bag(rows, None);
        assert_eq!(fixture.tracker.next_root(), Ok(Some(40102)));
        fixture.preview(40102, 0, 1, 1056);
        assert_eq!(fixture.tracker.next_root(), Ok(None));
        assert_eq!(fixture.tracker.issue_ticket(40202), Err(NativeError::Preview));
        fixture.tracker.finish(Disposition::Observed).unwrap();
        let evidence = fixture.snapshot().unwrap().evidence(None);
        assert_eq!(evidence["selectedRoot"], 40102);
        assert_eq!(evidence["materialWitness"]["observedSufficient"], false);
        assert_eq!(evidence["orderedRoots"].as_array().unwrap().len(), 1);
        assert_eq!(evidence["materialWitness"]["allocationAuthority"], false);
    }
}

#[test]
fn equipment_native_nonready_status_graph_and_batch_cost_are_native() {
    let mut fixture = Fixture::fresh();
    fixture.bag(vec![], None);
    for (root, status) in [(40102, 1), (40202, 2), (40302, 3), (40402, 0)] {
        fixture.preview(root, status, 0, 0);
    }
    fixture.tracker.finish(Disposition::Observed).unwrap();
    let evidence = fixture.snapshot().unwrap().evidence(None);
    assert!(evidence["selectedRoot"].is_null());
    assert_eq!(
        evidence["orderedRoots"].as_array().unwrap().iter()
            .map(|reply| reply["nativeType"].as_u64().unwrap()).collect::<Vec<_>>(),
        vec![1, 2, 3, 0]
    );
    let mut batch = Fixture::fresh();
    batch.bag(vec![item(1, 40101, 3)], None);
    batch.preview(40102, 0, 100, 105600);
    let evidence = batch.snapshot().unwrap().evidence(None);
    assert_eq!(evidence["orderedRoots"][0]["batchCoin"], 105600);
    assert_eq!(evidence["orderedRoots"][0]["configuredSingleCoin"], 1056);
    assert_eq!(evidence["orderedRoots"][0]["num"], 1);
    for response in [
        json!({"type":4,"coin":0,"list":[]}),
        json!({"type":0,"coin":1057,"list":[{"bid":40102,"num":1}]}),
        json!({"type":0,"coin":0,"list":[{"bid":999999,"num":1}]}),
        json!({"type":0,"coin":0,"list":[{"bid":40102,"num":1},{"bid":40102,"num":1}]}),
        json!({"type":0,"coin":0,"list":[{"bid":40202,"num":1}]}),
    ] {
        let mut invalid = Fixture::fresh();
        invalid.bag(vec![], None);
        invalid.tracker.issue_ticket(40102).unwrap();
        invalid.push(11079, response);
        assert_eq!(invalid.tracker.check(), Err(NativeError::Preview));
    }
}

#[test]
fn equipment_native_no_clock_empty_supplement_or_volume_proves_completeness() {
    let mut fixture = Fixture::fresh();
    fixture.bag(vec![item(1, 40101, 3), item(2, 40102, 1)], Some(vec![]));
    fixture.preview(40102, 0, 1, 1056);
    let observation = fixture.snapshot().unwrap();
    let bag = observation.bag.as_ref().unwrap();
    assert_eq!(bag.header().volume(), 200);
    assert_eq!(bag.packets().last().unwrap().command(), 10505);
    assert!(bag.require_complete().is_err());
    let request = bag.end_cursor() + 1;
    let mut after = EquipmentCollection::begin(bag.nonce(), request, bag.epoch());
    after.push(&fixture.codec, &packet(
        &fixture.codec, request + 1, 10501,
        json!({"volume":200,"open_times":2,"item_list":[item(1,40101,0),item(2,40102,2)]}),
    )).unwrap();
    let after = after.finish(request + 1, bag.epoch(), true, Instant::now()).unwrap();
    let delta = crate::economic_resources::observe_equipment_delta(
        bag, &after, 40101, 40102, 3, 1,
    ).unwrap();
    assert!(delta.require_complete().is_err());
    let evidence = observation.evidence(None);
    assert_eq!(evidence["inventoryCompleteness"], "QuietWindowOnly");
    assert_eq!(evidence["equipment"]["complete"], false);
    assert_eq!(evidence["confirmedItems"], 0);
    assert_eq!(evidence["allocationAuthority"], false);
}

#[test]
fn equipment_native_supplements_before_prefix_and_late_item_changes_invalidate() {
    let mut created = item(2, 40101, 1);
    created["storage"] = json!(3);
    let mut updated = item(1, 40101, 2);
    updated["storage"] = json!(3);
    for (command, value) in [
        (10505, json!({"item_list":[item(2, 40101, 1)]})),
        (10510, json!({"item_list":[created]})),
        (10511, json!({"item_list":[{"storage":3,"id":1,"pos":7}]})),
        (10512, json!({"item_list":[updated]})),
    ] {
        let mut fixture = Fixture::fresh();
        fixture.bag(vec![item(1, 40101, 1)], Some(vec![item(2, 40101, 2)]));
        fixture.preview(40102, 0, 1, 1056);
        let observation = fixture.snapshot().unwrap();
        fixture.push(command, value);
        assert!(!observation.is_current());
        assert!(fixture.tracker.check().is_err());
        assert!(fixture.snapshot().is_err());
    }
}

#[test]
fn equipment_native_gaps_duplicates_raw_conflicts_expiry_and_limits_refuse() {
    for fault in ["gap", "duplicate-base", "conflict", "repeat-supplement", "raw"] {
        let mut fixture = Fixture::fresh();
        fixture.tracker.begin_bag(0).unwrap();
        fixture.push(10501, json!({"volume":100,"open_times":0,"item_list":[item(1,40101,3)]}));
        match fault {
            "gap" => {
                let packet = packet(&fixture.codec, fixture.sequence + 2, 12741, json!({"msg":""}));
                fixture.push_packet(packet);
            }
            "duplicate-base" => fixture.push(10501, json!({"volume":100,"open_times":0,"item_list":[]})),
            "conflict" => fixture.push(10505, json!({"item_list":[item(1,40101,4)]})),
            "repeat-supplement" => {
                fixture.push(10505, json!({"item_list":[]}));
                fixture.push(10505, json!({"item_list":[]}));
            }
            _ => {
                let mut packet = packet(&fixture.codec, fixture.sequence + 1, 10505, json!({"item_list":[]}));
                packet.data = Some(json!({"item_list":[item(99,40101,3)]}));
                fixture.push_packet(packet);
            }
        }
        assert!(fixture.tracker.check().is_err(), "{fault}");
        assert!(fixture.snapshot().is_err(), "{fault}");
    }
    let mut expired = Fixture::fresh();
    let mut row = item(1, 40101, 3);
    row["expire_time"] = json!(NOW + 3600);
    expired.bag(vec![row], None);
    expired.preview(40102, 0, 1, 1056);
    assert!(matches!(expired.snapshot(), Err(NativeError::Inventory)));
    for fault in ["history", "bytes"] {
        let mut fixture = Fixture::fresh();
        fixture.bag(vec![item(1, 40101, 3)], None);
        fixture.preview(40102, 0, 1, 1056);
        let observation = fixture.snapshot().unwrap();
        if fault == "history" {
            for _ in 0..=HISTORY_LIMIT {
                fixture.push(12741, json!({"msg":""}));
            }
        } else {
            fixture.push_packet(Packet {
                sequence:fixture.sequence+1, command:12741,
                body:vec![0;HISTORY_BYTES+1].into(),data:None,tail:Vec::<u8>::new().into(),
            });
        }
        assert!(!observation.is_current(), "{fault}");
        assert_eq!(fixture.tracker.check(), Err(NativeError::History), "{fault}");
    }
}

#[test]
fn equipment_native_ticket_rejects_stale_duplicate_or_wrong_order() {
    for fault in ["no-ticket", "duplicate", "wrong-order", "partial-prefix"] {
        let mut fixture = Fixture::fresh();
        fixture.bag(vec![], None);
        match fault {
            "no-ticket" => fixture.push(11079, json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]})),
            "duplicate" => {
                fixture.preview(40102, 0, 1, 1056);
                fixture.push(11079, json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}));
            }
            "wrong-order" => {
                assert_eq!(fixture.tracker.issue_ticket(40202), Err(NativeError::Preview));
                assert_eq!(fixture.tracker.next_root(), Ok(Some(40102)));
                continue;
            }
            _ => {
                fixture.preview(40102, 1, 0, 0);
                assert_eq!(fixture.tracker.finish(Disposition::Observed), Err(NativeError::Preview));
                continue;
            }
        }
        assert_eq!(fixture.tracker.check(), Err(NativeError::Preview), "{fault}");
    }
}

#[test]
fn equipment_native_wallet_pairing_and_replayed_diagnostics_are_not_authority() {
    let mut fixture = Fixture::fresh();
    fixture.bag(vec![item(1,40101,3)], None);
    fixture.preview(40102, 0, 1, 1056);
    let observation = fixture.snapshot().unwrap();
    let replay: Value = serde_json::from_slice(&serde_json::to_vec(&observation.evidence(None)).unwrap()).unwrap();
    for key in ["allocationAuthority","mutationAuthorized","settlementAuthorized","anotherAttemptAuthorized"] {
        assert_eq!(replay[key], false);
    }
    assert_eq!(replay["confirmedItems"], 0);
    let foreign = CoinTracker::new(SessionNonce::generate());
    assert!(matches!(
        fixture.tracker.snapshot(foreign.snapshot(), fixture.wallet.snapshot()),
        Err(NativeError::Wallet)
    ));
    let mut unrelated_wallet = WalletTracker::new(fixture.tracker.nonce);
    unrelated_wallet.full(
        fixture.sequence,
        Some(&json!({"lev":80,"coin":50000,"gold":100,"red_gold":7})),
        Instant::now(),
    );
    let unpaired = fixture.tracker.snapshot(fixture.coins.snapshot(), unrelated_wallet.snapshot()).unwrap();
    assert_eq!(unpaired.validate_wallet(&fixture.codec), Err(NativeError::Wallet));
    fixture.push(10305, json!({"assets":[{"label":1,"val":49999}]}));
    assert!(!observation.is_current());
    assert!(fixture.snapshot().is_err());
}

#[cfg(test)]
#[path = "equipment_native_clock10102_tests.rs"]
#[rustfmt::skip]
mod clock10102_tests;
