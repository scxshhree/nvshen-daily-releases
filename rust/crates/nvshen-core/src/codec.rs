use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use thiserror::Error;

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid schema: {0}")]
    Schema(String),
    #[error("unknown command {0}")]
    UnknownCommand(u16),
    #[error("invalid field {0}")]
    InvalidField(String),
    #[error("truncated or oversized packet")]
    Boundary,
    #[error("schema nesting exceeds limit")]
    Depth,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Deserialize)]
pub struct Schema {
    pub send: HashMap<String, Vec<Field>>,
    pub recv: HashMap<String, Vec<Field>>,
}

pub struct Codec {
    pub schema: Schema,
}

#[derive(Debug, Serialize)]
pub struct Decoded {
    pub data: Value,
    pub tail: Vec<u8>,
}

/// Format a `u16` command ID into a 5-byte stack buffer with zero heap allocation.
#[inline]
fn command_key(mut command: u16, buf: &mut [u8; 5]) -> &str {
    let mut index = buf.len();
    loop {
        index -= 1;
        buf[index] = b'0' + (command % 10) as u8;
        command /= 10;
        if command == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[index..]).unwrap_or("")
}

impl Codec {
    pub(crate) fn bundled() -> Result<&'static Self, Error> {
        static BUNDLED: std::sync::OnceLock<Result<Codec, String>> = std::sync::OnceLock::new();
        match BUNDLED.get_or_init(|| Self::new(crate::PROTOCOL).map_err(|error| error.to_string()))
        {
            Ok(codec) => Ok(codec),
            Err(message) => Err(Error::Schema(message.clone())),
        }
    }

    pub fn new(schema: &str) -> Result<Self, Error> {
        let schema: Schema =
            serde_json::from_str(schema).map_err(|e| Error::Schema(e.to_string()))?;
        if schema.send.is_empty() || schema.recv.is_empty() {
            return Err(Error::Schema("empty protocol".into()));
        }
        Ok(Self { schema })
    }

    pub fn encode(&self, command: u16, values: &Value) -> Result<Vec<u8>, Error> {
        let mut key_buf = [0u8; 5];
        let fields = self
            .schema
            .send
            .get(command_key(command, &mut key_buf))
            .ok_or(Error::UnknownCommand(command))?;
        encode_fields(fields, values, 0)
    }

    pub fn decode(&self, command: u16, body: &[u8]) -> Result<Decoded, Error> {
        if body.len() > MAX_BODY {
            return Err(Error::Boundary);
        }
        let mut key_buf = [0u8; 5];
        let fields = self
            .schema
            .recv
            .get(command_key(command, &mut key_buf))
            .ok_or(Error::UnknownCommand(command))?;
        let mut position = 0;
        let data = decode_fields(fields, body, &mut position, 0)?;
        // Preserve unknown protocol extensions; incomplete known fields still fail.
        Ok(Decoded {
            data,
            tail: body[position..].to_vec(),
        })
    }
}

