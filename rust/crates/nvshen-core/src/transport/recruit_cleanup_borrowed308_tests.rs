//! Borrowed byte decoding parity only; these fixtures confer no live authority.
use super::*;

fn owned_bytes(value: &Value) -> StoredResult<Vec<u8>> {
    serde_json::from_value(value.clone()).map_err(|_| err())
}

fn assert_bytes(value: &Value, expected: &[u8]) {
    let original = value.clone();
    assert_eq!(stored_bytes(value), owned_bytes(value));
    assert_eq!(stored_bytes(value).unwrap(), expected);
    assert_eq!(*value, original);
}

fn assert_bad_bytes(value: &Value) {
    let original = value.clone();
    assert_eq!(owned_bytes(value), Err(err()));
    assert_eq!(stored_bytes(value), Err(err()));
    assert_eq!(*value, original);
}

fn bad_shapes() -> Vec<Value> {
    vec![Value::Null, json!(false), json!(true), json!(0), json!(255),
        json!(-1), json!(0.0), json!(""), json!("0,255"),
        json!({}), json!({"0":0})]
}

fn bad_elements() -> Vec<Value> {
    vec![json!(i64::MIN), json!(-1), json!(256), json!(u64::MAX),
        json!(-0.0), json!(0.0), json!(1.0), json!(255.0), json!(255.5),
        json!(1e100), json!("0"), json!("255"), Value::Null, json!(false),
        json!(true), json!([]), json!([0]), json!({}), json!({"byte":0})]
}

// The two reference readers retain the original cloned-Value decoding path.
fn owned_packet(value: &Value) -> StoredResult<Packet> {
    obj(value, &["sequence", "command", "body", "tail", "data"])?;
    let sequence = num(value, "sequence")?;
    if sequence == 0 { return Err(err()); }
    let command = u16::try_from(num(value, "command")?).map_err(|_| err())?;
    let body = owned_bytes(&value["body"])?;
    let tail = owned_bytes(&value["tail"])?;
    if body.len() > MAX_BYTES || !tail.is_empty() { return Err(err()); }
    let packet = Packet { sequence, command, body: body.into(), tail: tail.into(),
        data: Some(value["data"].clone()) };
    state::native(Codec::bundled().map_err(|_| err())?, &packet).map_err(|_| err())?;
    Ok(packet)
}

fn owned_signed_wire(command: u16, value: &Value, body: &[u8])
    -> StoredResult<Option<(u32, u32)>>
{
    let bytes = owned_bytes(value)?;
    if !crate::transport::needs_signature(command) {
        return if bytes == crate::codec::frame(command, body).map_err(|_| err())? {
            Ok(None)
        } else { Err(err()) };
    }
    let first = bytes.get(..4).ok_or_else(err)?;
    let length = usize::try_from(u32::from_be_bytes(
        first.try_into().map_err(|_| err())?,
    )).map_err(|_| err())?;
    if length < 2 { return Err(err()); }
    let offset = length.checked_add(4).filter(|offset| *offset <= bytes.len()).ok_or_else(err)?;
    let command_bytes = bytes.get(4..6).ok_or_else(err)?;
    if u16::from_be_bytes(command_bytes.try_into().map_err(|_| err())?) != 1197 {
        return Err(err());
    }
    let codec = Codec::bundled().map_err(|_| err())?;
    let mut used = 0;
    let signature = crate::codec::decode_fields(
        codec.schema.send.get("1197").ok_or_else(err)?,
        bytes.get(6..offset).ok_or_else(err)?, &mut used, 0,
    ).map_err(|_| err())?;
    let expected = crate::codec::frame(command, body).map_err(|_| err())?;
    let index = small(&signature, "idx")?;
    let time = small(&signature, "time")?;
    if used != offset - 6 || index == 0 || time == 0
        || signature != crate::transport::signing_fields(command, index, time)
        || bytes.get(offset..).ok_or_else(err)? != expected.as_slice()
    {
        return Err(err());
    }
    Ok(Some((index, time)))
}

fn observations(audit: &storage163::Audit) -> [&Value; 3] {
    [&audit.original_before["initial"], &audit.original_before["rechecked"],
        &audit.known_facts["after"]]
}

