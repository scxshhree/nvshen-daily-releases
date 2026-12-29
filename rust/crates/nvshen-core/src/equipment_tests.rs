use super::*;
use crate::{
    assets::CoinTracker,
    codec::encode_fields,
    inventory::{EquipmentCollection, EquipmentCompleteness},
};
use std::time::Instant;

const SERVER_TIME: u32 = 1_800_000_000;

fn codec() -> Codec {
    Codec::new(crate::PROTOCOL).unwrap()
}

fn zero_fields(fields: &[Field]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect(),
    )
}

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body = encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

fn selected() -> Role {
    Role {
        rid: 17,
        server_id: "fixture_1".into(),
        name: "equipment-pure-fixture".into(),
        level: 30,
    }
}

fn quest(finish: u8) -> Value {
    json!({
        "id":QUEST_ID, "finish":finish, "accept_time":12,
        "progress":[{
            "id":-3, "finish":u8::from(finish > 0), "target":0, "target_val":1,
            "value":u32::from(finish > 0),
            "ext_data":[{"key":2,"value":7},{"key":1,"value":8}]
        }]
    })
}

fn item(id: u32, base_id: u32, quantity: u32) -> Value {
    json!({
        "id":id, "base_id":base_id, "bind":1, "quantity":quantity, "pos":7,
        "expire_type":0, "expire_time":0,
        "main_attr":[{"attr_id":3,"attr_val":8}], "enchant":11,
        "attr":[{"attr_id":4,"attr_val":9}],
        "extra_attr":[{"attr_id":5,"attr_val":10}],
        "score":12, "all_score":13, "extra":[{"extra_k":14,"extra_v":15}],
        "gemstones":[{"lev":2}], "holy_eqm_attr":[{"pos":1,"attr_id":16,"attr_val":17}]
    })
}

fn original_items() -> Vec<Value> {
    vec![item(1, 40101, 6), item(2, 40102, 2), item(3, 40417, 9)]
}

fn composed_items() -> Vec<Value> {
    vec![item(1, 40101, 3), item(2, 40102, 3), item(3, 40417, 9)]
}

fn frames(
    codec: &Codec,
    base: u64,
    rows: Vec<Value>,
    amount: u32,
    finish: u8,
    level: u16,
) -> Vec<Packet> {
    let mut role = zero_fields(&codec.schema.recv["10301"]);
    role["rid"] = json!(selected().rid);
    role["srv_id"] = json!(selected().server_id);
    role["name"] = json!(selected().name);
    role["lev"] = json!(level);
    let mut wallet = zero_fields(&codec.schema.recv["10302"]);
    wallet["lev"] = json!(level);
    wallet["coin"] = json!(amount);
    wallet["gold"] = json!(500);
    wallet["red_gold"] = json!(30);
    vec![
        packet(codec, base + 1, 10301, role),
        packet(
            codec,
            base + 2,
            10400,
            json!({"quest_list":[quest(finish)]}),
        ),
        packet(
            codec,
            base + 3,
            10501,
            json!({
                "volume":100, "open_times":2, "item_list":rows
            }),
        ),
        packet(codec, base + 4, 10302, wallet),
        packet(codec, base + 5, 1199, json!({"time":SERVER_TIME})),
    ]
}

fn capture(
    codec: &Codec,
    role: &Role,
    day: i64,
    nonce: SessionNonce,
    tracker: &mut CoinTracker,
    frames: &[Packet],
) -> Result<EquipmentInspectionView, EquipmentError> {
    let mut bag = EquipmentCollection::begin(nonce, frames[1].sequence, 7);
    bag.push(codec, &frames[2])
        .map_err(|_| EquipmentError::Inventory)?;
    let bag = bag
        .finish(frames[2].sequence, 7, true, Instant::now())
        .map_err(|_| EquipmentError::Inventory)?;
    for packet in frames {
        tracker.remember(codec, packet, Instant::now());
    }
    EquipmentInspectionView::from_packets(
        codec,
        role,
        day,
        bag,
        &tracker.snapshot(),
        EquipmentPackets {
            role: &frames[0],
            daily: &frames[1],
            wallet: &frames[3],
            clock: &frames[4],
            after_bag: &frames[3..],
        },
    )
}

struct Fixture {
    codec: Codec,
    nonce: SessionNonce,
    tracker: CoinTracker,
    before: EquipmentInspectionView,
}

impl Fixture {
    fn new(rows: Vec<Value>, amount: u32, finish: u8, level: u16) -> Self {
        let codec = codec();
        let nonce = SessionNonce::generate();
        let mut tracker = CoinTracker::new(nonce);
        let frames = frames(&codec, 0, rows, amount, finish, level);
        let before = capture(
            &codec,
            &selected(),
            crate::spending::server_day(i64::from(SERVER_TIME)).unwrap(),
            nonce,
            &mut tracker,
            &frames,
        )
        .unwrap();
        Self {
            codec,
            nonce,
            tracker,
            before,
        }
    }

