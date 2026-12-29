use super::*;
use crate::{
    assets::{CoinTracker, SessionNonce},
    codec::{encode_fields, Field},
    inventory::{EquipmentCollection, EquipmentCompleteness},
};
use std::time::Instant;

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
        name: "equipment-fixture".into(),
        level: 30,
    }
}

fn role_packet(codec: &Codec, sequence: u64, level: u16) -> Packet {
    let mut value = zero_fields(&codec.schema.recv["10301"]);
    value["rid"] = json!(selected().rid);
    value["srv_id"] = json!(selected().server_id);
    value["name"] = json!(selected().name);
    value["lev"] = json!(level);
    packet(codec, sequence, 10301, value)
}

fn level(codec: &Codec, native_level: u16) -> NativeLevel {
    NativeLevel::parse(codec, &role_packet(codec, 2, native_level), &selected()).unwrap()
}

fn quest_row(id: u32, finish: u8) -> Value {
    json!({"id":id,"finish":finish,"accept_time":12,"progress":[{
        "id":-3,"finish":u8::from(finish>0),"target":0,"target_val":1,
        "value":u32::from(finish>0),"ext_data":[{"key":2,"value":7},{"key":1,"value":8}]
    }]})
}

fn daily(codec: &Codec, finish: u8) -> NativeDaily {
    NativeDaily::parse(
        codec,
        &packet(
            codec,
            3,
            10400,
            json!({
                "quest_list":[quest_row(90001, 0),quest_row(DAILY_QUEST, finish)]
            }),
        ),
    )
    .unwrap()
}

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

fn bag(codec: &Codec, nonce: SessionNonce, rows: Vec<Value>) -> EquipmentInspection {
    bag_at(codec, nonce, 10, rows)
}

fn bag_at(
    codec: &Codec,
    nonce: SessionNonce,
    request_cursor: u64,
    rows: Vec<Value>,
) -> EquipmentInspection {
    let cursor = request_cursor + 1;
    let mut collection = EquipmentCollection::begin(nonce, request_cursor, 7);
    collection
        .push(
            codec,
            &packet(
                codec,
                cursor,
                10501,
                json!({
                    "volume":100,"open_times":0,"item_list":rows
                }),
            ),
        )
        .unwrap();
    collection.finish(cursor, 7, true, Instant::now()).unwrap()
}

fn coins(codec: &Codec, nonce: SessionNonce, amount: u32) -> CoinSnapshot {
    let mut value = zero_fields(&codec.schema.recv["10302"]);
    value["coin"] = json!(amount);
    let mut tracker = CoinTracker::new(nonce);
    tracker.remember(codec, &packet(codec, 1, 10302, value), Instant::now());
    tracker.snapshot()
}

fn preview(codec: &Codec, contract: &EquipmentContract, root: u32, value: Value) -> NativePreview {
    NativePreview::parse(codec, &packet(codec, 20, 11079, value), root, contract).unwrap()
}

fn ready_preview(codec: &Codec, contract: &EquipmentContract, root: u32) -> NativePreview {
    preview(
        codec,
        contract,
        root,
        json!({"type":0,"coin":1056,"list":[{"bid":root,"num":1}]}),
    )
}

#[test]
fn complete_contract_retains_all64_recipes_four_roots_and_separate_unlocks() {
    let contract = EquipmentContract::bundled().unwrap();
    assert_eq!(contract.recipe_count(), 64);
    assert_eq!(contract.roots(), [40102, 40202, 40302, 40402]);
    assert_eq!(contract.forge_level(), 5);
    assert_eq!(contract.quest_level(), 30);
    assert_eq!(contract.revision().len(), 64);
    for id in contract.roots() {
        assert_eq!(contract.recipes[&id].coin, 1056);
        assert_eq!(contract.recipes[&id].quantity, 3);
        assert_eq!(contract.recipes[&id].material + 1, id);
    }
}

#[test]
fn contract_byte_pin_refuses_changed_or_missing_public_source() {
    assert!(EquipmentContract::from_pinned("{}").is_err());
    assert!(EquipmentContract::from_pinned(&RULES.replacen("1056", "1057", 1)).is_err());
}

