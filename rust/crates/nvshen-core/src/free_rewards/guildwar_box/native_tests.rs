use super::*;
use crate::codec;

fn packet(command: u16, sequence: u64, value: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(value),
        tail: Vec::new().into(),
    }
}
fn row(order: u16, rid: u32, sid: &str) -> Value {
    json!({"order":order,"rid":rid,"sid":sid,"name":"","item_id":if rid==0{0}else{3},
        "item_num":if rid==0{0}else{100}})
}
fn state(rows: Vec<Value>) -> Value {
    json!({"result":1,"end_time":1793622000u32,"status":1,"guild_war_box":rows})
}
#[test]
fn exact_role_server_owned_box_prevents_another_slot_but_other_server_does_not() {
    let codec = Codec::bundled().unwrap();
    let own = State::parse(
        codec,
        &packet(24220, 1, state(vec![row(1, 0, ""), row(2, 7, "ns_300")])),
    )
    .unwrap();
    assert_eq!(own.eligible_owner(7, "ns_300", 1793621877), None);
    assert_eq!(own.eligible_owner(7, "ns_301", 1793621877), Some(1));
}
#[test]
fn expired_ineligible_empty_and_all_owned_states_do_not_create_target() {
    for fault in ["expired", "ineligible", "empty", "owned"] {
        let mut value = state(vec![row(1, 0, "")]);
        match fault {
            "expired" => value["end_time"] = json!(1793621877),
            "ineligible" => value["status"] = json!(0),
            "empty" => value["guild_war_box"] = json!([]),
            _ => value["guild_war_box"] = json!([row(1, 8, "ns_300")]),
        }
        let value = State::parse(Codec::bundled().unwrap(), &packet(24220, 1, value)).unwrap();
        assert_eq!(value.eligible_owner(7, "ns_300", 1793621877), None);
    }
}
#[test]
fn duplicate_orders_duplicate_owner_and_missing_owner_server_refuse() {
    for rows in [
        vec![row(1, 0, ""), row(1, 0, "")],
        vec![row(1, 8, "ns_300"), row(2, 8, "ns_300")],
        vec![row(1, 8, "")],
        vec![row(1, 8, "   ")],
    ] {
        assert!(State::parse(Codec::bundled().unwrap(), &packet(24220, 1, state(rows))).is_err());
    }
}
#[test]
fn native_tail_raw_data_mismatch_partial_body_and_zero_cursor_refuse() {
    let original = packet(24220, 1, state(vec![row(1, 0, "")]));
    for fault in ["tail", "raw", "partial", "cursor"] {
        let mut bad = original.clone();
        match fault {
            "tail" => bad.tail = vec![0].into(),
            "raw" => bad.data.as_mut().unwrap()["status"] = json!(0),
            "partial" => bad.body = vec![1].into(),
            _ => bad.sequence = 0,
        }
        assert!(State::parse(Codec::bundled().unwrap(), &bad).is_err());
    }
}
#[test]
fn complete_schema_extension_or_changed_integer_width_refuses() {
    for fault in ["extension", "width"] {
        let mut schema: Value = serde_json::from_str(crate::PROTOCOL).unwrap();
        if fault == "width" {
            schema["recv"]["24220"][0]["type"] = json!("uint16");
        } else {
            schema["recv"]["24220"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name":"new","type":"uint8"}));
        }
        let codec = Codec::new(&schema.to_string()).unwrap();
        assert!(native(&codec, &packet(24220, 1, state(vec![])), 24220).is_err());
    }
}
