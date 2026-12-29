use super::*;
use crate::codec::{encode_fields, Field};
use serde_json::json;

fn defaults(fields: &[Field]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "array" => json!([]),
                    "string" => json!(""),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect(),
    )
}

fn data(codec: &Codec, command: u16, patch: Value) -> Value {
    let mut value = defaults(&codec.schema.recv[&command.to_string()]);
    value
        .as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    value
}

fn row(codec: &Codec, command: u16, id: u32) -> Value {
    let fields = &codec.schema.recv[&command.to_string()];
    let fields = &fields
        .iter()
        .find(|field| field.name == "partners")
        .unwrap()
        .fields;
    let mut value = defaults(fields);
    value["partner_id"] = json!(id);
    if command != 11026 {
        value["bid"] = json!(10101);
        value["star"] = json!(1);
        value["lev"] = json!(1);
    }
    value
}

fn packet(codec: &Codec, command: u16, sequence: u64, value: Value) -> Packet {
    let body = encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(value),
        tail: Vec::new().into(),
    }
}

fn request(codec: &Codec, floor: u64, through: u64, ids: &[u32]) -> SolicitedDetail {
    SolicitedDetail { request_floor: floor, through_sequence: through,
        body: codec.encode(11026, &json!({"partner_ids":ids.iter().map(|id| json!({"partner_id":id})).collect::<Vec<_>>()})).unwrap().into() }
}

struct Input {
    codec: Codec,
    contract: ProtectionContract,
    original: ActorCursor,
    current: ActorCursor,
    windows: Vec<ObservedWindow>,
    requests: Vec<SolicitedDetail>,
}

impl Input {
    fn new(count: u32, capacity: u32) -> Self {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let actor =
            ActorIdentity::new(9, "fixture_1", SessionNonce::generate(), "pinned-source").unwrap();
        let mut input = Self {
            codec,
            contract: ProtectionContract::bundled().unwrap(),
            original: ActorCursor {
                actor: actor.clone(),
                sequence: 0,
                observed_at_ms: 0,
            },
            current: ActorCursor {
                actor: actor.clone(),
                sequence: 0,
                observed_at_ms: 0,
            },
            windows: Vec::new(),
            requests: Vec::new(),
        };
        let base = data(
            &input.codec,
            11025,
            json!({"num":capacity,"buy_num":2,
            "partners":(1..=count).map(|id| row(&input.codec,11025,id)).collect::<Vec<_>>()}),
        );
        let detail = json!({"partners":(1..=count).map(|id| row(&input.codec,11026,id)).collect::<Vec<_>>()});
        let main = json!({"info":[
            {"type":0,"formation_type":1,"pos_info":[],"hallows_id":0},
            {"type":1,"formation_type":1,"pos_info":[],"hallows_id":0},
            {"type":28,"formation_type":1,"pos_info":[],"hallows_id":0}]});
        let frames = vec![
            (Domain::OwnedRoster, vec![(11025, base), (11026, detail)]),
            (Domain::MainArenaTeam, vec![(11213, main)]),
            (
                Domain::EliteNormal,
                vec![(24920, json!({"type":1,"formations":[]}))],
            ),
            (
                Domain::EliteKing,
                vec![(24920, json!({"type":2,"formations":[]}))],
            ),
            (
                Domain::CrossDefense,
                vec![(25605, json!({"type":2,"formations":[]}))],
            ),
            (Domain::PeakDefense, vec![(27726, json!({"formations":[]}))]),
            (
                Domain::Resonance,
                vec![(
                    26425,
                    data(&input.codec, 26425, json!({"con_list":[],"res_list":[]})),
                )],
            ),
            (Domain::Love, vec![(10353, json!({"partnerlist":[]}))]),
        ];
        for (domain, packets) in frames {
            input.windows.push(ObservedWindow {
                domain,
                actor: actor.clone(),
                boundary: WindowBoundary {
                    request_floor: 0,
                    through_sequence: 0,
                    requested_at_ms: 0,
                    last_packet_at_ms: 0,
                    observed_until_ms: 0,
                    buffered_bytes: 0,
                    end: WindowEnd::ObservedQuiet,
                },
                packets: packets
                    .into_iter()
                    .map(|(command, value)| packet(&input.codec, command, 1, value))
                    .collect(),
            });
        }
        input.resequence_fixture();
        input.requests.push(request(
            &input.codec,
            1,
            2,
            &(1..=count).collect::<Vec<_>>(),
        ));
        input
    }