#[test]
fn full_recipe_graph_refuses_missing_duplicate_cross_chain_and_unknown_successors() {
    let original: Value = serde_json::from_str(RULES).unwrap();
    for change in [
        "missing",
        "duplicate",
        "cross",
        "next",
        "group",
        "root-order",
        "type-bool",
    ] {
        let mut value = original.clone();
        match change {
            "missing" => {
                value["equipment"]["recipes"].as_array_mut().unwrap().pop();
            }
            "duplicate" => {
                value["equipment"]["recipes"][1] = value["equipment"]["recipes"][0].clone();
            }
            "cross" => value["equipment"]["recipes"][1]["material"] = json!(40202),
            "next" => value["equipment"]["recipes"][0]["next"] = json!(49999),
            "group" => value["equipment"]["groups"][1]["products"][0] = json!(40102),
            "root-order" => value["equipment"]["roots"]
                .as_array_mut()
                .unwrap()
                .reverse(),
            "type-bool" => value["equipment"]["recipes"][0]["type"] = json!(true),
            _ => unreachable!(),
        }
        assert!(EquipmentContract::from_export(&value).is_err(), "{change}");
    }
}

#[test]
fn contract_refuses_changed_cost_material_commands_daily_or_activation() {
    let original: Value = serde_json::from_str(RULES).unwrap();
    for change in [
        "coin",
        "quantity",
        "material",
        "command",
        "submit",
        "prohibited",
        "forge",
        "quest",
        "vip",
    ] {
        let mut value = original.clone();
        match change {
            "coin" => value["equipment"]["recipes"][0]["coin"] = json!(1057),
            "quantity" => value["equipment"]["recipes"][0]["quantity"] = json!(4),
            "material" => value["equipment"]["recipes"][0]["material"] = json!(40201),
            "command" => value["equipment"]["composeCommand"] = json!(11081),
            "submit" => value["equipment"]["submitQuest"] = json!(true),
            "prohibited" => value["equipment"]["prohibitedCommands"] = json!([]),
            "forge" => value["forge"]["activation"]["level"] = json!(30),
            "quest" => value["quests"]["90024"]["lev"] = json!(5),
            "vip" => value["forge"]["allSynthesisVipGateAppliesToSingle"] = json!(true),
            _ => unreachable!(),
        }
        assert!(EquipmentContract::from_export(&value).is_err(), "{change}");
    }
}

#[test]
fn saved_zero_bounds_remain_idle_before_target_membership_or_any_native_read() {
    let contract = EquipmentContract::bundled().unwrap();
    for saved in [
        json!({"num":0}),
        json!({"times":0}),
        json!({"num":0,"times":0}),
        json!({"num":0,"base_id":40103}),
        json!({"times":0,"base_id":u32::MAX}),
    ] {
        let planner = Planner::from_saved(Some(&saved), &contract).unwrap();
        assert!(!planner.initial_read_required());
        assert!(planner.candidate_roots().is_empty());
    }
}

#[test]
fn zero_does_not_hide_bool_bulk_one_key_or_scalar_errors() {
    let contract = EquipmentContract::bundled().unwrap();
    for saved in [
        json!({"num":0,"times":2}),
        json!({"times":0,"num":2}),
        json!({"num":0,"one_key":true}),
        json!({"num":0,"base_id":true}),
        json!({"num":0,"dry_run":1}),
        json!({"times":0,"one_key":null}),
        json!({"base_id":40103}),
        json!({"num":1.0}),
        json!({"times":false}),
        json!({"base_id":-1}),
        json!(null),
    ] {
        assert!(
            Planner::from_saved(Some(&saved), &contract).is_err(),
            "{saved}"
        );
    }
}

#[test]
fn standalone_defaults_and_explicit_daily_profile_do_not_change_one_another() {
    let contract = EquipmentContract::bundled().unwrap();
    let standalone = Planner::from_saved(None, &contract).unwrap();
    let daily = Planner::from_saved(
        Some(&json!({
            "dry_run":false,"base_id":0,"num":1,"times":1,"one_key":false
        })),
        &contract,
    )
    .unwrap();
    assert!(standalone.dry_run());
    assert!(!daily.dry_run());
    assert!(standalone.initial_read_required() && daily.initial_read_required());
    assert_eq!(standalone.candidate_roots(), daily.candidate_roots());
}