    fn remember(&mut self, command: u16, value: Value) -> Packet {
        let packet = packet(
            &self.codec,
            self.tracker.snapshot().cursor() + 1,
            command,
            value,
        );
        self.tracker.remember(&self.codec, &packet, Instant::now());
        packet
    }

    fn preview(&mut self, rules: &EquipmentRules, root: u32, value: Value) -> EquipmentPreview {
        let packet = self.remember(11079, value);
        EquipmentPreview::from_packet(&self.codec, &packet, root, rules).unwrap()
    }

    fn ready(&mut self, rules: &EquipmentRules, root: u32) -> EquipmentPreview {
        self.preview(
            rules,
            root,
            json!({
                "type":0, "coin":1056, "list":[{"bid":root,"num":1}]
            }),
        )
    }

    fn ack(&mut self, result: u8) -> EquipmentAck {
        let packet = self.remember(11080, json!({"result":result,"msg":"native-fixture"}));
        EquipmentAck::from_packet(&self.codec, &packet).unwrap()
    }

    fn after(&mut self, rows: Vec<Value>, coin: u32, finish: u8) -> EquipmentInspectionView {
        let frames = frames(
            &self.codec,
            self.tracker.snapshot().cursor(),
            rows,
            coin,
            finish,
            30,
        );
        capture(
            &self.codec,
            &selected(),
            self.before.original_day,
            self.nonce,
            &mut self.tracker,
            &frames,
        )
        .unwrap()
    }
}

fn planner(saved: Option<&Value>) -> EquipmentPlanner {
    EquipmentPlanner::new(
        EquipmentRules::bundled().unwrap(),
        EquipmentSaved::parse(saved).unwrap(),
    )
}

fn execute() -> EquipmentPlanner {
    planner(Some(&json!({"dry_run":false})))
}

fn compose<'a>(
    planner: &EquipmentPlanner,
    before: &'a EquipmentInspectionView,
    previews: &[EquipmentPreview],
) -> PlannedCompose<'a> {
    match planner.plan(Some(before), previews).unwrap() {
        Next::Compose(plan) => plan,
        other => panic!("expected data-only compose proposal, got {other:?}"),
    }
}

#[test]
fn contract_pins_original_roots_recipes_protocols_and_coin() {
    let rules = EquipmentRules::bundled().unwrap();
    assert_eq!(digest(CONTRACT.as_bytes()), CONTRACT_SHA256);
    assert_eq!(rules.original.recipe_count(), 64);
    assert_eq!(rules.original.roots(), [40102, 40202, 40302, 40402]);
    assert_eq!(rules.original.forge_level(), 5);
    assert_eq!(rules.original.quest_level(), 30);
    let original: Value = serde_json::from_str(ECONOMIC_RULES).unwrap();
    for root in rules.roots.values() {
        assert_eq!(root.material + 1, root.id);
        assert_eq!((root.coin, root.quantity), (1056, 3));
        assert!(original["equipment"]["recipes"]
            .as_array()
            .unwrap()
            .contains(&serde_json::to_value(root).unwrap()));
    }
    assert_eq!(MISSING_AUTHORITY.len(), 8);
}

#[test]
fn contract_refuses_schema_price_provenance_protocol_and_bulk_changes() {
    let codec = codec();
    assert!(EquipmentRules::from_export("{}", &codec).is_err());
    assert!(EquipmentRules::from_export(&CONTRACT.replacen("1056", "1057", 1), &codec).is_err());
    let original: Value = serde_json::from_str(CONTRACT).unwrap();
    for change in [
        "schema",
        "price",
        "name",
        "source",
        "bytes",
        "missing-source",
        "protocol",
        "bulk",
        "fallback",
        "maximum",
        "root-order",
        "unknown",
        "settlement",
    ] {
        let mut changed = original.clone();
        match change {
            "schema" => changed["schema"] = json!(true),
            "price" => changed["equipment"]["roots"][0]["coin"] = json!(1057),
            "name" => changed["equipment"]["roots"][0]["name"] = json!("guessed"),
            "source" => changed["sourceProtocolSha256"] = json!("wrong"),
            "bytes" => changed["sources"]["bot/equipment_runtime.py"]["bytes"] = json!(1),
            "missing-source" => {
                changed["sources"]
                    .as_object_mut()
                    .unwrap()
                    .remove("bot/fast_runner.py");
            }
            "protocol" => changed["protocols"]["send"]["11080"][1]["type"] = json!("uint16"),
            "bulk" => changed["equipment"]["composeCommand"] = json!(11081),
            "fallback" => changed["equipment"]["higherTierFallback"] = json!(true),
            "maximum" => changed["equipment"]["maximumItems"] = json!(2),
            "root-order" => changed["equipment"]["roots"]
                .as_array_mut()
                .unwrap()
                .reverse(),
            "unknown" => changed["unexpected"] = json!(1),
            "settlement" => changed["proposal"]["settlementAuthorized"] = json!(true),
            _ => unreachable!(),
        }
        assert!(
            EquipmentRules::from_document(&changed, &codec).is_err(),
            "{change}"
        );
    }
}