fn assert_bad_packet(value: &Value) {
    assert_eq!(owned_packet(value).err(), Some(err()));
    assert_eq!(packet(value).err(), Some(err()));
}

#[test]
fn borrowed308_all_integer_bytes_match_owned_decoder() {
    let expected = (0..=u8::MAX).collect::<Vec<_>>();
    assert_bytes(&json!(expected), &expected);
    for byte in expected {
        assert_bytes(&json!([u64::from(byte)]), &[byte]);
        assert_bytes(&json!([i64::from(byte)]), &[byte]);
    }
}

#[test]
fn borrowed308_array_sizes_keep_owned_results_and_unchanged_source() {
    for len in [0, 1, 255, 256, MAX_FRAMES, 65_536] {
        let expected = (0..len).map(|index| (index % 256) as u8).collect::<Vec<_>>();
        let mut source = json!(expected);
        assert_bytes(&source, &expected);
        let result = stored_bytes(&source).unwrap();
        source.as_array_mut().unwrap().clear();
        assert_eq!(result, expected);
    }
}

#[test]
fn borrowed308_non_array_and_nested_shapes_reject_like_owned_decoder() {
    for value in bad_shapes().into_iter().chain([
        json!([[]]), json!([[0]]), json!([{"byte":0}]), json!([0, [255]]),
    ]) {
        assert_bad_bytes(&value);
    }
}

#[test]
fn borrowed308_negative_overflow_float_and_non_numeric_bytes_reject() {
    for element in bad_elements() {
        assert_bad_bytes(&json!([element]));
    }
}

#[test]
fn borrowed308_mixed_arrays_reject_at_every_element_position() {
    for element in bad_elements() {
        for index in 0..3 {
            let mut values = vec![json!(0), json!(127), json!(255)];
            values[index] = element.clone();
            assert_bad_bytes(&Value::Array(values));
        }
    }
}

#[test]
fn borrowed308_native_packet_frames_match_original_reader() {
    let audit = storage163::audit(771, "borrowed308-server");
    let mut frames = Vec::new();
    for observation in observations(&audit) {
        frames.extend(list(&observation["frames"]).unwrap());
    }
    frames.extend(list(&audit.original_before["preview"]["history"]).unwrap());
    frames.extend(list(&audit.known_facts["history"]).unwrap());
    frames.push(&audit.ack_facts["packet"]);
    assert!(frames.len() > 100);
    for value in frames {
        let expected = owned_packet(value).unwrap();
        let actual = packet(value).unwrap();
        assert_eq!(fact(&actual), fact(&expected));
        assert_eq!(fact(&actual), *value);
        assert_eq!(stored_bytes(&value["body"]), owned_bytes(&value["body"]));
        assert_eq!(stored_bytes(&value["tail"]), owned_bytes(&value["tail"]));
    }
}

#[test]
fn borrowed308_malformed_native_packets_reject_like_original_reader() {
    let audit = storage163::audit(771, "borrowed308-server");
    let original = &audit.original_before["initial"]["frames"][0];
    assert_eq!(packet(original).unwrap().command, 1199);
    for key in ["body", "tail"] {
        for value in bad_shapes().into_iter().chain([
            json!([0.0]), json!([-1]), json!([256]), json!([[0]]),
        ]) {
            let mut changed = original.clone();
            changed[key] = value;
            assert_bad_packet(&changed);
        }
    }
    for value in bad_elements() {
        let mut changed = original.clone();
        changed["body"][0] = value;
        assert_bad_packet(&changed);
    }
    let mut truncated = original.clone();
    truncated["body"].as_array_mut().unwrap().pop();
    let mut extended = original.clone();
    extended["body"].as_array_mut().unwrap().push(json!(0));
    let mut tail = original.clone();
    tail["tail"] = json!([0]);
    let mut wrong_data = original.clone();
    wrong_data["data"]["time"] = json!(1);
    let mut null_data = original.clone();
    null_data["data"] = Value::Null;
    let mut zero_sequence = original.clone();
    zero_sequence["sequence"] = json!(0);
    let mut unknown_command = original.clone();
    unknown_command["command"] = json!(u16::MAX);
    for changed in [truncated, extended, tail, wrong_data, null_data,
        zero_sequence, unknown_command]
    {
        assert_bad_packet(&changed);
    }
}

