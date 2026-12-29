//! Pure historical alias comparisons; no live owner, IO or gameplay authority.
use super::*;
use crate::codec::Field;

fn defaults(fields: &[Field]) -> Value {
    fields.iter().map(|field| {
        let value = match field.kind.as_str() {
            "array" => json!([]),
            "string" => json!(""),
            _ => json!(0),
        };
        (field.name.clone(), value)
    }).collect()
}

fn native(sequence: u64, command: u16, patch: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let mut data = defaults(fields);
    data.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    let body = crate::codec::encode_fields(fields, &data, 0).unwrap();
    let packet = Packet { sequence, command, body: body.into(),
        tail: Vec::new().into(), data: Some(data) };
    state::native(codec, &packet).unwrap();
    packet
}

fn clock(sequence: u64, time: u32) -> Packet {
    native(sequence, 1199, json!({"time":time}))
}

fn history(packets: &[Packet]) -> ValidatedFrames {
    ValidatedFrames::parse(&json!(packets.iter().map(fact).collect::<Vec<_>>())).unwrap()
}

fn assert_rejected(history: &ValidatedFrames, aliases: impl IntoIterator<Item = Value>) {
    for alias in aliases {
        assert!(original(history, &alias).is_err(), "accepted changed alias: {alias}");
    }
}

#[test]
fn alias271_clock_alias_returns_the_same_validated_frame() {
    let frame = clock(71, 1_794_477_600);
    let frames = history(&[frame]);
    let alias = fact(&frames[0]);
    let selected = original(&frames, &alias).unwrap();
    assert!(std::ptr::eq(selected, &frames[0]));
    assert_eq!(selected.command, 1199);
}

#[test]
fn alias271_large_native_roster_alias_keeps_all_body_bytes_and_nested_data() {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv["11025"].iter()
        .find(|field| field.name == "partners").unwrap().fields;
    let partners = (1..=1024u32).map(|id| {
        let mut partner = defaults(fields);
        partner["partner_id"] = json!(id);
        partner["bid"] = json!(10101);
        partner["star"] = json!(1);
        partner["lev"] = json!(1);
        partner
    }).collect::<Vec<_>>();
    let frame = native(72, 11025, json!({"num":1024,"partners":partners}));
    assert!(frame.body.len() > MAX_FRAMES);
    let frames = history(&[frame]);
    let alias = fact(&frames[0]);
    assert!(std::ptr::eq(original(&frames, &alias).unwrap(), &frames[0]));
    let mut data_changed = alias.clone();
    data_changed["data"]["partners"][1023]["partner_id"] = json!(1);
    let mut body_changed = alias.clone();
    let last = body_changed["body"].as_array().unwrap().len() - 1;
    let byte = body_changed["body"][last].as_u64().unwrap();
    body_changed["body"][last] = json!((byte + 1) % 256);
    assert_rejected(&frames, [data_changed, body_changed]);
}

#[test]
fn alias271_exact_five_keys_are_required() {
    let frames = history(&[clock(71, 1_794_477_600)]);
    let alias = fact(&frames[0]);
    for key in ["sequence", "command", "body", "tail", "data"] {
        let mut missing = alias.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(original(&frames, &missing).is_err(), "missing key {key}");
    }
    let mut extra = alias;
    extra["extra"] = Value::Null;
    assert_rejected(&frames, [extra, Value::Null, json!([]), json!("packet"), json!(0)]);
}

#[test]
fn alias271_each_packet_identity_member_is_checked() {
    let frames = history(&[clock(71, 1_794_477_600), clock(72, 1_794_477_601)]);
    let alias = fact(&frames[0]);
    let mut sequence = alias.clone();
    sequence["sequence"] = json!(72);
    let mut absent_sequence = alias.clone();
    absent_sequence["sequence"] = json!(73);
    let mut command = alias.clone();
    command["command"] = json!(10302);
    let mut body = alias.clone();
    let byte = body["body"][0].as_u64().unwrap();
    body["body"][0] = json!((byte + 1) % 256);
    let mut tail = alias.clone();
    tail["tail"] = json!([0]);
    let mut data = alias.clone();
    data["data"]["time"] = json!(1_794_477_601u32);
    let mut null_data = alias;
    null_data["data"] = Value::Null;
    assert_rejected(&frames, [sequence, absent_sequence, command, body, tail, data, null_data]);
}