#[test]
fn saved_defaults_daily_profile_and_zero_bounds_remain_original() {
    let standalone = EquipmentSaved::parse(None).unwrap();
    let daily = EquipmentSaved::parse(Some(&json!({
        "dry_run":false, "base_id":0, "num":1, "times":1, "one_key":false
    })))
    .unwrap();
    assert!(standalone.options.dry_run());
    assert!(!daily.options.dry_run());
    assert_eq!(
        standalone.options.selection(),
        EquipmentSelection::Automatic
    );
    assert_eq!(standalone.options.num(), 1);
    assert_eq!(daily.options.times(), 1);
    for value in [
        json!({"num":0}),
        json!({"times":0}),
        json!({"num":0,"base_id":40103}),
    ] {
        let options = EquipmentSaved::parse(Some(&value)).unwrap();
        assert!(options.options.is_idle_before_reads());
        assert_eq!(options.original, value);
    }
}

#[test]
fn canonical_and_fast_alias_keep_original_precedence_and_extra_keys() {
    let rows = json!({
        "fx_equip":{"dry_run":false,"base_id":40402,"num":0,"owner_note":"retained"},
        "equipmake":{"base_id":40102,"num":1}
    });
    let canonical = EquipmentSaved::canonical(&rows).unwrap();
    assert_eq!(canonical.options.requested_base_id(), 40102);
    assert!(canonical.options.dry_run());
    assert!(canonical.original.get("owner_note").is_none());
    let fast = EquipmentSaved::fast_alias(&rows).unwrap();
    assert_eq!(fast.options.requested_base_id(), 40102);
    assert!(!fast.options.dry_run());
    assert_eq!(fast.options.num(), 1);
    assert_eq!(fast.original["owner_note"], "retained");
    assert!(EquipmentSaved::canonical(&json!([])).is_err());
    assert!(EquipmentSaved::fast_alias(&json!({"fx_equip":null})).is_err());
    assert!(EquipmentSaved::canonical(&json!({"equipmake":false})).is_err());
}

#[test]
fn saved_options_reject_malformed_bulk_one_key_and_nonroot_targets() {
    for saved in [
        json!(null),
        json!([]),
        json!({"num":2}),
        json!({"times":2}),
        json!({"one_key":true}),
        json!({"base_id":40103}),
        json!({"num":0,"one_key":true}),
        json!({"num":0,"base_id":true}),
        json!({"base_id":-1}),
        json!({"num":1.0}),
        json!({"times":false}),
        json!({"dry_run":null}),
        json!({"one_key":1}),
        json!({"base_id":u64::MAX}),
    ] {
        assert!(EquipmentSaved::parse(Some(&saved)).is_err(), "{saved}");
    }
    for root in [40102, 40202, 40302, 40402] {
        assert_eq!(
            EquipmentSaved::parse(Some(&json!({"base_id":root})))
                .unwrap()
                .options
                .requested_base_id(),
            root
        );
    }
}

#[test]
fn zero_bounds_return_before_any_native_inspection() {
    for saved in [json!({"num":0}), json!({"times":0,"base_id":u32::MAX})] {
        let planner = planner(Some(&saved));
        assert!(!planner.initial_read_required());
        assert!(matches!(
            planner.plan(None, &[]).unwrap(),
            Next::Idle(IdleReason::Disabled)
        ));
    }
    assert_eq!(
        execute().plan(None, &[]).unwrap_err(),
        EquipmentError::Window
    );
}

#[test]
fn native_facts_refuse_body_tail_command_sequence_and_schema_contamination() {
    let codec = codec();
    let rules = EquipmentRules::bundled().unwrap();
    let original = packet(
        &codec,
        6,
        11079,
        json!({
            "type":0,"coin":1056,"list":[{"bid":40102,"num":1}]
        }),
    );
    for change in [
        "body", "tail", "command", "sequence", "missing", "unknown", "width", "bool",
    ] {
        let mut bad = original.clone();
        match change {
            "body" => bad.body = vec![0].into(),
            "tail" => bad.tail = vec![255].into(),
            "command" => bad.command = 1199,
            "sequence" => bad.sequence = 0,
            "missing" => {
                bad.data
                    .as_mut()
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove("coin");
            }
            "unknown" => bad.data.as_mut().unwrap()["unexpected"] = json!(1),
            "width" => bad.data.as_mut().unwrap()["list"][0]["num"] = json!(65536),
            "bool" => bad.data.as_mut().unwrap()["type"] = json!(true),
            _ => unreachable!(),
        }
        assert!(
            EquipmentPreview::from_packet(&codec, &bad, 40102, &rules).is_err(),
            "{change}"
        );
    }
    for field in ["role", "daily", "wallet", "clock"] {
        let nonce = SessionNonce::generate();
        let mut tracker = CoinTracker::new(nonce);
        let mut frames = frames(&codec, 0, original_items(), 2056, 0, 30);
        let index = match field {
            "role" => 0,
            "daily" => 1,
            "wallet" => 3,
            _ => 4,
        };
        let mut body = frames[index].body.to_vec();
        body.push(255);
        frames[index].body = body.into();
        assert!(
            capture(
                &codec,
                &selected(),
                crate::spending::server_day(i64::from(SERVER_TIME)).unwrap(),
                nonce,
                &mut tracker,
                &frames,
            )
            .is_err(),
            "{field}"
        );
    }
}