    fn resequence_fixture(&mut self) {
        let mut sequence = 0;
        for (index, window) in self.windows.iter_mut().enumerate() {
            window.boundary.request_floor = sequence;
            for packet in &mut window.packets {
                sequence += 1;
                packet.sequence = sequence;
            }
            window.boundary.through_sequence = sequence;
            let at = u64::try_from(index).unwrap() * 1000;
            window.boundary.requested_at_ms = at;
            window.boundary.last_packet_at_ms = at + 10;
            window.boundary.observed_until_ms = at + 300;
        }
        self.current.sequence = sequence;
        self.current.observed_at_ms = self.windows.last().unwrap().boundary.observed_until_ms;
    }

    fn replace(&mut self, domain: Domain, index: usize, value: Value) {
        let window = self
            .windows
            .iter_mut()
            .find(|window| window.domain == domain)
            .unwrap();
        let old = &window.packets[index];
        window.packets[index] = packet(&self.codec, old.command, old.sequence, value);
    }

    fn observe(&self) -> Result<ProtectionSnapshot> {
        ProtectionSnapshot::observe_native_roster(
            &self.codec,
            &self.contract,
            &self.original,
            &self.current,
            &self.windows,
            &self.requests,
        )
    }
}

#[test]
fn native_complete_joined_preserves_original_packets_rows_capacity_and_cleanup() {
    let input = Input::new(20, 30);
    let snapshot = input.observe().unwrap();
    assert_eq!(snapshot.capacity, 30);
    assert_eq!(snapshot.owned.len(), 20);
    assert_eq!(
        snapshot.owned[&1].raw,
        input.windows[0].packets[0].data.as_ref().unwrap()["partners"][0]
    );
    assert!(snapshot.owned[&1].raw.get("eqms").is_none());
    assert!(snapshot.owned[&1].raw.get("dower_skill").is_none());
    let RosterSources::Native(native) = &snapshot.roster_sources else {
        panic!("native sources missing")
    };
    assert_eq!(native.packets.len(), 2);
    assert!(Arc::ptr_eq(
        &native.packets[0].packet().body,
        &input.windows[0].packets[0].body
    ));
    assert!(Arc::ptr_eq(
        &native.packets[1].packet().body,
        &input.windows[0].packets[1].body
    ));
    assert!(Arc::ptr_eq(
        &native.requests[0].body,
        &input.requests[0].body
    ));
    assert_eq!(
        native.rows_for(1).unwrap().1,
        &input.windows[0].packets[1].data.as_ref().unwrap()["partners"][0]
    );
    assert_eq!(native.rows[&1].base.sequence, 1);
    assert_eq!(native.rows[&1].detail.sequence, 2);
    assert_eq!(
        snapshot.select_for_slots(&input.current, 10).unwrap(),
        SelectionAnalysis::EnoughSpace { free_slots: 10 }
    );
    assert!(
        matches!(snapshot.select_for_slots(&input.current,11).unwrap(),SelectionAnalysis::ProposedBatch{instance_ids,..} if instance_ids==vec![1])
    );
}

#[test]
fn native_base_only_and_missing_detail_never_become_eligible() {
    let mut input = Input::new(20, 20);
    input.windows[0].packets.pop();
    input.requests.clear();
    input.resequence_fixture();
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::MissingNativeDetail(1)
    );
    let mut input = Input::new(20, 20);
    let mut value = input.windows[0].packets[1].data.clone().unwrap();
    value["partners"].as_array_mut().unwrap().remove(0);
    input.replace(Domain::OwnedRoster, 1, value);
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::MissingNativeDetail(1)
    );
}

#[test]
fn native_detail_exact_owned_ids_and_request_sets_are_required() {
    let mut input = Input::new(20, 20);
    input.requests[0] = request(&input.codec, 1, 2, &(2..=20).collect::<Vec<_>>());
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::UnexpectedNativeDetail(1)
    );
    let mut input = Input::new(20, 20);
    let mut value = input.windows[0].packets[1].data.clone().unwrap();
    value["partners"][0]["partner_id"] = json!(999);
    input.replace(Domain::OwnedRoster, 1, value);
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::UnexpectedNativeDetail(999)
    );
    let mut input = Input::new(20, 20);
    input.requests[0] = request(&input.codec, 1, 2, &[1, 1]);
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::Duplicate("native requested instance")
    );
    let mut input = Input::new(20, 20);
    input.requests.clear();
    assert!(input.observe().is_err());
}