pub fn encode_fields(fields: &[Field], values: &Value, depth: usize) -> Result<Vec<u8>, Error> {
    if depth > MAX_DEPTH {
        return Err(Error::Depth);
    }
    let object = values
        .as_object()
        .ok_or_else(|| Error::InvalidField("expected object".into()))?;
    if object
        .keys()
        .any(|key| !fields.iter().any(|f| f.name == *key))
    {
        return Err(Error::InvalidField("unknown key".into()));
    }
    let mut out = Vec::new();
    for field in fields {
        let value = object.get(&field.name).unwrap_or(&Value::Null);
        match field.kind.as_str() {
            "string" => {
                let text = if value.is_null() {
                    ""
                } else {
                    value
                        .as_str()
                        .ok_or_else(|| Error::InvalidField(field.name.clone()))?
                };
                let bytes = text.as_bytes();
                let size = u16::try_from(bytes.len()).map_err(|_| Error::Boundary)?;
                out.extend(size.to_be_bytes());
                out.extend(bytes);
            }
            "array" => {
                let empty = Vec::new();
                let items = if value.is_null() {
                    &empty
                } else {
                    value
                        .as_array()
                        .ok_or_else(|| Error::InvalidField(field.name.clone()))?
                };
                let count = u16::try_from(items.len()).map_err(|_| Error::Boundary)?;
                out.extend(count.to_be_bytes());
                for row in items {
                    out.extend(encode_fields(&field.fields, row, depth + 1)?);
                }
            }
            kind => {
                let (size, signed) =
                    integer_kind(kind).ok_or_else(|| Error::InvalidField(field.name.clone()))?;
                let raw = if signed {
                    let n = if value.is_null() {
                        0
                    } else {
                        value
                            .as_i64()
                            .ok_or_else(|| Error::InvalidField(field.name.clone()))?
                    };
                    let bits = size * 8;
                    if bits < 64 && (n < -(1_i64 << (bits - 1)) || n >= (1_i64 << (bits - 1))) {
                        return Err(Error::InvalidField(field.name.clone()));
                    }
                    n as u64
                } else {
                    let n = if value.is_null() {
                        0
                    } else {
                        value
                            .as_u64()
                            .ok_or_else(|| Error::InvalidField(field.name.clone()))?
                    };
                    if size < 8 && n >= (1_u64 << (size * 8)) {
                        return Err(Error::InvalidField(field.name.clone()));
                    }
                    n
                };
                out.extend(&raw.to_be_bytes()[8 - size..]);
            }
        }
        if out.len() > MAX_BODY {
            return Err(Error::Boundary);
        }
    }
    Ok(out)
}

fn integer_kind(kind: &str) -> Option<(usize, bool)> {
    Some(match kind {
        "byte" | "uint8" => (1, false),
        "int8" => (1, true),
        "uint16" => (2, false),
        "int16" => (2, true),
        "uint32" => (4, false),
        "int32" => (4, true),
        "uint64" => (8, false),
        "int64" => (8, true),
        _ => return None,
    })
}

fn take<'a>(body: &'a [u8], position: &mut usize, size: usize) -> Result<&'a [u8], Error> {
    let end = position.checked_add(size).ok_or(Error::Boundary)?;
    let bytes = body.get(*position..end).ok_or(Error::Boundary)?;
    *position = end;
    Ok(bytes)
}