#[test]
fn inspection_requires_exact_selected_role_and_shared_session_nonce() {
    let codec = codec();
    let day = crate::spending::server_day(i64::from(SERVER_TIME)).unwrap();
    for field in ["rid", "srv_id", "name", "nonce"] {
        let nonce = SessionNonce::generate();
        let mut frames = frames(&codec, 0, original_items(), 2056, 0, 30);
        let mut value = frames[0].data.clone().unwrap();
        match field {
            "rid" => value["rid"] = json!(18),
            "srv_id" => value["srv_id"] = json!("fixture_2"),
            "name" => value["name"] = json!("other"),
            _ => {}
        }
        frames[0] = packet(&codec, 1, 10301, value);
        let mut tracker = CoinTracker::new(if field == "nonce" {
            SessionNonce::generate()
        } else {
            nonce
        });
        assert_eq!(
            capture(&codec, &selected(), day, nonce, &mut tracker, &frames).unwrap_err(),
            EquipmentError::Identity,
            "{field}"
        );
    }
}

#[test]
fn inspection_requires_original_service_day_and_monotonic_clock() {
    let codec = codec();
    for time in [0, 1_599_999_999, SERVER_TIME + 86400] {
        let nonce = SessionNonce::generate();
        let mut tracker = CoinTracker::new(nonce);
        let mut frames = frames(&codec, 0, original_items(), 2056, 0, 30);
        frames[4] = packet(&codec, 5, 1199, json!({"time":time}));
        assert_eq!(
            capture(
                &codec,
                &selected(),
                crate::spending::server_day(i64::from(SERVER_TIME)).unwrap(),
                nonce,
                &mut tracker,
                &frames,
            )
            .unwrap_err(),
            EquipmentError::Day
        );
    }
    let planner = execute();
    let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
    let preview = fixture.ready(&planner.rules, 40102);
    let ack = fixture.ack(1);
    let mut after = fixture.after(composed_items(), 1000, 1);
    after.server_time -= 1;
    let plan = compose(&planner, &fixture.before, &[preview]);
    assert!(plan
        .check_post(
            &fixture.codec,
            &plan.request_preview(&fixture.codec).unwrap(),
            6,
            &ack,
            &after
        )
        .is_err());
}

#[test]
fn inspection_requires_current_complete_native_wallet_not_partial_updates() {
    let codec = codec();
    let day = crate::spending::server_day(i64::from(SERVER_TIME)).unwrap();
    for change in [
        "partial",
        "old-baseline",
        "old-cursor",
        "wrong-amount",
        "wrong-level",
    ] {
        let nonce = SessionNonce::generate();
        let mut frames = frames(&codec, 0, original_items(), 2056, 0, 30);
        let mut tracker = CoinTracker::new(nonce);
        if change == "partial" {
            frames[3] = packet(&codec, 4, 10305, json!({"assets":[{"label":1,"val":2056}]}));
            assert!(capture(&codec, &selected(), day, nonce, &mut tracker, &frames).is_err());
            continue;
        }
        let mut captured = capture(&codec, &selected(), day, nonce, &mut tracker, &frames).unwrap();
        match change {
            "old-baseline" => {
                let mut early = CoinTracker::new(nonce);
                for frame in &frames[..3] {
                    early.remember(&codec, frame, Instant::now());
                }
                captured.coin = early.snapshot();
            }
            "old-cursor" => captured.clock.sequence += 1,
            "wrong-amount" => captured.full_wallet.data["coin"] = json!(999),
            "wrong-level" => captured.full_wallet.data["lev"] = json!(99),
            _ => unreachable!(),
        }
        let mut bag = EquipmentCollection::begin(nonce, 2, 7);
        bag.push(&codec, &frames[2]).unwrap();
        let bag = bag.finish(3, 7, true, Instant::now()).unwrap();
        let wallet = packet(&codec, 4, 10302, captured.full_wallet.data.clone());
        let clock = packet(
            &codec,
            captured.clock.sequence,
            1199,
            json!({"time":SERVER_TIME}),
        );
        let result = EquipmentInspectionView::from_packets(
            &codec,
            &selected(),
            day,
            bag,
            &captured.coin,
            EquipmentPackets {
                role: &frames[0],
                daily: &frames[1],
                wallet: &wallet,
                clock: &clock,
                after_bag: &frames[3..],
            },
        );
        assert!(result.is_err(), "{change}");
    }
}