#[test]
fn native_duplicate_conflicting_base_and_detail_rows_refuse() {
    for index in [0, 1] {
        let mut input = Input::new(20, 20);
        let mut value = input.windows[0].packets[index].data.clone().unwrap();
        let mut duplicate = value["partners"][0].clone();
        if index == 0 {
            duplicate["star"] = json!(2);
        }
        value["partners"].as_array_mut().unwrap().push(duplicate);
        input.replace(Domain::OwnedRoster, index, value);
        assert!(matches!(
            input.observe().unwrap_err(),
            ProtectionError::Duplicate(_)
        ));
    }
    let mut input = Input::new(20, 30);
    let mut second = input.windows[0].packets[0].data.clone().unwrap();
    second["num"] = json!(31);
    second["partners"] = json!([]);
    input.windows[0]
        .packets
        .insert(1, packet(&input.codec, 11025, 2, second));
    input.resequence_fixture();
    input.requests[0] = request(&input.codec, 2, 3, &(1..=20).collect::<Vec<_>>());
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::ConflictingRoster
    );
    let mut input = Input::new(20, 20);
    input.windows[0]
        .packets
        .push(packet(&input.codec, 11026, 3, json!({"partners":[]})));
    input.resequence_fixture();
    input.requests[0].through_sequence = 3;
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::Duplicate("native detail response")
    );
}

#[test]
fn native_header_capacity_and_group_bounds_are_not_totals() {
    let mut input = Input::new(20, 30);
    let mut first = input.windows[0].packets[0].data.clone().unwrap();
    let mut second = first.clone();
    first["partners"].as_array_mut().unwrap().truncate(10);
    second["partners"] = json!(second["partners"].as_array().unwrap()[10..].to_vec());
    second["sort_type"] = json!(1);
    input.replace(Domain::OwnedRoster, 0, first);
    input.windows[0]
        .packets
        .insert(1, packet(&input.codec, 11025, 2, second));
    input.resequence_fixture();
    input.requests[0] = request(&input.codec, 2, 3, &(1..=20).collect::<Vec<_>>());
    let snapshot = input.observe().unwrap();
    assert_eq!(snapshot.owned.len(), 20);
    assert_eq!(snapshot.capacity, 30);
    assert_eq!(snapshot.evidence.roster_group_sequences, vec![1, 2]);
    assert_eq!(snapshot.evidence.roster_sort_types, vec![0, 1]);
    input.contract.bounds.max_roster_groups = 1;
    assert_eq!(input.observe().unwrap_err(), ProtectionError::Bound);
    input.contract = ProtectionContract::bundled().unwrap();
    let mut value = input.windows[0].packets[1].data.clone().unwrap();
    value["buy_num"] = json!(3);
    input.replace(Domain::OwnedRoster, 1, value);
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::ConflictingRoster
    );
}

#[test]
fn native_codec_schema_body_data_tail_and_request_bytes_are_exact() {
    for command in [11000, 11025, 11026] {
        for send in [false, true] {
            let mut input = Input::new(20, 20);
            let schemas = if send {
                &mut input.codec.schema.send
            } else {
                &mut input.codec.schema.recv
            };
            schemas.get_mut(&command.to_string()).unwrap().push(Field {
                name: "invented".into(),
                kind: "uint8".into(),
                fields: vec![],
            });
            assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
        }
    }
    for index in [0, 1] {
        let mut input = Input::new(20, 20);
        input.windows[0].packets[index].tail = vec![0].into();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
        let mut input = Input::new(20, 20);
        let mut body = input.windows[0].packets[index].body.to_vec();
        body.pop();
        input.windows[0].packets[index].body = body.into();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
        let mut input = Input::new(20, 20);
        input.windows[0].packets[index].data.as_mut().unwrap()["partners"][0]["partner_id"] =
            json!(99);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
    }
    for extra in [false, true] {
        let mut input = Input::new(20, 20);
        let mut body = input.requests[0].body.to_vec();
        if extra {
            body.push(0);
        } else {
            body.pop();
        }
        input.requests[0].body = body.into();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
    }
}

#[test]
fn native_detail_request_intervals_and_all_base_before_detail_are_required() {
    for (floor, through) in [(0, 2), (2, 2), (1, 99)] {
        let mut input = Input::new(20, 20);
        input.requests[0].request_floor = floor;
        input.requests[0].through_sequence = through;
        assert!(input.observe().is_err());
    }
    let mut input = Input::new(20, 30);
    let mut extra = input.windows[0].packets[0].data.clone().unwrap();
    extra["partners"] = json!([]);
    input.windows[0]
        .packets
        .push(packet(&input.codec, 11025, 3, extra));
    input.resequence_fixture();
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::Malformed("base group after native detail")
    );
}