#[test]
fn all_four_explicit_roots_never_fall_back_or_admit_high_tiers() {
    let contract = EquipmentContract::bundled().unwrap();
    for root in [40102, 40202, 40302, 40402] {
        let planner = Planner::from_saved(Some(&json!({"base_id":root})), &contract).unwrap();
        assert_eq!(planner.candidate_roots(), [root]);
    }
    for root in [u32::MAX, 40101, 40103, 40417] {
        assert!(Planner::from_saved(Some(&json!({"base_id":root})), &contract).is_err());
    }
}

#[test]
fn every_root_observed_plan_pins_its_own_exact_material_and_single_cost() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let level = level(&codec, 30);
    let daily = daily(&codec, 0);
    for root in contract.roots() {
        let planner = Planner::from_saved(Some(&json!({"base_id":root})), &contract).unwrap();
        let nonce = SessionNonce::generate();
        let bag = bag(&codec, nonce, vec![item(1, root - 1, 3)]);
        let coin = coins(&codec, nonce, 1056);
        let plan = planner
            .observe_plan(
                &level,
                &daily,
                &bag,
                &coin,
                ready_preview(&codec, &contract, root),
            )
            .unwrap();
        assert_eq!(plan.root(), root);
        assert_eq!(plan.material(), root - 1);
        assert_eq!(plan.material_quantity(), 3);
        assert_eq!(plan.single_coin(), 1056);
        assert!(plan.require_consumption_ready().is_err());
    }
}

#[test]
fn automatic_order_is_cheapest_native_root_order_and_missing_material_does_not_escalate() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let original = bag(
        &codec,
        nonce,
        vec![
            item(1, 40101, 3),
            item(2, 40201, 2),
            item(3, 40301, 6),
            item(4, 40401, 3),
            item(5, 40102, 999),
        ],
    );
    let coin = coins(&codec, nonce, 1056);
    assert_eq!(
        planner
            .preview_requests(&original, &coin)
            .unwrap()
            .iter()
            .map(PreviewRequest::root)
            .collect::<Vec<_>>(),
        [40102, 40302, 40402]
    );
    let high_only = bag(&codec, nonce, vec![item(10, 40102, 999)]);
    assert!(planner
        .preview_requests(&high_only, &coin)
        .unwrap()
        .is_empty());
}

#[test]
fn exact_coin_affordability_accepts_equality_and_refuses_one_below() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let original = bag(&codec, nonce, vec![item(1, 40101, 3)]);
    for (amount, expected) in [(1055, 0), (1056, 1), (1057, 1)] {
        assert_eq!(
            planner
                .preview_requests(&original, &coins(&codec, nonce, amount))
                .unwrap()
                .len(),
            expected
        );
    }
}

#[test]
fn missing_or_invalid_coin_baseline_never_uses_diamond_balances_as_coin() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let bag = bag(&codec, nonce, vec![item(1, 40101, 3)]);
    let mut tracker = CoinTracker::new(nonce);
    tracker.remember(
        &codec,
        &packet(
            &codec,
            1,
            10305,
            json!({
                "assets":[{"label":3,"val":100000},{"label":4,"val":100000}]
            }),
        ),
        Instant::now(),
    );
    assert_eq!(
        planner
            .preview_requests(&bag, &tracker.snapshot())
            .unwrap_err(),
        Error::Coin
    );
    let mut full = zero_fields(&codec.schema.recv["10302"]);
    full["coin"] = json!(1056);
    tracker.remember(&codec, &packet(&codec, 2, 10302, full), Instant::now());
    let mut malformed = packet(&codec, 3, 10305, json!({"assets":[{"label":1,"val":1056}]}));
    malformed.tail = vec![255].into();
    tracker.remember(&codec, &malformed, Instant::now());
    assert_eq!(
        planner
            .preview_requests(&bag, &tracker.snapshot())
            .unwrap_err(),
        Error::Coin
    );
}