#[test]
fn inventory_collection_preserves_supplements_and_refuses_conflicting_frames() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let base = packet(
        &codec,
        3,
        10501,
        json!({
            "volume":100,"open_times":2,"item_list":[item(1,40101,3)]
        }),
    );
    let supplement = packet(&codec, 4, 10505, json!({"item_list":[item(2,40417,9)]}));
    let mut collection = EquipmentCollection::begin(nonce, 2, 7);
    collection.push(&codec, &base).unwrap();
    collection.push(&codec, &supplement).unwrap();
    let bag = collection.finish(4, 7, true, Instant::now()).unwrap();
    assert_eq!(bag.instances().len(), 2);
    assert_eq!(bag.packets().len(), 2);
    assert_eq!(bag.completeness(), EquipmentCompleteness::QuietWindowOnly);
    assert!(bag.require_complete().is_err());
    assert_eq!(
        serde_json::to_value(&bag.instances()[&2]).unwrap(),
        item(2, 40417, 9)
    );
    let late = packet(&codec, 5, 10505, json!({"item_list":[item(3,40201,3)]}));
    assert!(bag.check_current(nonce, 5, 7, &[late]).is_err());
    let mut collection = EquipmentCollection::begin(nonce, 2, 7);
    collection.push(&codec, &base).unwrap();
    let conflicting = packet(&codec, 4, 10505, json!({"item_list":[item(1,40101,4)]}));
    assert!(collection.push(&codec, &conflicting).is_err());
    assert!(collection.finish(4, 7, true, Instant::now()).is_err());
}

#[test]
fn daily_objective_refuses_missing_duplicate_and_wrong_target_schema() {
    let codec = codec();
    for change in [
        "missing",
        "duplicate",
        "target",
        "target-val",
        "value",
        "pending-finish",
        "progress-duplicate",
        "finish",
        "extra-duplicate",
    ] {
        let nonce = SessionNonce::generate();
        let mut tracker = CoinTracker::new(nonce);
        let mut frames = frames(&codec, 0, original_items(), 2056, 0, 30);
        let mut value = frames[1].data.clone().unwrap();
        match change {
            "missing" => value["quest_list"] = json!([]),
            "duplicate" => value["quest_list"] = json!([quest(0), quest(0)]),
            "target" => value["quest_list"][0]["progress"][0]["target"] = json!(1),
            "target-val" => value["quest_list"][0]["progress"][0]["target_val"] = json!(2),
            "value" => value["quest_list"][0]["progress"][0]["value"] = json!(1),
            "pending-finish" => value["quest_list"][0]["progress"][0]["finish"] = json!(1),
            "progress-duplicate" => {
                let progress = value["quest_list"][0]["progress"][0].clone();
                value["quest_list"][0]["progress"]
                    .as_array_mut()
                    .unwrap()
                    .push(progress);
            }
            "finish" => value["quest_list"][0]["finish"] = json!(3),
            "extra-duplicate" => {
                let extra = value["quest_list"][0]["progress"][0]["ext_data"][0].clone();
                value["quest_list"][0]["progress"][0]["ext_data"]
                    .as_array_mut()
                    .unwrap()
                    .push(extra);
            }
            _ => unreachable!(),
        }
        frames[1] = packet(&codec, 2, 10400, value);
        assert!(
            capture(
                &codec,
                &selected(),
                crate::spending::server_day(i64::from(SERVER_TIME)).unwrap(),
                nonce,
                &mut tracker,
                &frames,
            )
            .is_err(),
            "{change}"
        );
    }
}

#[test]
fn native_forge_and_daily_levels_cannot_be_replaced_by_selected_level() {
    for level in [0, 4, 5, 29] {
        let mut fixture = Fixture::new(original_items(), 2056, 0, level);
        fixture.before.selected.level = 999;
        assert_eq!(
            execute().plan(Some(&fixture.before), &[]).unwrap_err(),
            EquipmentError::Level
        );
    }
    let fixture = Fixture::new(original_items(), 2056, 0, 30);
    assert!(matches!(
        execute().plan(Some(&fixture.before), &[]).unwrap(),
        Next::AwaitPreview(40102)
    ));
}

#[test]
fn lowest_eligible_is_original_root_order_without_high_tier_fallback() {
    let planner = execute();
    for (rows, expected) in [
        (vec![item(1, 40101, 3), item(2, 40401, 3)], Some(40102)),
        (vec![item(1, 40201, 3), item(2, 40301, 3)], Some(40202)),
        (vec![item(1, 40401, 3), item(2, 40102, 999)], Some(40402)),
        (vec![item(1, 40102, 999), item(2, 40416, 999)], None),
    ] {
        let fixture = Fixture::new(rows, 10_000_000, 0, 30);
        match (planner.plan(Some(&fixture.before), &[]).unwrap(), expected) {
            (Next::AwaitPreview(actual), Some(expected)) => assert_eq!(actual, expected),
            (Next::Idle(IdleReason::InsufficientResources), None) => {}
            (actual, expected) => panic!("root order mismatch {actual:?}, {expected:?}"),
        }
    }
    let explicit = self::planner(Some(&json!({"dry_run":false,"base_id":40402})));
    let fixture = Fixture::new(vec![item(1, 40101, 3)], 1056, 0, 30);
    assert!(matches!(
        explicit.plan(Some(&fixture.before), &[]).unwrap(),
        Next::Idle(IdleReason::InsufficientResources)
    ));
}