#[test]
fn ordinary_equipment_ids_are_local_and_each_wearer_is_protected() {
    let mut input = Input::new(30,30);
    let mut details = input.windows[0].packets[1].data.clone().unwrap();
    for partner in [0,1] {
        details["partners"][partner]["eqms"] = json!([{"id":10,"base_id":100,"type":1}]);
    }
    input.replace(Domain::OwnedRoster,1,details.clone());
    let snapshot=input.observe().unwrap();
    for id in [1,2] {
        assert!(snapshot.reasons[&id].contains(&ProtectionReason::OrdinaryEquipment{id:10,slot:1}));
    }
    details["partners"][0]["eqms"].as_array_mut().unwrap().push(json!({"id":11,"base_id":101,"type":1}));
    input.replace(Domain::OwnedRoster,1,details);
    assert_eq!(input.observe().unwrap_err(),ProtectionError::Duplicate("partner equipment slot"));
}

#[test]
fn native_joined_rows_preserve_locks_endowment_resonance_sp_equipment_artifacts() {
    let mut input = Input::new(30, 30);
    let mut base = input.windows[0].packets[0].data.clone().unwrap();
    base["partners"][0]["is_lock"] = json!([{"lock_type":777,"is_lock":255}]);
    base["partners"][1]["end_time"] = json!(1);
    base["partners"][2]["resonate_lev"] = json!(1);
    base["partners"][3]["resonate_break_lev"] = json!(1);
    base["partners"][4]["sp_bind"] = json!(6);
    base["partners"][7]["bid"] = json!(10516);
    base["partners"][7]["star"] = json!(5);
    input.replace(Domain::OwnedRoster, 0, base);
    let mut details = input.windows[0].packets[1].data.clone().unwrap();
    details["partners"][5]["eqms"] = json!([{"id":1000,"base_id":100,"type":1}]);
    details["partners"][6]["artifacts"] = json!([{"artifact_pos":1,"id":1001,"base_id":101,"enchant":0,
        "attr":[{"attr_id":1,"attr_val":2}],"extra_attr":[],"extra":[]}]);
    input.replace(Domain::OwnedRoster, 1, details);
    let snapshot = input.observe().unwrap();
    assert!(snapshot.reasons[&1].contains(&ProtectionReason::WireLock {
        lock_type: 777,
        value: 255
    }));
    assert!(snapshot.reasons[&2].contains(&ProtectionReason::Empowered(1)));
    assert!(snapshot.reasons[&3].contains(&ProtectionReason::ResonantLevel(1)));
    assert!(snapshot.reasons[&4].contains(&ProtectionReason::ResonantBreakLevel(1)));
    assert!(snapshot.reasons[&5].contains(&ProtectionReason::SpBoundTo(6)));
    assert!(snapshot.reasons[&6].contains(&ProtectionReason::SpReferencedBy(5)));
    assert!(
        snapshot.reasons[&6].contains(&ProtectionReason::OrdinaryEquipment { id: 1000, slot: 1 })
    );
    assert!(snapshot.reasons[&7].contains(&ProtectionReason::Artifact {
        id: 1001,
        position: 1
    }));
    assert!(snapshot.reasons[&8].contains(&ProtectionReason::SpTemplate(10516)));
}

#[test]
fn native_love_and_six_slot_formation_protection_survive_join() {
    let mut input = Input::new(30, 30);
    let mut main = input.windows[1].packets[0].data.clone().unwrap();
    main["info"][0]["pos_info"] = json!([{"pos":6,"id":1}]);
    input.replace(Domain::MainArenaTeam, 0, main);
    input.replace(Domain::Love,0,json!({"partnerlist":[{"partnerid":10501,"cur_unlock_point":10000,"bind_list":[{"bind_pos":1,"bind_id":2}]}]}));
    let snapshot = input.observe().unwrap();
    assert!(snapshot.reasons[&1].contains(&ProtectionReason::Formation {
        domain: Domain::MainArenaTeam,
        mode: 0,
        order: 1,
        position: 6
    }));
    assert!(
        snapshot.reasons[&2].contains(&ProtectionReason::LoveBinding {
            template_bid: 10501,
            position: 1
        })
    );
}