#[test]
fn alias271_integer_identity_and_integer_bytes_reject_float_coercion() {
    let frames = history(&[clock(71, 1_794_477_600)]);
    let alias = fact(&frames[0]);
    for key in ["sequence", "command"] {
        let number = alias[key].as_u64().unwrap();
        for value in [json!(number as f64), json!(number.to_string()), json!(-1),
            json!(true), Value::Null, json!([])]
        {
            let mut changed = alias.clone();
            changed[key] = value;
            assert!(original(&frames, &changed).is_err(), "coerced identity {key}");
        }
    }
    let byte = alias["body"][0].as_u64().unwrap();
    for value in [json!(byte as f64), json!(byte.to_string()), json!(-1), json!(256),
        json!(true), Value::Null, json!([]), json!({})]
    {
        let mut changed = alias.clone();
        changed["body"][0] = value;
        assert!(original(&frames, &changed).is_err(), "coerced byte");
    }
    let mut oversized_command = alias.clone();
    oversized_command["command"] = json!(u32::from(u16::MAX) + 1);
    let mut float_data = alias;
    float_data["data"]["time"] = json!(1_794_477_600.0f64);
    assert_rejected(&frames, [oversized_command, float_data]);
}

#[test]
fn alias271_body_and_tail_require_exact_byte_vectors() {
    let frames = history(&[clock(71, 1_794_477_600)]);
    let alias = fact(&frames[0]);
    for key in ["body", "tail"] {
        for value in [Value::Null, json!(""), json!({}), json!(0), json!(false), json!([[0]])] {
            let mut changed = alias.clone();
            changed[key] = value;
            assert!(original(&frames, &changed).is_err(), "malformed vector {key}");
        }
    }
    let mut short_body = alias.clone();
    short_body["body"].as_array_mut().unwrap().pop();
    let mut long_body = alias.clone();
    long_body["body"].as_array_mut().unwrap().push(json!(0));
    let mut float_tail = alias;
    float_tail["tail"] = json!([0.0]);
    assert_rejected(&frames, [short_body, long_body, float_tail]);
}

#[test]
fn alias271_canonical_foreign_packets_are_not_original_aliases() {
    let frames = history(&[clock(71, 1_794_477_600)]);
    let foreign_time = fact(&clock(71, 1_794_477_601));
    let foreign_sequence = fact(&clock(72, 1_794_477_600));
    let foreign_command = fact(&native(71, 10302, json!({"gold":7})));
    for alias in [&foreign_time, &foreign_sequence, &foreign_command] {
        assert!(packet(alias).is_ok());
    }
    assert_rejected(&frames, [foreign_time, foreign_sequence, foreign_command]);
}

#[test]
fn alias271_invalid_original_frames_cannot_create_validated_history() {
    let alias = fact(&clock(71, 1_794_477_600));
    let mut truncated = alias.clone();
    truncated["body"].as_array_mut().unwrap().pop();
    let mut native_tail = alias.clone();
    native_tail["body"].as_array_mut().unwrap().push(json!(0));
    let mut data_mismatch = alias.clone();
    data_mismatch["data"]["time"] = json!(1_794_477_601u32);
    let mut missing_data = alias.clone();
    missing_data["data"] = Value::Null;
    let mut nonempty_tail = alias.clone();
    nonempty_tail["tail"] = json!([0]);
    let mut unknown_command = alias.clone();
    unknown_command["command"] = json!(u16::MAX);
    let mut zero_sequence = alias.clone();
    zero_sequence["sequence"] = json!(0);
    let mut float_byte = alias;
    float_byte["body"][0] = json!(106.0);
    for invalid in [truncated, native_tail, data_mismatch, missing_data,
        nonempty_tail, unknown_command, zero_sequence, float_byte]
    {
        // The same malformed value would be the alias; parsing must fail first.
        assert!(ValidatedFrames::parse(&json!([invalid])).is_err());
    }
}