#[test]
fn material_and_coin_boundaries_use_exact_single_recipe_cost() {
    let planner = execute();
    for (quantity, coin, eligible) in [
        (2, 1056, false),
        (3, 1055, false),
        (3, 1056, true),
        (6, 1056, true),
        (3, 1057, true),
    ] {
        let fixture = Fixture::new(vec![item(1, 40101, quantity)], coin, 0, 30);
        assert_eq!(
            matches!(
                planner.plan(Some(&fixture.before), &[]).unwrap(),
                Next::AwaitPreview(40102)
            ),
            eligible
        );
    }
    let mut expiring = item(1, 40101, 3);
    expiring["expire_time"] = json!(1);
    let fixture = Fixture::new(vec![expiring], 1056, 0, 30);
    assert_eq!(
        planner.plan(Some(&fixture.before), &[]).unwrap_err(),
        EquipmentError::Inventory
    );
}

#[expect(
    clippy::cloned_ref_to_slice_refs,
    reason = "Keep the original sealed preview-prefix regression body unchanged."
)]
#[test]
fn preview_prefix_cannot_skip_or_reorder_earlier_eligible_roots() {
    let planner = execute();
    let mut fixture = Fixture::new(vec![item(1, 40101, 3), item(2, 40201, 3)], 2056, 0, 30);
    let later = fixture.ready(&planner.rules, 40202);
    assert_eq!(
        planner.plan(Some(&fixture.before), &[later]).unwrap_err(),
        EquipmentError::Preview
    );
    let earlier_refused = fixture.preview(
        &planner.rules,
        40102,
        json!({
            "type":1,"coin":0,"list":[]
        }),
    );
    let later = fixture.ready(&planner.rules, 40202);
    assert!(matches!(
        planner
            .plan(Some(&fixture.before), &[earlier_refused.clone()])
            .unwrap(),
        Next::AwaitPreview(40202)
    ));
    let plan = compose(
        &planner,
        &fixture.before,
        &[earlier_refused.clone(), later.clone()],
    );
    assert_eq!(plan.plan.recipe.id, 40202);
    assert!(planner
        .plan(Some(&fixture.before), &[later, earlier_refused])
        .is_err());
    let mut first = fixture.ready(&planner.rules, 40102);
    first.full.sequence = fixture.before.cursor();
    assert!(planner.plan(Some(&fixture.before), &[first]).is_err());
    let first_ready = fixture.ready(&planner.rules, 40102);
    let later_ready = fixture.ready(&planner.rules, 40202);
    assert!(planner
        .plan(Some(&fixture.before), &[first_ready, later_ready])
        .is_err());
}

#[test]
fn preview_batch_total_never_becomes_single_item_cost_or_quantity() {
    let planner = execute();
    let mut fixture = Fixture::new(vec![item(1, 40101, 12)], 1056, 0, 30);
    let preview = fixture.preview(
        &planner.rules,
        40102,
        json!({
            "type":0,"coin":4224,"list":[{"bid":40102,"num":4}]
        }),
    );
    let plan = compose(&planner, &fixture.before, &[preview]);
    assert_eq!(plan.plan.batch_coin, 4224);
    assert_eq!(plan.plan.capacity, 4);
    assert_eq!(plan.plan.recipe.coin, 1056);
    assert_eq!(plan.plan.recipe.quantity, 3);
    assert_eq!(
        plan.request_preview(&fixture.codec).unwrap().values,
        json!({"base_id":40102,"num":1})
    );
}

#[test]
fn preview_refuses_unknown_duplicate_wrong_product_and_unsupported_status() {
    let codec = codec();
    let rules = EquipmentRules::bundled().unwrap();
    for value in [
        json!({"type":0,"coin":1056,"list":[{"bid":49999,"num":1}]}),
        json!({"type":0,"coin":2112,"list":[{"bid":40102,"num":1},{"bid":40102,"num":1}]}),
        json!({"type":0,"coin":2323,"list":[{"bid":40103,"num":1}]}),
        json!({"type":0,"coin":1057,"list":[{"bid":40102,"num":1}]}),
        json!({"type":4,"coin":0,"list":[]}),
    ] {
        assert!(EquipmentPreview::from_packet(
            &codec,
            &packet(&codec, 6, 11079, value),
            40102,
            &rules,
        )
        .is_err());
    }
    for status in 1..=3 {
        let preview = EquipmentPreview::from_packet(
            &codec,
            &packet(&codec, 6, 11079, json!({"type":status,"coin":0,"list":[]})),
            40102,
            &rules,
        )
        .unwrap();
        assert!(!preview.ready);
    }
}