#[test]
fn native_ready_daily_is_idle_only_for_nonpreview_and_never_needs_another_item() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let execute = Planner::from_saved(Some(&json!({"dry_run":false})), &contract).unwrap();
    let dry = Planner::from_saved(None, &contract).unwrap();
    let level = level(&codec, 30);
    for finish in [1, 2] {
        let daily = daily(&codec, finish);
        assert_eq!(
            execute.after_daily(&level, &daily).unwrap(),
            DailyDisposition::ReadyWithoutConsumption
        );
        assert_eq!(
            dry.after_daily(&level, &daily).unwrap(),
            DailyDisposition::Inspect
        );
    }
}

#[test]
fn daily_and_forge_levels_are_native_and_not_replaced_by_vip_or_preview() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let daily = daily(&codec, 0);
    for value in [0, 4, 5, 29] {
        assert_eq!(
            planner
                .after_daily(&level(&codec, value), &daily)
                .unwrap_err(),
            Error::Level
        );
    }
    assert_eq!(
        planner.after_daily(&level(&codec, 30), &daily).unwrap(),
        DailyDisposition::Inspect
    );
}

#[test]
fn full_native_role_retains_metadata_and_requires_exact_rid_server_and_name() {
    let codec = codec();
    let original = role_packet(&codec, 2, 31);
    let level = NativeLevel::parse(&codec, &original, &selected()).unwrap();
    assert_eq!(level.level(), 31);
    assert_eq!(level.fact().data(), original.data.as_ref().unwrap());
    for (field, value) in [
        ("rid", json!(18)),
        ("srv_id", json!("fixture_2")),
        ("name", json!("other")),
    ] {
        let mut body = original.data.clone().unwrap();
        body[field] = value;
        assert_eq!(
            NativeLevel::parse(&codec, &packet(&codec, 2, 10301, body), &selected()).unwrap_err(),
            Error::Role
        );
    }
}

#[test]
fn daily_parser_rejects_missing_duplicate_malformed_and_unknown90024_status() {
    let codec = codec();
    for rows in [
        json!([]),
        json!([quest_row(90001, 0)]),
        json!([quest_row(90024, 0), quest_row(90024, 0)]),
        json!([quest_row(90024, 3)]),
        json!([quest_row(0, 0), quest_row(90024, 0)]),
        json!([
            quest_row(90001, 0),
            quest_row(90001, 0),
            quest_row(90024, 0)
        ]),
    ] {
        assert!(NativeDaily::parse(
            &codec,
            &packet(&codec, 3, 10400, json!({"quest_list":rows}))
        )
        .is_err());
    }
}

#[test]
fn daily_parser_preserves_all_native_fields_and_signed_progress_order() {
    let codec = codec();
    let value = json!({"quest_list":[quest_row(90024,0),quest_row(90001,1)]});
    let packet = packet(&codec, 3, 10400, value);
    let daily = NativeDaily::parse(&codec, &packet).unwrap();
    assert_eq!(daily.fact().data(), packet.data.as_ref().unwrap());
    assert_eq!(daily.row.progress[0].id, -3);
    assert_eq!(
        daily.row.progress[0]
            .ext_data
            .iter()
            .map(|row| row.key)
            .collect::<Vec<_>>(),
        [2, 1]
    );
    for change in ["progress-duplicate", "progress-finish", "extra-duplicate"] {
        let mut bad = packet.data.clone().unwrap();
        let progress = &mut bad["quest_list"][0]["progress"];
        match change {
            "progress-duplicate" => {
                let old = progress[0].clone();
                progress.as_array_mut().unwrap().push(old);
            }
            "progress-finish" => progress[0]["finish"] = json!(2),
            "extra-duplicate" => {
                let old = progress[0]["ext_data"][0].clone();
                progress[0]["ext_data"].as_array_mut().unwrap().push(old);
            }
            _ => unreachable!(),
        }
        assert!(NativeDaily::parse(&codec, &self::packet(&codec, 4, 10400, bad)).is_err());
    }
}