#[test]
fn native_batched_solicited_details_preserve_each_original_request_and_source() {
    let mut input = Input::new(20, 20);
    let mut first = input.windows[0].packets[1].data.clone().unwrap();
    let mut second = first.clone();
    first["partners"].as_array_mut().unwrap().truncate(10);
    second["partners"] = json!(second["partners"].as_array().unwrap()[10..].to_vec());
    input.replace(Domain::OwnedRoster, 1, first);
    input.windows[0]
        .packets
        .push(packet(&input.codec, 11026, 3, second));
    input.resequence_fixture();
    input.requests = vec![
        request(&input.codec, 1, 2, &(1..=10).collect::<Vec<_>>()),
        request(&input.codec, 2, 3, &(11..=20).collect::<Vec<_>>()),
    ];
    let snapshot = input.observe().unwrap();
    let RosterSources::Native(native) = &snapshot.roster_sources else {
        panic!("native sources missing")
    };
    assert_eq!(native.rows[&1].request_index, 0);
    assert_eq!(native.rows[&11].request_index, 1);
    assert_eq!(native.rows[&11].detail.sequence, 3);
    assert_eq!(native.requests, input.requests);
    input.requests[1].request_floor = 1;
    assert!(input.observe().is_err());
}

#[test]
fn native_missing_protection_fields_are_not_synthesized() {
    for field in [
        "is_lock",
        "end_time",
        "resonate_lev",
        "resonate_break_lev",
        "sp_bind",
    ] {
        let mut input = Input::new(20, 20);
        input.windows[0].packets[0].data.as_mut().unwrap()["partners"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
    }
    for field in ["eqms", "artifacts"] {
        let mut input = Input::new(20, 20);
        input.windows[0].packets[1].data.as_mut().unwrap()["partners"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
    }
}

#[test]
fn native_same_typed_nonce_is_retained_and_changed_nonce_is_rejected() {
    let mut input = Input::new(20, 20);
    let same_nonce = input.original.actor.session_nonce;
    input.current.actor = ActorIdentity::new(9, "fixture_1", same_nonce, "pinned-source").unwrap();
    let snapshot = input.observe().unwrap();
    assert_eq!(snapshot.actor.session_nonce, same_nonce);
    input.current.actor.session_nonce = SessionNonce::generate();
    assert_eq!(input.observe().unwrap_err(), ProtectionError::ActorChanged);
    input.current.actor = input.original.actor.clone();
    input.windows[0].actor.session_nonce = SessionNonce::generate();
    assert_eq!(input.observe().unwrap_err(), ProtectionError::ActorChanged);
}

#[test]
fn legacy_and_native_routes_are_not_interchangeable_or_resequenced() {
    let mut input = Input::new(20, 20);
    assert_eq!(
        ProtectionSnapshot::observe(
            &input.codec,
            &input.contract,
            &input.original,
            &input.current,
            &input.windows
        )
        .unwrap_err(),
        ProtectionError::UnexpectedRelevant(11025)
    );
    input.windows[0].packets[1].sequence += 1;
    assert_eq!(input.observe().unwrap_err(), ProtectionError::Sequence);
    let mut input = Input::new(20, 20);
    let full = data(
        &input.codec,
        11000,
        json!({"num":20,"buy_num":2,"partners":(1..=20).map(|id|row(&input.codec,11000,id)).collect::<Vec<_>>()}),
    );
    input.windows[0].packets = vec![packet(&input.codec, 11000, 1, full)];
    input.resequence_fixture();
    assert!(ProtectionSnapshot::observe(
        &input.codec,
        &input.contract,
        &input.original,
        &input.current,
        &input.windows
    )
    .is_ok());
    assert_eq!(
        input.observe().unwrap_err(),
        ProtectionError::UnexpectedRelevant(11000)
    );
}

#[test]
fn native_detail_batches_respect_actual_lua_151_id_boundary() {
    let input = Input::new(151, 151);
    assert_eq!(input.observe().unwrap().owned.len(), 151);
    let input = Input::new(152, 152);
    assert_eq!(input.observe().unwrap_err(), ProtectionError::Bound);
    let mut input = Input::new(20, 20);
    input.requests[0] = request(&input.codec, 1, 2, &[]);
    assert_eq!(input.observe().unwrap_err(), ProtectionError::Bound);
}

#[test]
fn native_empty_roster_remains_bounded_without_fabricated_detail() {
    let mut input = Input::new(0, 20);
    input.windows[0].packets.pop();
    input.requests.clear();
    input.resequence_fixture();
    let snapshot = input.observe().unwrap();
    assert!(snapshot.owned.is_empty());
    assert_eq!(
        snapshot.select_for_slots(&input.current, 1).unwrap(),
        SelectionAnalysis::EnoughSpace { free_slots: 20 }
    );
    let RosterSources::Native(native) = &snapshot.roster_sources else {
        panic!("native sources missing")
    };
    assert_eq!(native.packets.len(), 1);
    assert!(native.requests.is_empty());
}