#[test]
fn dry_run_and_completed_daily_never_publish_compose_requests() {
    for finish in [0, 1, 2] {
        let dry = planner(None);
        let mut fixture = Fixture::new(original_items(), 2056, finish, 30);
        let preview = fixture.ready(&dry.rules, 40102);
        let result = dry.plan(Some(&fixture.before), &[preview]).unwrap();
        match result {
            Next::ReadOnly(preview) => {
                assert_eq!(preview.evidence()["mutationAuthorized"], false);
                assert_eq!(preview.evidence()["plannedItems"], 1);
            }
            other => panic!("dry run exposed {other:?}"),
        }
        if finish > 0 {
            assert!(matches!(
                execute().plan(Some(&fixture.before), &[]).unwrap(),
                Next::Idle(IdleReason::DailyReady)
            ));
        }
    }
}

#[test]
fn compose_request_is_exactly_one_original_root_and_never_one_key() {
    for root in [40102, 40202, 40302, 40402] {
        let planner = planner(Some(&json!({"dry_run":false,"base_id":root})));
        let mut fixture = Fixture::new(vec![item(1, root - 1, 999)], 1_000_000, 0, 30);
        let preview = fixture.ready(&planner.rules, root);
        let plan = compose(&planner, &fixture.before, &[preview]);
        let request = plan.request_preview(&fixture.codec).unwrap();
        assert_eq!(request.command, 11080);
        assert_eq!(request.values, json!({"base_id":root,"num":1}));
        assert_eq!(
            request.body,
            fixture.codec.encode(11080, &request.values).unwrap()
        );
        assert_eq!(request.evidence()["mutationAuthorized"], false);
        assert!(plan
            .missing_authority()
            .contains(&MissingAuthority::CompleteEquipmentInventory));
        assert!(![11081, 10406].contains(&request.command));
    }
}

#[test]
fn native_ack_is_not_independent_item_or_coin_proof() {
    let planner = execute();
    let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
    let preview = fixture.ready(&planner.rules, 40102);
    let ack = fixture.ack(1);
    let unchanged = fixture.after(original_items(), 2056, 0);
    let plan = compose(&planner, &fixture.before, &[preview]);
    let request = plan.request_preview(&fixture.codec).unwrap();
    assert!(plan
        .check_post(&fixture.codec, &request, 6, &ack, &unchanged)
        .is_err());
    assert!(plan
        .check_post(&fixture.codec, &request, 6, &ack, &fixture.before)
        .is_err());
    let wrong_command = packet(&fixture.codec, 7, 11081, json!({"result":1,"msg":"no"}));
    assert!(EquipmentAck::from_packet(&fixture.codec, &wrong_command).is_err());
    let native_ack = packet(&fixture.codec, 7, 11080, json!({"result":1,"msg":"native"}));
    for change in ["zero", "tail", "body", "data"] {
        let mut invalid = native_ack.clone();
        match change {
            "zero" => invalid.sequence = 0,
            "tail" => invalid.tail = vec![255].into(),
            "body" => invalid.body = vec![0].into(),
            "data" => invalid.data.as_mut().unwrap()["result"] = json!(true),
            _ => unreachable!(),
        }
        assert!(
            EquipmentAck::from_packet(&fixture.codec, &invalid).is_err(),
            "{change}"
        );
    }
}

#[test]
fn independent_single_item_and_coin_postfacts_stay_data_only() {
    for finish in [0, 1, 2] {
        let planner = execute();
        let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
        let preview = fixture.ready(&planner.rules, 40102);
        let ack = fixture.ack(1);
        let after = fixture.after(composed_items(), 1000, finish);
        let plan = compose(&planner, &fixture.before, &[preview]);
        let proposal = plan
            .check_post(
                &fixture.codec,
                &plan.request_preview(&fixture.codec).unwrap(),
                6,
                &ack,
                &after,
            )
            .unwrap();
        assert_eq!(
            proposal.outcome,
            if finish == 0 {
                ProposedOutcome::OneItemAndCoinObservedDailyPending
            } else {
                ProposedOutcome::OneItemAndCoinObservedDailyReady
            }
        );
        let evidence = proposal.evidence();
        assert_eq!(evidence["observedItems"]["materialBefore"], 6);
        assert_eq!(evidence["observedItems"]["materialAfter"], 3);
        assert_eq!(evidence["observedItems"]["productBefore"], 2);
        assert_eq!(evidence["observedItems"]["productAfter"], 3);
        assert_eq!(evidence["observedCoin"]["amount"], 1056);
        assert_eq!(evidence["confirmedItems"], 0);
        assert_eq!(evidence["settlementAuthorized"], false);
        assert_eq!(evidence["anotherAttemptAuthorized"], false);
        assert_eq!(proposal.missing_authority(), MISSING_AUTHORITY);
        assert!(after.bag.require_complete().is_err());
    }
}