#[test]
fn whole_batch4224_is_not_a_single_item_charge_or_request_quantity() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let original = bag(&codec, nonce, vec![item(1, 40101, 12)]);
    let coin = coins(&codec, nonce, 1056);
    let level = level(&codec, 30);
    let daily = daily(&codec, 0);
    let preview = preview(
        &codec,
        &contract,
        40102,
        json!({
            "type":0,"coin":4224,"list":[{"bid":40102,"num":4}]
        }),
    );
    let observed = planner
        .observe_plan(&level, &daily, &original, &coin, preview)
        .unwrap();
    assert_eq!(observed.single_coin(), 1056);
    assert_eq!(observed.material_quantity(), 3);
    assert_eq!(observed.preview_batch_coin(), 4224);
    assert_eq!(observed.preview_capacity(), 4);
    let request = planner.preview_requests(&original, &coin).unwrap()[0];
    assert_eq!(request.command(), 11079);
    assert_eq!(request.values(), json!({"base_id":40102,"num":1}));
}

#[test]
fn preview_known_high_recipe_contributes_to_batch_maximum_but_never_becomes_target() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let preview = preview(
        &codec,
        &contract,
        40102,
        json!({
            "type":0,"coin":3379,"list":[{"bid":40102,"num":1},{"bid":40103,"num":1}]
        }),
    );
    assert!(preview.ready());
    assert_eq!(preview.configured_batch_maximum(), 1056 + 2323);
    let native = packet(
        &codec,
        20,
        11079,
        json!({
            "type":0,"coin":2323,"list":[{"bid":40103,"num":1}]
        }),
    );
    assert_eq!(
        NativePreview::parse(&codec, &native, 40103, &contract).unwrap_err(),
        Error::Root
    );
}

#[test]
fn preview_types0_through3_remain_distinct_and_only0_has_positive_readiness() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let expected = [
        PreviewStatus::Ready,
        PreviewStatus::Native1,
        PreviewStatus::Native2,
        PreviewStatus::Native3,
    ];
    for (kind, status) in expected.into_iter().enumerate() {
        let observed = preview(
            &codec,
            &contract,
            40102,
            json!({
                "type":kind,"coin":1056,"list":[{"bid":40102,"num":1}]
            }),
        );
        assert_eq!(observed.status(), status);
        assert_eq!(observed.ready(), kind == 0);
    }
    for kind in [1, 2, 3] {
        let unavailable = preview(
            &codec,
            &contract,
            40102,
            json!({
                "type":kind,"coin":1056,"list":[]
            }),
        );
        assert!(!unavailable.ready());
        assert_eq!(unavailable.batch_coin(), 1056);
    }
    assert!(NativePreview::parse(
        &codec,
        &packet(&codec, 20, 11079, json!({"type":4,"coin":0,"list":[]})),
        40102,
        &contract
    )
    .is_err());
}

#[test]
fn preview_duplicate_unknown_wrong_product_and_excess_batch_price_refuse() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    for value in [
        json!({"type":0,"coin":1056,"list":[{"bid":49999,"num":1}]}),
        json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1},{"bid":40102,"num":1}]}),
        json!({"type":0,"coin":2323,"list":[{"bid":40103,"num":1}]}),
        json!({"type":0,"coin":1057,"list":[{"bid":40102,"num":1}]}),
        json!({"type":1,"coin":0,"list":[{"bid":49999,"num":0}]}),
    ] {
        assert!(
            NativePreview::parse(&codec, &packet(&codec, 20, 11079, value), 40102, &contract)
                .is_err()
        );
    }
    let below = preview(
        &codec,
        &contract,
        40102,
        json!({
            "type":0,"coin":1000,"list":[{"bid":40102,"num":1}]
        }),
    );
    assert!(below.ready());
    assert_eq!(below.batch_coin(), 1000);
    assert_eq!(contract.recipes[&40102].coin, 1056);
}