pub fn decode_fields(
    fields: &[Field],
    body: &[u8],
    position: &mut usize,
    depth: usize,
) -> Result<Value, Error> {
    if depth > MAX_DEPTH {
        return Err(Error::Depth);
    }
    let mut object = Map::new();
    for field in fields {
        let value = match field.kind.as_str() {
            "string" => {
                let size =
                    u16::from_be_bytes(take(body, position, 2)?.try_into().unwrap()) as usize;
                let bytes = take(body, position, size)?;
                match std::str::from_utf8(bytes) {
                    Ok(text) => Value::from(text),
                    Err(_) => {
                        Value::from(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
                    }
                }
            }
            "array" => {
                let count =
                    u16::from_be_bytes(take(body, position, 2)?.try_into().unwrap()) as usize;
                let mut rows = Vec::new();
                for _ in 0..count {
                    rows.push(decode_fields(&field.fields, body, position, depth + 1)?);
                }
                Value::Array(rows)
            }
            kind => {
                let (size, signed) =
                    integer_kind(kind).ok_or_else(|| Error::InvalidField(field.name.clone()))?;
                let bytes = take(body, position, size)?;
                let mut raw = [0_u8; 8];
                raw[8 - size..].copy_from_slice(bytes);
                if signed && bytes[0] & 0x80 != 0 {
                    raw[..8 - size].fill(0xff);
                }
                if signed {
                    Value::from(i64::from_be_bytes(raw))
                } else {
                    Value::from(u64::from_be_bytes(raw))
                }
            }
        };
        object.insert(field.name.clone(), value);
    }
    Ok(Value::Object(object))
}

pub fn frame(command: u16, body: &[u8]) -> Result<Vec<u8>, Error> {
    if body.len() > MAX_BODY {
        return Err(Error::Boundary);
    }
    let mut out = ((body.len() + 2) as u32).to_be_bytes().to_vec();
    out.extend(command.to_be_bytes());
    out.extend(body);
    Ok(out)
}

pub fn parse_frame(packet: &[u8]) -> Result<(u16, Vec<u8>), Error> {
    if packet.len() < 6 {
        return Err(Error::Boundary);
    }
    let length = u32::from_be_bytes(packet[..4].try_into().unwrap()) as usize;
    if !(2..=MAX_BODY + 2).contains(&length) || length + 4 != packet.len() {
        return Err(Error::Boundary);
    }
    Ok((
        u16::from_be_bytes(packet[4..6].try_into().unwrap()),
        packet[6..].to_vec(),
    ))
}

#[cfg(test)]
#[path = "codec_bundled_tests.rs"]
mod bundled_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structural_field_schema_equality_matches_all_bundled_commands() {
        let codec = Codec::bundled().unwrap();
        for schemas in [&codec.schema.send, &codec.schema.recv] {
            for fields in schemas.values() {
                let copied: Vec<Field> =
                    serde_json::from_value(serde_json::to_value(fields).unwrap()).unwrap();
                assert_eq!(fields, &copied);
                assert_eq!(
                    serde_json::to_value(Some(fields)).unwrap(),
                    serde_json::to_value(Some(&copied)).unwrap()
                );
            }
        }
    }

    #[test]
    fn structural_field_schema_equality_preserves_nested_order_and_presence() {
        let parse = |value| serde_json::from_value::<Vec<Field>>(value).unwrap();
        let original = serde_json::json!([
            {"name":"rows","type":"array","fields":[
                {"name":"id","type":"uint32"},
                {"name":"count","type":"uint16"}
            ]},
            {"name":"stamp","type":"uint32"}
        ]);
        let fields = parse(original.clone());
        let mut changed_name = original.clone();
        changed_name[0]["name"] = serde_json::json!("other_rows");
        let mut changed_type = original.clone();
        changed_type[1]["type"] = serde_json::json!("int32");
        let mut nested_name = original.clone();
        nested_name[0]["fields"][0]["name"] = serde_json::json!("other_id");
        let mut nested_type = original.clone();
        nested_type[0]["fields"][1]["type"] = serde_json::json!("uint32");
        let mut nested_order = original.clone();
        nested_order[0]["fields"].as_array_mut().unwrap().swap(0, 1);
        let mut outer_order = original.clone();
        outer_order.as_array_mut().unwrap().swap(0, 1);
        let mut missing_nested = original.clone();
        missing_nested[0]["fields"].as_array_mut().unwrap().pop();
        for variant in [changed_name, changed_type, nested_name, nested_type,
            nested_order, outer_order, missing_nested, serde_json::json!([])]
        {
            let changed = parse(variant);
            assert_ne!(Some(&fields), Some(&changed));
            assert_ne!(
                serde_json::to_value(Some(&fields)).unwrap(),
                serde_json::to_value(Some(&changed)).unwrap()
            );
        }
        let empty: Vec<Field> = Vec::new();
        assert_ne!(Some(&empty), None::<&Vec<Field>>);
        assert_ne!(
            serde_json::to_value(Some(&empty)).unwrap(),
            serde_json::to_value(None::<&Vec<Field>>).unwrap()
        );
        let omitted = parse(serde_json::json!([
            {"name":"\u{81ea}\0\"\\","type":"array","fields":[
                {"name":"","type":"string"}
            ]}
        ]));
        let explicit = parse(serde_json::json!([
            {"fields":[{"fields":[],"type":"string","name":""}],
             "type":"array","name":"\u{81ea}\0\"\\"}
        ]));
        assert_eq!(omitted, explicit);
        assert_eq!(
            serde_json::to_value(&omitted).unwrap(),
            serde_json::to_value(&explicit).unwrap()
        );
        let alternatives = [
            None,
            Some(&empty),
            Some(&fields),
            Some(&omitted),
            Some(&explicit),
        ];
        for left in alternatives {
            for right in alternatives {
                assert_eq!(
                    left == right,
                    serde_json::to_value(left).unwrap() == serde_json::to_value(right).unwrap()
                );
            }
        }
    }

    #[test]
    fn python_parity_for_all_protocols() {
        let fixtures: Value =
            serde_json::from_str(include_str!("../../../data/codec-fixtures.json")).unwrap();
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for row in fixtures.as_array().unwrap() {
            let command = row["command"].as_u64().unwrap() as u16;
            let direction = row["direction"].as_str().unwrap();
            let body = hex::decode(row["hex"].as_str().unwrap()).unwrap();
            let fields = if direction == "send" {
                &codec.schema.send
            } else {
                &codec.schema.recv
            };
            let encoded = encode_fields(&fields[&command.to_string()], &row["values"], 0).unwrap();
            assert_eq!(encoded, body, "{direction} command {command}");
            let mut position = 0;
            let decoded =
                decode_fields(&fields[&command.to_string()], &body, &mut position, 0).unwrap();
            assert_eq!(decoded, row["values"], "{direction} command {command}");
            assert_eq!(position, body.len());
            if !body.is_empty() {
                assert!(
                    decode_fields(
                        &fields[&command.to_string()],
                        &body[..body.len() - 1],
                        &mut 0,
                        0
                    )
                    .is_err(),
                    "truncated {direction} command {command}"
                );
            }
            let packet = frame(command, &body).unwrap();
            assert_eq!(parse_frame(&packet).unwrap(), (command, body));
        }
    }

    #[test]
    fn rejects_partial_frames_and_overflow() {
        let packet = frame(123, &[1, 2, 3]).unwrap();
        for end in 0..packet.len() {
            assert!(parse_frame(&packet[..end]).is_err());
        }
        let fields: Vec<Field> =
            serde_json::from_value(serde_json::json!([{"name":"n","type":"uint8"}])).unwrap();
        for value in [
            serde_json::json!({"n":256}),
            serde_json::json!({"n":-1}),
            serde_json::json!({"n":true}),
        ] {
            assert!(encode_fields(&fields, &value, 0).is_err());
        }
        assert!(decode_fields(&fields, &[], &mut 0, 0).is_err());
    }

    #[test]
    fn keeps_unknown_push_suffix_but_rejects_truncated_fields() {
        let codec =
            Codec::new(r#"{"send":{"1":[]},"recv":{"10302":[{"name":"coin","type":"uint32"}]}}"#)
                .unwrap();
        let decoded = codec.decode(10302, &[0, 0, 0, 42, 8, 9]).unwrap();
        assert_eq!(decoded.data["coin"], 42);
        assert_eq!(decoded.tail, [8, 9]);
        assert!(codec.decode(10302, &[0, 0]).is_err());
    }

    #[test]
    fn string_lengths_and_unknown_keys_are_checked() {
        let fields: Vec<Field> = serde_json::from_value(serde_json::json!([
            {"name":"text","type":"string"}
        ]))
        .unwrap();
        assert!(encode_fields(&fields, &serde_json::json!({"text":"x","extra":1}), 0).is_err());
        assert!(encode_fields(&fields, &serde_json::json!({"text":"x".repeat(65536)}), 0).is_err());
        assert!(decode_fields(&fields, &[0, 3, b'a'], &mut 0, 0).is_err());
        assert_eq!(
            decode_fields(&fields, &[0, 1, 255], &mut 0, 0).unwrap()["text"],
            "ff"
        );
    }

    #[test]
    fn stack_command_key_formats_all_boundaries_and_reflects_live_schema() {
        for sample in [0u16, 1, 9, 10, 99, 1199, 10302, 65534, u16::MAX] {
            let mut buf = [0u8; 5];
            assert_eq!(command_key(sample, &mut buf), sample.to_string());
        }
        let codec = Codec::bundled().unwrap();
        assert!(matches!(
            codec.encode(u16::MAX, &serde_json::json!({})),
            Err(Error::UnknownCommand(u16::MAX))
        ));
        assert!(matches!(
            codec.decode(u16::MAX, &[]),
            Err(Error::UnknownCommand(u16::MAX))
        ));
    }
}