#[test]
fn alias271_observation_history_keeps_original_sequence_and_frame_count_bounds() {
    let first = fact(&clock(71, 1_794_477_600));
    let second = fact(&clock(72, 1_794_477_600));
    let gap = fact(&clock(73, 1_794_477_600));
    for frames in [json!([]), json!([first.clone(), first.clone()]),
        json!([second.clone(), first.clone()]), json!([first.clone(), gap])]
    {
        assert!(ValidatedFrames::parse(&frames).is_err());
    }
    assert!(ValidatedFrames::parse(&json!([first.clone(), second])).is_ok());
    assert!(ValidatedFrames::parse(&json!(vec![first; MAX_FRAMES + 1])).is_err());
}

fn replace_exact(value: &mut Value, old: &Value, replacement: &Value) {
    if value == old {
        *value = replacement.clone();
        return;
    }
    match value {
        Value::Array(rows) => {
            for row in rows { replace_exact(row, old, replacement); }
        }
        Value::Object(map) => {
            for row in map.values_mut() { replace_exact(row, old, replacement); }
        }
        _ => {}
    }
}

#[test]
fn alias271_matching_invalid_window_alias_cannot_bypass_original_observation_parse() {
    let audit = storage163::audit(771, "alias271-server");
    let mut observation = audit.original_before["initial"].clone();
    assert!(parse_observation(&observation, SessionNonce::generate()).is_ok());
    let old = observation["frames"].as_array().unwrap().iter()
        .find(|frame| frame["command"] == 11025).unwrap().clone();
    let mut invalid = old.clone();
    invalid["body"].as_array_mut().unwrap().pop();
    replace_exact(&mut observation, &old, &invalid);
    assert!(observation["frames"].as_array().unwrap().contains(&invalid));
    assert!(observation["passes"][0]["windows"].as_array().unwrap().iter()
        .any(|window| window["packets"].as_array().unwrap().contains(&invalid)));
    assert!(parse_observation(&observation, SessionNonce::generate()).is_err());
}

#[test]
fn alias294_every_validated_sequence_offset_selects_the_same_original_frame() {
    let packets = (0..MAX_FRAMES).map(|index| {
        clock(100_000 + index as u64, 1_794_477_600 + index as u32)
    }).collect::<Vec<_>>();
    let frames = history(&packets);
    assert_eq!(frames.len(), MAX_FRAMES);
    for (index, expected) in frames.iter().enumerate() {
        let alias = fact(expected);
        let linear = frames.iter().find(|row| row.sequence == expected.sequence).unwrap();
        let indexed = original(&frames, &alias).unwrap();
        assert!(std::ptr::eq(indexed, expected), "wrong offset {index}");
        assert!(std::ptr::eq(indexed, linear), "different original {index}");
    }
}

#[test]
fn alias294_sequence_offsets_reject_underflow_absence_and_u64_edges() {
    let low = history(&[clock(71, 1_794_477_600), clock(72, 1_794_477_601)]);
    let high = history(&[clock(u64::MAX - 1, 1_794_477_600), clock(u64::MAX, 1_794_477_601)]);
    for frames in [&low, &high] {
        for row in frames.iter() {
            assert!(std::ptr::eq(original(frames, &fact(row)).unwrap(), row));
        }
    }
    for (frames, sequences) in [(&low, vec![0, 1, 70, 73, u64::MAX]),
        (&high, vec![0, 1, 71, u64::MAX - 2])]
    {
        for sequence in sequences {
            let mut alias = fact(&frames[0]);
            alias["sequence"] = json!(sequence);
            assert!(original(frames, &alias).is_err(), "accepted missing sequence {sequence}");
        }
    }
}

#[test]
fn alias294_interior_offset_keeps_exact_command_body_tail_and_data_comparison() {
    let frames = history(&(0..5).map(|index| clock(71 + index, 1_794_477_600 + index as u32))
        .collect::<Vec<_>>());
    let alias = fact(&frames[2]);
    assert!(std::ptr::eq(original(&frames, &alias).unwrap(), &frames[2]));
    let mut sequence = alias.clone();
    sequence["sequence"] = json!(74);
    let mut command = alias.clone();
    command["command"] = json!(10302);
    let mut body = alias.clone();
    let byte = body["body"][0].as_u64().unwrap();
    body["body"][0] = json!((byte + 1) % 256);
    let mut tail = alias.clone();
    tail["tail"] = json!([0]);
    let mut data = alias;
    data["data"]["time"] = json!(1_794_477_603u32);
    assert_rejected(&frames, [sequence, command, body, tail, data]);
}