#[test]
fn borrowed308_native_request_and_signature_bytes_match_original_reader() {
    let audit = storage163::audit(771, "borrowed308-server");
    let mut signed = 0;
    let mut unsigned = 0;
    for observation in observations(&audit) {
        assert!(parse_observation(observation, SessionNonce::generate()).is_ok());
        for send in list(&observation["sends"]).unwrap() {
            let command = u16::try_from(num(send, "command").unwrap()).unwrap();
            let body = owned_bytes(&send["body"]).unwrap();
            assert_bytes(&send["body"], &body);
            validate_request(Codec::bundled().unwrap(), command, &body).unwrap();
            let old = owned_signed_wire(command, &send["wire"], &body).unwrap();
            assert_eq!(signed_wire(command, &send["wire"], &body), Ok(old));
            if old.is_some() { signed += 1; } else { unsigned += 1; }
        }
        for pass in list(&observation["passes"]).unwrap() {
            for detail in list(&pass["details"]).unwrap() {
                let body = owned_bytes(&detail["body"]).unwrap();
                assert_bytes(&detail["body"], &body);
            }
        }
    }
    for (command, source) in [(11075, &audit.original_before["preview"]),
        (11076, &audit.wire_facts)]
    {
        let body = owned_bytes(&source["body"]).unwrap();
        assert_bytes(&source["body"], &body);
        assert_eq!(signed_wire(command, &source["wire"], &body),
            owned_signed_wire(command, &source["wire"], &body));
        assert!(signed_wire(command, &source["wire"], &body).unwrap().is_some());
    }
    assert!(signed > 0);
    assert!(unsigned > 0);
}

#[test]
fn borrowed308_native_signature_corruptions_reject_like_original_reader() {
    let audit = storage163::audit(771, "borrowed308-server");
    let source = &audit.wire_facts;
    let body = owned_bytes(&source["body"]).unwrap();
    let original = &source["wire"];
    assert!(signed_wire(11076, original, &body).unwrap().is_some());
    let mut invalid = bad_shapes();
    for element in bad_elements() {
        let mut changed = original.clone();
        changed[0] = element;
        invalid.push(changed);
    }
    for len in [0, 1, 3, 4, 5] {
        invalid.push(json!(&owned_bytes(original).unwrap()[..len]));
    }
    let mut wrong_length = original.clone();
    wrong_length[0] = json!(255);
    invalid.push(wrong_length);
    let mut wrong_command = original.clone();
    wrong_command[5] = json!(0);
    invalid.push(wrong_command);
    let mut truncated = original.clone();
    truncated.as_array_mut().unwrap().pop();
    invalid.push(truncated);
    let mut extra = original.clone();
    extra.as_array_mut().unwrap().push(json!(0));
    invalid.push(extra);
    for value in invalid {
        assert_eq!(owned_signed_wire(11076, &value, &body), Err(err()));
        assert_eq!(signed_wire(11076, &value, &body), Err(err()));
    }
}

#[test]
fn borrowed308_native_observation_byte_mutations_still_fail_full_replay() {
    let audit = storage163::audit(771, "borrowed308-server");
    let original = &audit.original_before["initial"];
    assert!(parse_observation(original, SessionNonce::generate()).is_ok());
    let send_index = list(&original["sends"]).unwrap().iter()
        .position(|send| send["command"] == 11026).unwrap();
    for site in 0..5 {
        let mut changed = original.clone();
        match site {
            0 => changed["frames"][0]["body"][0] = json!(0.0),
            1 => changed["frames"][0]["tail"] = json!([0]),
            2 => changed["sends"][send_index]["body"][0] = json!(0.0),
            3 => changed["sends"][send_index]["wire"][0] = json!(0.0),
            4 => changed["passes"][0]["details"][0]["body"][0] = json!(0.0),
            _ => unreachable!(),
        }
        assert!(parse_observation(&changed, SessionNonce::generate()).is_err(),
            "accepted malformed byte site {site}");
    }
}


use crate::recruit_domain::protection::RosterSources;