#[test]
fn rejected_ack_requires_unchanged_inventory_daily_wallet_and_coin_history() {
    for transient_change in [false, true] {
        let planner = execute();
        let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
        let preview = fixture.ready(&planner.rules, 40102);
        let ack = fixture.ack(0);
        if transient_change {
            fixture.remember(10305, json!({"assets":[{"label":1,"val":1000}]}));
            fixture.remember(10305, json!({"assets":[{"label":1,"val":2056}]}));
        }
        let after = fixture.after(original_items(), 2056, 0);
        let plan = compose(&planner, &fixture.before, &[preview]);
        let result = plan.check_post(
            &fixture.codec,
            &plan.request_preview(&fixture.codec).unwrap(),
            6,
            &ack,
            &after,
        );
        if transient_change {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap().outcome, ProposedOutcome::RejectionObserved);
        }
    }
    for change in ["inventory", "daily", "wallet"] {
        let planner = execute();
        let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
        let preview = fixture.ready(&planner.rules, 40102);
        let ack = fixture.ack(0);
        let rows = if change == "inventory" {
            composed_items()
        } else {
            original_items()
        };
        let mut after = fixture.after(rows, 2056, u8::from(change == "daily"));
        if change == "wallet" {
            after.full_wallet.data["gold"] = json!(499);
        }
        let plan = compose(&planner, &fixture.before, &[preview]);
        assert!(
            plan.check_post(
                &fixture.codec,
                &plan.request_preview(&fixture.codec).unwrap(),
                6,
                &ack,
                &after,
            )
            .is_err(),
            "{change}"
        );
    }
    let planner = execute();
    let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
    let preview = fixture.ready(&planner.rules, 40102);
    let ack = fixture.ack(2);
    let after = fixture.after(original_items(), 2056, 0);
    let plan = compose(&planner, &fixture.before, &[preview]);
    assert_eq!(
        plan.check_post(
            &fixture.codec,
            &plan.request_preview(&fixture.codec).unwrap(),
            6,
            &ack,
            &after,
        )
        .unwrap_err(),
        EquipmentError::UnknownResult
    );
}

#[test]
fn postfacts_refuse_wrong_identity_day_window_delta_metadata_and_cost() {
    for change in [
        "identity",
        "day",
        "stale-role",
        "stale-bag",
        "material",
        "product",
        "unrelated",
        "metadata",
        "coin",
        "protected-wallet",
        "request-root",
        "request-num",
        "request-body",
        "wire",
        "daily-target",
        "daily-metadata",
        "gross-refund",
    ] {
        let planner = execute();
        let mut fixture = Fixture::new(original_items(), 2056, 0, 30);
        let preview = fixture.ready(&planner.rules, 40102);
        let ack = fixture.ack(1);
        if change == "gross-refund" {
            fixture.remember(10305, json!({"assets":[{"label":1,"val":0}]}));
            fixture.remember(10305, json!({"assets":[{"label":1,"val":1000}]}));
        }
        let mut rows = composed_items();
        match change {
            "material" => rows[0]["quantity"] = json!(2),
            "product" => rows[1]["quantity"] = json!(4),
            "unrelated" => rows[2]["quantity"] = json!(8),
            "metadata" => rows[0]["enchant"] = json!(99),
            _ => {}
        }
        let mut after = fixture.after(rows, if change == "coin" { 1001 } else { 1000 }, 1);
        match change {
            "identity" => after.selected.rid += 1,
            "day" => after.original_day += 1,
            "stale-role" => after.native_role.sequence = ack.full.sequence,
            "stale-bag" => {
                let frames = frames(&fixture.codec, 0, composed_items(), 1000, 1, 30);
                let mut collection = EquipmentCollection::begin(fixture.nonce, 2, 7);
                collection.push(&fixture.codec, &frames[2]).unwrap();
                after.bag = collection.finish(3, 7, true, Instant::now()).unwrap();
            }
            "protected-wallet" => after.full_wallet.data["gold"] = json!(499),
            "daily-target" => after.objective["progress"][0]["target"] = json!(1),
            "daily-metadata" => after.objective["accept_time"] = json!(13),
            _ => {}
        }
        let plan = compose(&planner, &fixture.before, &[preview]);
        let mut request = plan.request_preview(&fixture.codec).unwrap();
        match change {
            "request-root" => request.values["base_id"] = json!(40202),
            "request-num" => request.values["num"] = json!(2),
            "request-body" => request.body.push(255),
            _ => {}
        }
        assert!(
            plan.check_post(
                &fixture.codec,
                &request,
                if change == "wire" { 7 } else { 6 },
                &ack,
                &after,
            )
            .is_err(),
            "{change}"
        );
    }
}
