use super::*;
use crate::codec;
fn packet(command: u16, value: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let data = codec.decode(command, &body).unwrap().data;
    Packet {
        sequence: 1,
        command,
        body: body.into(),
        data: Some(data),
        tail: Vec::new().into(),
    }
}
fn roster(rows: Value) -> Packet {
    packet(
        11025,
        json!({"sort_type":0,"num":1000,"buy_num":0,"partners":rows}),
    )
}
#[test]
fn positive_observed_bids_use_instance_ids_and_prefer_10512_without_completeness_claim() {
    let packet = roster(json!([{"partner_id":42,"bid":10512},{"partner_id":43,"bid":10503}]));
    let roster = Roster::observe(Codec::bundled().unwrap(), &[packet]).unwrap();
    assert_eq!(roster.select(0).unwrap(), Some((10512, 42)));
    assert_eq!(roster.select(10503).unwrap(), Some((10503, 43)));
    assert_eq!(roster.select(50512).unwrap(), Some((10512, 42)));
}
#[test]
fn empty_partial_and_ineligible_roster_do_not_prove_absent_ownership() {
    for rows in [json!([]), json!([{"partner_id":1,"bid":1}])] {
        let roster = Roster::observe(Codec::bundled().unwrap(), &[roster(rows)]).unwrap();
        assert_eq!(roster.select(0).unwrap(), None);
    }
    let frames = [
        roster(json!([])),
        roster(json!([{"partner_id":42,"bid":10512}])),
    ];
    assert_eq!(
        Roster::observe(Codec::bundled().unwrap(), &frames)
            .unwrap()
            .select(0)
            .unwrap(),
        Some((10512, 42))
    );
}
#[test]
fn duplicate_instances_and_zero_native_identity_refuse_but_same_bid_instances_are_valid() {
    for rows in [
        json!([{"partner_id":42,"bid":10512},{"partner_id":42,"bid":10503}]),
        json!([{"partner_id":0,"bid":10512}]),
        json!([{"partner_id":42,"bid":0}]),
    ] {
        assert!(Roster::observe(Codec::bundled().unwrap(), &[roster(rows)]).is_err());
    }
    assert!(Roster::observe(
        Codec::bundled().unwrap(),
        &[roster(json!([
        {"partner_id":42,"bid":10512},{"partner_id":43,"bid":10512}]))]
    )
    .is_ok());
}
#[test]
fn raw_tail_partial_cursor_and_changed_native_schema_refuse() {
    let original = roster(json!([{"partner_id":42,"bid":10512}]));
    for fault in ["tail", "raw", "body", "cursor"] {
        let mut packet = original.clone();
        match fault {
            "tail" => packet.tail = vec![0].into(),
            "raw" => packet.data.as_mut().unwrap()["num"] = json!(3),
            "body" => packet.body = vec![0].into(),
            _ => packet.sequence = 0,
        }
        assert!(native(Codec::bundled().unwrap(), &packet, 11025).is_err());
    }
    let mut schema: Value = serde_json::from_str(crate::PROTOCOL).unwrap();
    schema["recv"]["11027"][0]["type"] = json!("uint16");
    let codec = Codec::new(&schema.to_string()).unwrap();
    assert!(native(&codec, &original, 11025).is_err());
}