fn allocated_row_equality(
    first: &ProtectionSnapshot,
    second: &ProtectionSnapshot,
    id: u32,
) -> std::result::Result<bool, facts::Fault> {
    facts::row_value(first, id).and_then(|first|
        facts::row_value(second, id).map(|second| first == second))
}

#[test]
fn rowrefs_native_snapshot_pairs_preserve_complete_json_equality_and_hashes() {
    let audit = storage163::audit(771, "rowrefs-server");
    let nonce = SessionNonce::generate();
    let initial = parse_observation(&audit.original_before["initial"], nonce).unwrap();
    let rechecked = parse_observation(&audit.original_before["rechecked"], nonce).unwrap();
    let after = parse_observation(&audit.known_facts["after"], nonce).unwrap();
    for (first, second) in [
        (&initial.snapshots[0], &initial.snapshots[1]),
        (&initial.snapshots[1], &rechecked.snapshots[0]),
        (&rechecked.snapshots[0], &rechecked.snapshots[1]),
        (&rechecked.snapshots[1], &after.snapshots[1]),
    ] {
        for &id in first.owned.keys() {
            let original = facts::row_value(first, id).unwrap();
            let hash = facts::row_hash(first, id).unwrap();
            assert_eq!(facts::same_row(first, second, id), allocated_row_equality(first, second, id));
            assert_eq!(facts::row_value(first, id).unwrap(), original);
            assert_eq!(facts::row_hash(first, id).unwrap(), hash);
        }
    }
}

#[test]
fn rowrefs_every_original_row_and_scalar_difference_keeps_allocated_comparison() {
    let audit = storage163::audit(771, "rowrefs-server");
    let parsed = parse_observation(&audit.original_before["initial"], SessionNonce::generate()).unwrap();
    let original = &parsed.snapshots[0];
    let id = *original.owned.keys().next().unwrap();
    let RosterSources::Native(native) = &original.roster_sources else { panic!("native fixture"); };
    let donor = native.rows.iter().find(|(other, _)| **other != id).unwrap().1.clone();
    for site in 0..5 {
        let mut changed = original.clone();
        match site {
            0 => changed.owned.get_mut(&id).unwrap().camp ^= 1,
            1 => changed.owned.get_mut(&id).unwrap().star ^= 1,
            2 => changed.owned.get_mut(&id).unwrap().template_bid ^= 1,
            3 | 4 => {
                let RosterSources::Native(native) = &mut changed.roster_sources else { unreachable!(); };
                let row = native.rows.get_mut(&id).unwrap();
                if site == 3 { row.base = donor.base.clone(); }
                else { row.detail = donor.detail.clone(); }
            },
            _ => unreachable!(),
        }
        assert_eq!(allocated_row_equality(original, &changed, id), Ok(false), "site {site}");
        assert_eq!(facts::same_row(original, &changed, id), Ok(false), "site {site}");
        assert_eq!(facts::same_row(&changed, original, id), Ok(false), "site {site}");
    }
}

#[test]
fn rowrefs_absent_owner_legacy_source_and_missing_native_source_keep_errors() {
    let audit = storage163::audit(771, "rowrefs-server");
    let parsed = parse_observation(&audit.original_before["initial"], SessionNonce::generate()).unwrap();
    let original = &parsed.snapshots[0];
    let id = *original.owned.keys().next().unwrap();
    for site in 0..3 {
        let mut changed = original.clone();
        match site {
            0 => { changed.owned.remove(&id); },
            1 => changed.roster_sources = RosterSources::Legacy(Vec::new()),
            2 => {
                let RosterSources::Native(native) = &mut changed.roster_sources else { unreachable!(); };
                native.rows.remove(&id);
            },
            _ => unreachable!(),
        }
        assert_eq!(facts::same_row(original, &changed, id), allocated_row_equality(original, &changed, id));
        assert_eq!(facts::same_row(&changed, original, id), allocated_row_equality(&changed, original, id));
        assert_eq!(facts::same_row(original, &changed, id), Err(facts::Fault::Roster));
    }
    assert_eq!(facts::same_row(original, original, u32::MAX), Err(facts::Fault::Roster));
}
