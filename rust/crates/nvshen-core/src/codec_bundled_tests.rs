use super::*;
use std::{hint::black_box, sync::Arc, time::Instant};

#[test]
fn bundled_codec_matches_every_original_schema_field_and_protocol_fixture() {
    let original = Codec::new(crate::PROTOCOL).unwrap();
    let bundled = Codec::bundled().unwrap();
    assert_eq!(
        serde_json::to_value(&bundled.schema.send).unwrap(),
        serde_json::to_value(&original.schema.send).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&bundled.schema.recv).unwrap(),
        serde_json::to_value(&original.schema.recv).unwrap()
    );
    let fixtures: Value =
        serde_json::from_str(include_str!("../../../data/codec-fixtures.json")).unwrap();
    let mut checked = 0;
    for row in fixtures.as_array().unwrap() {
        let command = row["command"].as_u64().unwrap() as u16;
        let direction = row["direction"].as_str().unwrap();
        let body = hex::decode(row["hex"].as_str().unwrap()).unwrap();
        let fields = if direction == "send" {
            &bundled.schema.send
        } else {
            &bundled.schema.recv
        };
        let schema = &fields[&command.to_string()];
        assert_eq!(
            encode_fields(schema, &row["values"], 0).unwrap(),
            body,
            "{direction} command {command}"
        );
        let mut consumed = 0;
        assert_eq!(
            decode_fields(schema, &body, &mut consumed, 0).unwrap(),
            row["values"]
        );
        assert_eq!(consumed, body.len());
        if direction == "send" {
            assert_eq!(
                bundled.encode(command, &row["values"]).unwrap(),
                original.encode(command, &row["values"]).unwrap()
            );
        } else {
            assert_eq!(
                bundled.decode(command, &body).unwrap().data,
                original.decode(command, &body).unwrap().data
            );
            let mut extended = body.clone();
            extended.extend([0xa5, 0x5a]);
            assert_eq!(
                bundled.decode(command, &extended).unwrap().tail,
                [0xa5, 0x5a]
            );
            if !body.is_empty() {
                assert!(bundled.decode(command, &body[..body.len() - 1]).is_err());
            }
        }
        checked += 1;
    }
    assert_eq!(checked, fixtures.as_array().unwrap().len());
    assert!(checked > 6_000);
}

#[test]
fn bundled_codec_is_one_immutable_value_across_twelve_threads() {
    let barrier = Arc::new(std::sync::Barrier::new(12));
    let workers = (0..12)
        .map(|_| {
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                let codec = Codec::bundled().unwrap();
                for _ in 0..32 {
                    assert!(std::ptr::eq(codec, Codec::bundled().unwrap()));
                    assert!(codec
                        .encode(1199, &serde_json::json!({}))
                        .unwrap()
                        .is_empty());
                }
                codec as *const Codec as usize
            })
        })
        .collect::<Vec<_>>();
    let addresses = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert!(addresses.iter().all(|address| *address == addresses[0]));
}

#[test]
fn custom_schema_errors_and_mutations_cannot_change_bundled_protocol() {
    let bundled = Codec::bundled().unwrap();
    let original = serde_json::to_value(&bundled.schema.recv).unwrap();
    for input in ["", "{}", r#"{"send":{},"recv":{}}"#, r#"{"send":{"#] {
        assert!(Codec::new(input).is_err());
    }
    let mut custom =
        Codec::new(r#"{"send":{"1199":[]},"recv":{"1199":[{"name":"x","type":"uint8"}]}}"#)
            .unwrap();
    assert_eq!(custom.decode(1199, &[42]).unwrap().data["x"], 42);
    custom.schema.recv.clear();
    assert!(custom.decode(1199, &[42]).is_err());
    assert!(bundled.decode(1199, &[42]).is_err());
    assert_eq!(
        serde_json::to_value(&Codec::bundled().unwrap().schema.recv).unwrap(),
        original
    );
}

#[test]
fn bundled_codec_reports_fixed_protocol_parse_and_lookup_costs_without_speed_assertion() {
    let iterations = 32;
    let started = Instant::now();
    for _ in 0..iterations {
        let codec = Codec::new(black_box(crate::PROTOCOL)).unwrap();
        black_box(codec.schema.send.len());
        black_box(codec.schema.recv.len());
    }
    let repeated_parse = started.elapsed();
    let bundled = Codec::bundled().unwrap();
    let started = Instant::now();
    for _ in 0..iterations {
        let codec = black_box(Codec::bundled().unwrap());
        assert!(std::ptr::eq(codec, bundled));
        black_box(codec.schema.send.len());
        black_box(codec.schema.recv.len());
    }
    let shared_lookup = started.elapsed();
    println!(
        "BUNDLED_CODEC_COST iterations={iterations} repeated_parse_us={} shared_lookup_us={} protocol_bytes={}",
        repeated_parse.as_micros(),
        shared_lookup.as_micros(),
        crate::PROTOCOL.len()
    );
}
