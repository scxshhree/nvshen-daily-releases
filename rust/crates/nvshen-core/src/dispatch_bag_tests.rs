use super::*;
use crate::codec;

fn instance(id: u32, bid: u32, quantity: u32) -> Value {
    json!({
        "id":id,"base_id":bid,"bind":1,"quantity":quantity,"pos":12,
        "expire_type":0,"expire_time":0,"main_attr":[{"attr_id":4,"attr_val":9}],
        "enchant":7,"attr":[{"attr_id":2,"attr_val":5}],
        "extra_attr":[{"attr_id":8,"attr_val":3}],"score":51,"all_score":67,
        "extra":[{"extra_k":4,"extra_v":6}]
    })
}

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence, command, body: body.into(), data: Some(decoded.data), tail: decoded.tail.into(),
    }
}

fn page(rows: Vec<Value>) -> Page {
    let codec = Codec::bundled().unwrap();
    let mut collection = PageCollection::new();
    collection.push(codec, &packet(codec, 1, 10500,
        json!({"volume":999,"open_times":2,"item_list":rows}))).unwrap();
    collection.finish().unwrap()
}

fn update(codec: &Codec, sequence: u64, value: Value) -> Packet {
    let mut value = value.as_object().unwrap().clone();
    value.insert("storage".into(), json!(1));
    value.insert("gemstones".into(), json!([]));
    value.insert("holy_eqm_attr".into(), json!([]));
    packet(codec, sequence, 10512, json!({"item_list":[Value::Object(value)]}))
}

#[test]
fn ordinary_schema_keeps_every_instance_field_and_supplement() {
    let codec = Codec::bundled().unwrap();
    let mut collection = PageCollection::new();
    let original = instance(1, TICKET_BID, 3);
    let extra = instance(2, 216001, 15);
    let base = packet(codec, 1, 10500,
        json!({"volume":999,"open_times":2,"item_list":[original.clone()]}));
    let supplement = packet(codec, 2, 10504,
        json!({"item_list":[original.clone(),extra.clone()]}));
    collection.push(codec, &base).unwrap();
    collection.push(codec, &supplement).unwrap();
    let page = collection.finish().unwrap();
    assert_eq!(page.instances.len(), 2);
    assert_eq!(serde_json::to_value(&page.instances[&1]).unwrap(), original);
    assert_eq!(serde_json::to_value(&page.instances[&2]).unwrap(), extra);
    assert!(original_packet(&page.frames[0], &base));
    assert!(original_packet(&page.frames[1], &supplement));
    assert_eq!(page.completeness(), Completeness::QuietWindowOnly);
    assert_eq!(page.require_complete(),
        Err(BagError::Prerequisite(MissingFact::ProtocolCompleteOrdinaryBag)));
}

#[test]
fn equipment_pages_or_supplements_never_substitute_for_ordinary_inventory() {
    let codec = Codec::bundled().unwrap();
    for command in [10501,10502,10503,10505] {
        let mut collection = PageCollection::new();
        let value = if command == 10505 { json!({"item_list":[]}) } else {
            json!({"volume":999,"open_times":0,"item_list":[]})
        };
        assert_eq!(collection.push(codec, &packet(codec,1,command,value)),
            Err(BagError::Packet));
        assert!(collection.finish().is_err());
    }
}

#[test]
fn duplicate_base_early_or_duplicate_supplement_and_conflicts_are_sticky() {
    let codec = Codec::bundled().unwrap();
    for fault in ["early","base","extra","conflict","duplicateRow"] {
        let mut collection = PageCollection::new();
        if fault == "early" {
            assert!(collection.push(codec,&packet(codec,1,10504,json!({"item_list":[]}))).is_err());
        } else {
            collection.push(codec,&packet(codec,1,10500,
                json!({"volume":999,"open_times":0,"item_list":[instance(1,10002,3)]}))).unwrap();
            let extra = packet(codec,2,10504,json!({"item_list":[instance(2,10004,9)]}));
            let bad = match fault {
                "base" => packet(codec,2,10500,
                    json!({"volume":999,"open_times":0,"item_list":[]})),
                "conflict" => packet(codec,2,10504,
                    json!({"item_list":[instance(1,10002,2)]})),
                "duplicateRow" => packet(codec,2,10504,
                    json!({"item_list":[instance(2,10004,1),instance(2,10004,1)]})),
                _ => {
                    collection.push(codec,&extra).unwrap();
                    let mut repeated = extra;
                    repeated.sequence = 3;
                    repeated
                }
            };
            assert!(collection.push(codec,&bad).is_err(), "{fault}");
        }
        assert!(collection.finish().is_err(), "{fault}");
    }
}