#[test]
fn empty_or_zero_capacity_is_observed_unavailable_not_positive_plan() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    for value in [
        json!({"type":0,"coin":0,"list":[]}),
        json!({"type":0,"coin":0,"list":[{"bid":40102,"num":0}]}),
        json!({"type":3,"coin":0,"list":[]}),
    ] {
        assert!(!preview(&codec, &contract, 40102, value).ready());
    }
    assert!(NativePreview::parse(
        &codec,
        &packet(&codec, 20, 11079, json!({"type":0,"coin":1,"list":[]})),
        40102,
        &contract
    )
    .is_err());
}

#[test]
fn strict_native_fields_cannot_be_boolean_float_missing_unknown_or_out_of_width() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let original = packet(
        &codec,
        20,
        11079,
        json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}),
    );
    for change in [
        "bool", "float", "missing", "unknown", "u16", "u32", "negative",
    ] {
        let mut bad = original.clone();
        let value = bad.data.as_mut().unwrap();
        match change {
            "bool" => value["type"] = json!(true),
            "float" => value["coin"] = json!(1056.0),
            "missing" => {
                value.as_object_mut().unwrap().remove("coin");
            }
            "unknown" => value["unexpected"] = json!(1),
            "u16" => value["list"][0]["num"] = json!(65536),
            "u32" => value["list"][0]["bid"] = json!(u64::from(u32::MAX) + 1),
            "negative" => value["coin"] = json!(-1),
            _ => unreachable!(),
        }
        assert!(
            NativePreview::parse(&codec, &bad, 40102, &contract).is_err(),
            "{change}"
        );
    }
}

#[test]
fn all_native_parsers_refuse_foreign_commands_zero_sequence_tail_and_body_mismatch() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    for change in ["command", "sequence", "tail", "body", "data", "body-tail"] {
        let mut role = role_packet(&codec, 2, 30);
        let mut daily = packet(&codec, 3, 10400, json!({"quest_list":[quest_row(90024,0)]}));
        let mut preview = packet(
            &codec,
            20,
            11079,
            json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}),
        );
        for packet in [&mut role, &mut daily, &mut preview] {
            match change {
                "command" => packet.command = 1199,
                "sequence" => packet.sequence = 0,
                "tail" => packet.tail = vec![1].into(),
                "body" => packet.body = vec![0].into(),
                "data" => packet.data = None,
                "body-tail" => {
                    let mut body = packet.body.to_vec();
                    body.push(255);
                    packet.body = body.into();
                }
                _ => unreachable!(),
            }
        }
        assert!(
            NativeLevel::parse(&codec, &role, &selected()).is_err(),
            "{change}"
        );
        assert!(NativeDaily::parse(&codec, &daily).is_err(), "{change}");
        assert!(
            NativePreview::parse(&codec, &preview, 40102, &contract).is_err(),
            "{change}"
        );
    }
}

#[test]
fn configured_batch_sum_uses_checked_multiplication_and_addition() {
    assert_eq!(checked_batch_total([(1056, 4), (2323, 1)]).unwrap(), 6547);
    assert_eq!(
        checked_batch_total([(u64::MAX, 2)]).unwrap_err(),
        Error::Overflow
    );
    assert_eq!(
        checked_batch_total([(u64::MAX, 1), (1, 1)]).unwrap_err(),
        Error::Overflow
    );
}

#[test]
fn observed_plan_retains_whole_native_instances_supplements_and_unrelated_metadata() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let mut collection = EquipmentCollection::begin(nonce, 10, 7);
    let material = item(1, 40101, 3);
    let unrelated = item(2, 40417, 9);
    collection
        .push(
            &codec,
            &packet(
                &codec,
                11,
                10501,
                json!({
                    "volume":100,"open_times":2,"item_list":[material.clone()]
                }),
            ),
        )
        .unwrap();
    collection
        .push(
            &codec,
            &packet(
                &codec,
                12,
                10505,
                json!({
                    "item_list":[unrelated.clone()]
                }),
            ),
        )
        .unwrap();
    let bag = collection.finish(12, 7, true, Instant::now()).unwrap();
    let coin = coins(&codec, nonce, 1056);
    let level = level(&codec, 30);
    let daily = daily(&codec, 0);
    let observed = planner
        .observe_plan(
            &level,
            &daily,
            &bag,
            &coin,
            ready_preview(&codec, &contract, 40102),
        )
        .unwrap();
    assert!(std::ptr::eq(observed.bag(), &bag));
    assert!(std::ptr::eq(observed.coin(), &coin));
    assert_eq!(observed.bag().packets().len(), 2);
    assert_eq!(
        serde_json::to_value(&observed.bag().instances()[&1]).unwrap(),
        material
    );
    assert_eq!(
        serde_json::to_value(&observed.bag().instances()[&2]).unwrap(),
        unrelated
    );
    assert_eq!(observed.bag().header().open_times(), 2);
    assert_eq!(observed.level().level(), 30);
    assert_eq!(observed.daily().finish(), 0);
}

