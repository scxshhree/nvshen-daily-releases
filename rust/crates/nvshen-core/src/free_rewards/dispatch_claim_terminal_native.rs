//! Test-only child of ORIGINAL dispatch_claim_native, not an Actor admission.
use super::*;

pub(crate) const NOW: i64 = 1_793_621_877;

pub(crate) fn packet(codec: &Codec, command: u16, value: Value, sequence: u64) -> Packet {
    let body = crate::codec::encode_fields(
        &codec.schema.recv[&command.to_string()], &value, 0,
    ).unwrap();
    Packet {
        sequence, command, body: body.into(), data: Some(value), tail: vec![].into(),
    }
}

pub(crate) fn partial(nonce: SessionNonce) -> (Quote, Settlement) {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let state = State::parse(json!({
        "free_times":0,"coin_times":3,"order_list":[
            {"order_id":1,"order_bid":10003,"status":3,"end_time":NOW-1,
                "assign_ids":[{"partner_id":101}]},
            {"order_id":2,"order_bid":10003,"status":3,"end_time":NOW-1,
                "assign_ids":[{"partner_id":102}]}
        ]
    })).unwrap();
    let quote = synthetic(state.clone(), nonce, 3);
    let claimed = BTreeSet::from([1]);
    let after_state = state.without(&claimed).unwrap();
    let after = synthetic(after_state.clone(), nonce, 5);
    let ack = packet(&codec, 23806,
        json!({"flag":1,"msg":"","order_list":[{"order_id":1}]}), 4);
    let cache = VecDeque::from([
        packet(&codec, 23800, json!(state), 3),
        ack.clone(),
        packet(&codec, 23800, json!(after_state), 5),
    ]);
    let settlement = settle(&quote, &ack, &after, &cache).unwrap();
    assert!(settlement.belongs_to(&quote));
    assert_eq!(settlement.claimed().len(), 1);
    assert_eq!(quote.state().finished().len(), 2);
    (quote, settlement)
}