#[test]
fn malformed_body_tail_decoded_data_and_ordinary_schema_drift_refuse() {
    for fault in ["body","tail","data","schema","requestSchema"] {
        let mut codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut packet = packet(&codec,1,10500,
            json!({"volume":999,"open_times":0,"item_list":[instance(1,10002,3)]}));
        match fault {
            "body" => packet.body = vec![0].into(),
            "tail" => packet.tail = vec![0].into(),
            "data" => packet.data.as_mut().unwrap()["item_list"][0]["quantity"] = json!(2),
            "schema" => codec.schema.recv.get_mut("10504").unwrap().clear(),
            _ => codec.schema.send.get_mut("10500").unwrap().push(crate::codec::Field {
                name:"injected".into(),kind:"uint8".into(),fields:vec![],
            }),
        }
        let mut collection = PageCollection::new();
        assert!(collection.push(&codec,&packet).is_err(), "{fault}");
        assert!(collection.finish().is_err());
    }
}

#[test]
fn mandatory_fields_native_bounds_unknown_fields_and_zero_identity_are_rejected() {
    for (key, value) in [
        ("id",json!(0)),("base_id",json!(0)),("quantity",json!(0)),
        ("bind",json!(256)),("pos",json!(65536)),("expire_type",json!(256)),
        ("extra",json!([{"extra_k":1,"extra_v":2,"unknown":0}])),
    ] {
        let mut row = instance(1,10002,3);
        row[key] = value;
        let parsed = serde_json::from_value::<OrdinaryInstance>(row);
        assert!(parsed.is_err() || parsed.unwrap().validate(false).is_err(), "{key}");
    }
    let mut missing = instance(1,10002,3);
    missing.as_object_mut().unwrap().remove("enchant");
    assert!(serde_json::from_value::<OrdinaryInstance>(missing).is_err());
    let mut equipment = instance(1,10002,3);
    equipment["gemstones"] = json!([]);
    assert!(serde_json::from_value::<OrdinaryInstance>(equipment).is_err());
}

#[test]
fn exact_ticket_update_retains_identity_metadata_and_no_unrelated_loss() {
    let codec = Codec::bundled().unwrap();
    let before = page(vec![instance(1,10002,3),instance(2,10004,9)]);
    let after = page(vec![instance(1,10002,2),instance(2,10004,9)]);
    let mut chain = DeltaChain::new(&before,ActionKind::TicketRefresh);
    chain.apply(codec,&update(codec,5,instance(1,10002,2))).unwrap();
    let fact = chain.finish(&before,&after).unwrap();
    assert_eq!((fact.before,fact.after,fact.instance,fact.decrease_cursor),
        (3,2,Some(1),Some(5)));
}

#[test]
fn exact_last_ticket_delete_or_zero_update_are_supported_without_instance_relabeling() {
    let codec = Codec::bundled().unwrap();
    for zero_update in [false,true] {
        let before = page(vec![instance(1,10002,1),instance(2,10004,9)]);
        let after = page(vec![instance(2,10004,9)]);
        let mut chain = DeltaChain::new(&before,ActionKind::TicketRefresh);
        let mutation = if zero_update { update(codec,5,instance(1,10002,0)) } else {
            packet(codec,5,10511,json!({"item_list":[{"storage":1,"id":1,"pos":12}]}))
        };
        chain.apply(codec,&mutation).unwrap();
        let fact = chain.finish(&before,&after).unwrap();
        assert_eq!((fact.before,fact.after,fact.instance),(1,0,Some(1)));
    }
}

#[test]
fn free_paid_and_assignment_require_no_ticket_use() {
    let codec = Codec::bundled().unwrap();
    for kind in [ActionKind::FreeRefresh,ActionKind::DiamondRefresh30,ActionKind::Assignment] {
        let before = page(vec![instance(1,10002,3),instance(2,10004,9)]);
        let same = page(vec![instance(1,10002,3),instance(2,10004,9)]);
        let fact = DeltaChain::new(&before,kind).finish(&before,&same).unwrap();
        assert_eq!((fact.before,fact.after,fact.instance),(3,3,None));
        let mut changed = DeltaChain::new(&before,kind);
        assert_eq!(changed.apply(codec,&update(codec,5,instance(1,10002,2))),
            Err(BagError::Delta));
    }
}