#[test]
fn identical_quiet_window_reads_never_become_complete_or_consumption_ready() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(Some(&json!({"dry_run":false})), &contract).unwrap();
    let nonce = SessionNonce::generate();
    let coin = coins(&codec, nonce, 1056);
    let level = level(&codec, 30);
    let daily = daily(&codec, 0);
    for request_cursor in [10, 30] {
        let bag = bag_at(&codec, nonce, request_cursor, vec![item(1, 40101, 3)]);
        assert_eq!(bag.completeness(), EquipmentCompleteness::QuietWindowOnly);
        let native = packet(
            &codec,
            50,
            11079,
            json!({
                "type":0,"coin":1056,"list":[{"bid":40102,"num":1}]
            }),
        );
        let preview = NativePreview::parse(&codec, &native, 40102, &contract).unwrap();
        let observed = planner
            .observe_plan(&level, &daily, &bag, &coin, preview)
            .unwrap();
        assert_eq!(
            observed.require_consumption_ready().unwrap_err(),
            Error::Resource(ResourceError::CompletenessUnestablished)
        );
    }
}

#[test]
fn exact_observed_item_delta_still_has_no_complete_consumption_or_cost_proof() {
    let codec = codec();
    let nonce = SessionNonce::generate();
    let before = bag_at(&codec, nonce, 10, vec![item(1, 40101, 3)]);
    let after = bag_at(&codec, nonce, 20, vec![item(2, 40102, 1)]);
    let benefit =
        crate::economic_resources::observe_equipment_delta(&before, &after, 40101, 40102, 3, 1)
            .unwrap();
    assert_eq!(benefit.material_before(), 3);
    assert_eq!(benefit.product_after(), 1);
    assert_eq!(
        benefit.require_complete().unwrap_err(),
        ResourceError::CompletenessUnestablished
    );
    let report = EquipmentReport::unknown(true);
    assert_eq!(report.confirmed_items(), 0);
    assert!(report.benefit_observed());
    assert!(report.stop_business());
}

#[test]
fn bag_and_coin_from_different_session_nonces_refuse_even_when_values_match() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let bag = bag(&codec, SessionNonce::generate(), vec![item(1, 40101, 3)]);
    let coin = coins(&codec, SessionNonce::generate(), 1056);
    assert_eq!(
        planner.preview_requests(&bag, &coin).unwrap_err(),
        Error::Resource(ResourceError::InvalidWindow)
    );
}

#[test]
fn stale_preview_cannot_be_published_as_a_later_resource_plan() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let bag = bag(&codec, nonce, vec![item(1, 40101, 3)]);
    let coin = coins(&codec, nonce, 1056);
    let level = level(&codec, 30);
    let daily = daily(&codec, 0);
    let native = packet(
        &codec,
        11,
        11079,
        json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}),
    );
    let preview = NativePreview::parse(&codec, &native, 40102, &contract).unwrap();
    assert!(matches!(
        planner.observe_plan(&level, &daily, &bag, &coin, preview),
        Err(Error::StalePreview)
    ));
}