#[test]
fn endpoint_only_or_counter_hint_cannot_replace_a_native_ticket_decrease() {
    let before = page(vec![instance(1,10002,3)]);
    let after = page(vec![instance(1,10002,2)]);
    assert!(DeltaChain::new(&before,ActionKind::TicketRefresh).finish(&before,&after).is_err());
    let same = page(vec![instance(1,10002,3)]);
    assert!(DeltaChain::new(&before,ActionKind::TicketRefresh).finish(&before,&same).is_err());
}

#[test]
fn unrelated_loss_gain_stack_split_metadata_drift_and_header_change_refuse() {
    let codec = Codec::bundled().unwrap();
    for fault in ["loss","gain","split","metadata","header"] {
        let before = page(vec![instance(1,10002,3),instance(2,10004,9)]);
        let mut after = page(vec![instance(1,10002,2),instance(2,10004,9)]);
        match fault {
            "loss" => after.instances.get_mut(&2).unwrap().quantity = 8,
            "gain" => after.instances.get_mut(&2).unwrap().quantity = 10,
            "split" => {
                after.instances.get_mut(&1).unwrap().quantity = 1;
                let row: OrdinaryInstance = serde_json::from_value(instance(3,10002,1)).unwrap();
                after.instances.insert(3,row);
            }
            "metadata" => after.instances.get_mut(&1).unwrap().bind = 0,
            _ => after.header.open_times += 1,
        }
        let mut chain = DeltaChain::new(&before,ActionKind::TicketRefresh);
        chain.apply(codec,&update(codec,5,instance(1,10002,2))).unwrap();
        assert!(chain.finish(&before,&after).is_err(), "{fault}");
    }
}

#[test]
fn multiple_partial_or_offsetting_decreases_and_wrong_storage_refuse() {
    let codec = Codec::bundled().unwrap();
    let before = page(vec![instance(1,10002,3)]);
    for quantity in [1,3,4] {
        let mut chain = DeltaChain::new(&before,ActionKind::TicketRefresh);
        assert!(chain.apply(codec,&update(codec,5,instance(1,10002,quantity))).is_err());
    }
    let mut chain = DeltaChain::new(&before,ActionKind::TicketRefresh);
    chain.apply(codec,&update(codec,5,instance(1,10002,2))).unwrap();
    assert!(chain.apply(codec,&update(codec,6,instance(1,10002,1))).is_err());
    let mut poisoned = DeltaChain::new(&before,ActionKind::TicketRefresh);
    assert!(poisoned.apply(codec,&update(codec,5,instance(1,10002,1))).is_err());
    assert!(poisoned.apply(codec,&update(codec,6,instance(1,10002,2))).is_err());
    assert!(poisoned.finish(&before,&page(vec![instance(1,10002,2)])).is_err());
    let mut native = update(codec,5,instance(1,10002,2));
    let mut value = native.data.take().unwrap();
    value["item_list"][0]["storage"] = json!(3);
    let packet = packet(codec,5,10512,value);
    assert!(DeltaChain::new(&before,ActionKind::TicketRefresh).apply(codec,&packet).is_err());
}

#[test]
fn expiring_ticket_and_changed_expiry_or_attributes_are_not_consumption_proof() {
    let codec = Codec::bundled().unwrap();
    for fault in ["beforeExpiry","afterExpiry","attribute"] {
        let mut before_row = instance(1,10002,3);
        let mut next = instance(1,10002,2);
        match fault {
            "beforeExpiry" => {
                before_row["expire_type"] = json!(1);
                next["expire_type"] = json!(1);
            }
            "afterExpiry" => next["expire_time"] = json!(1_800_000_000u32),
            _ => next["attr"][0]["attr_val"] = json!(6),
        }
        let before = page(vec![before_row]);
        assert!(DeltaChain::new(&before,ActionKind::TicketRefresh)
            .apply(codec,&update(codec,5,next)).is_err(), "{fault}");
    }
}

#[test]
fn equal_value_packet_reencoding_is_not_original_native_frame_identity() {
    let codec = Codec::bundled().unwrap();
    let original = packet(codec,1,10500,
        json!({"volume":999,"open_times":0,"item_list":[instance(1,10002,3)]}));
    assert!(original_packet(&original,&original.clone()));
    let reconstructed = packet(codec,1,10500,original.data.clone().unwrap());
    assert!(super::super::same_packet(&original,&reconstructed));
    assert!(!original_packet(&original,&reconstructed));
}