#[test]
fn nonzero_expiration_metadata_refuses_without_inventing_stack_or_bind_eligibility() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let coin = coins(&codec, nonce, 1056);
    let level = level(&codec, 30);
    let daily = daily(&codec, 0);
    for field in ["expire_type", "expire_time"] {
        let mut material = item(1, 40101, 3);
        material[field] = json!(1);
        let bag = bag(&codec, nonce, vec![material]);
        assert!(matches!(
            planner.observe_plan(
                &level,
                &daily,
                &bag,
                &coin,
                ready_preview(&codec, &contract, 40102)
            ),
            Err(Error::Resource(ResourceError::EligibilityUnestablished))
        ));
    }
    let mut material = item(1, 40101, 3);
    material["bind"] = json!(1);
    material["pos"] = json!(37);
    let bag = bag(&codec, nonce, vec![material]);
    let observed = planner
        .observe_plan(
            &level,
            &daily,
            &bag,
            &coin,
            ready_preview(&codec, &contract, 40102),
        )
        .unwrap();
    assert!(observed.require_consumption_ready().is_err());
}

#[test]
fn selected_root_plan_cannot_be_retargeted_to_another_available_root() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(Some(&json!({"base_id":40402})), &contract).unwrap();
    let nonce = SessionNonce::generate();
    let bag = bag(&codec, nonce, vec![item(1, 40101, 3), item(2, 40401, 3)]);
    let coin = coins(&codec, nonce, 1056);
    assert!(matches!(
        planner.observe_plan(
            &level(&codec, 30),
            &daily(&codec, 0),
            &bag,
            &coin,
            ready_preview(&codec, &contract, 40102)
        ),
        Err(Error::Root)
    ));
}

#[test]
fn report_unknown_keeps_item_benefit_separate_from_confirmed_cost_and_count() {
    for benefit in [false, true] {
        let report = EquipmentReport::unknown(benefit);
        assert_eq!(report.state(), ReportState::Unknown);
        assert_eq!(report.confirmed_items(), 0);
        assert_eq!(report.benefit_observed(), benefit);
        assert!(report.stop_business());
    }
    let preview = EquipmentReport::not_attempted();
    assert_eq!(preview.state(), ReportState::NotAttempted);
    assert_eq!(preview.confirmed_items(), 0);
}

#[test]
fn report_preserves_settled_one_item_when_later_daily_missing_malformed_or_incomplete() {
    let codec = codec();
    // Test-only modeled settlement; production deliberately has no constructor.
    let settled = SettledItemFact {
        root: 40102,
        action_id: "settled-fixture".into(),
    };
    let incomplete = daily(&codec, 0);
    for later in [Ok(&incomplete), Err(Error::Daily), Err(Error::Native)] {
        let report = EquipmentReport::after_settled_item(&settled, later);
        assert_eq!(report.state(), ReportState::ItemSettledDailyFailed);
        assert_eq!(report.confirmed_items(), 1);
        assert!(report.benefit_observed());
        assert!(report.stop_business());
        assert_eq!(report.action_id.as_deref(), Some("settled-fixture"));
    }
}

#[test]
fn report_ready_followup_never_inflates_one_item_with_the_daily_reward() {
    let codec = codec();
    let settled = SettledItemFact {
        root: 40402,
        action_id: "settled-fixture".into(),
    };
    for finish in [1, 2] {
        let daily = daily(&codec, finish);
        let report = EquipmentReport::after_settled_item(&settled, Ok(&daily));
        assert_eq!(report.state(), ReportState::ItemSettledDailyReady);
        assert_eq!(report.confirmed_items(), 1);
        assert!(!report.stop_business());
    }
}

#[test]
fn only_readonly_single_root_preview_requests_exist_in_this_planner() {
    let codec = codec();
    let contract = EquipmentContract::bundled().unwrap();
    let planner = Planner::from_saved(None, &contract).unwrap();
    let nonce = SessionNonce::generate();
    let bag = bag(
        &codec,
        nonce,
        vec![
            item(1, 40101, 3),
            item(2, 40201, 3),
            item(3, 40301, 3),
            item(4, 40401, 3),
        ],
    );
    let coin = coins(&codec, nonce, 1056);
    let requests = planner.preview_requests(&bag, &coin).unwrap();
    assert_eq!(requests.len(), 4);
    for request in requests {
        assert_eq!(request.command(), 11079);
        assert_eq!(request.values(), json!({"base_id":request.root(),"num":1}));
        assert!(![11080, 11081, 10406].contains(&request.command()));
    }
}
