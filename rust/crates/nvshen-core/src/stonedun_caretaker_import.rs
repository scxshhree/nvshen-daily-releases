//! Read-only import diagnostics using the ORIGINAL legacy role projection/checker.
//! A clear diagnostic is not source custody, send admission or settlement proof.
use super::{error, strict_json, validate_receipt, Result, MAX_CARETAKER};
use super::super::{check, Projection};
use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, Visitor};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs::File, io::{BufRead, BufReader, Read}};

struct Roles;
impl<'de> DeserializeSeed<'de> for Roles {
    type Value = bool;
    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D)
        -> std::result::Result<bool, D::Error>
    { deserializer.deserialize_map(self) }
}
impl<'de> Visitor<'de> for Roles {
    type Value = bool;
    fn expecting(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original caretaker roles")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<bool, A::Error> {
        let mut seen = BTreeSet::new();
        let mut all_clear = true;
        while let Some(identity) = map.next_key::<String>()? {
            if identity.len() > 4096 || seen.len() >= 100000 || !seen.insert(identity.clone()) {
                return Err(de::Error::custom("duplicate or oversized caretaker identity"));
            }
            // This is the same retained-field parser used by StonedunGuard.
            let row = map.next_value_seed(Projection {identity:&identity,part:2})?;
            let mut roles = serde_json::Map::new();
            roles.insert(identity.clone(),row);
            let projected = json!({"schema":1,"enabled":true,"roles":roles});
            if check(&projected,&identity,"stonedun").is_err() { all_clear = false; }
        }
        Ok(all_clear)
    }
}

struct Caretaker;
impl<'de> DeserializeSeed<'de> for Caretaker {
    type Value = bool;
    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D)
        -> std::result::Result<bool, D::Error>
    { deserializer.deserialize_map(self) }
}
impl<'de> Visitor<'de> for Caretaker {
    type Value = bool;
    fn expecting(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original caretaker")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<bool, A::Error> {
        let mut seen = BTreeSet::new();
        let mut schema = None;
        let mut enabled = None;
        let mut roles = None;
        let mut count = 0_usize;
        while let Some(key) = map.next_key::<String>()? {
            count += 1;
            if key.len() > 4096 || count > 100000 {
                return Err(de::Error::custom("caretaker map limit"));
            }
            if ["schema","enabled","roles"].contains(&key.as_str()) && !seen.insert(key.clone()) {
                return Err(de::Error::custom("duplicate caretaker fence"));
            }
            match key.as_str() {
                "schema" => schema = Some(map.next_value::<Value>()?),
                "enabled" => enabled = Some(map.next_value::<Value>()?),
                "roles" => roles = Some(map.next_value_seed(Roles)?),
                _ => { map.next_value::<IgnoredAny>()?; }
            }
        }
        if schema.as_ref().and_then(Value::as_u64) != Some(1)
            || !enabled.as_ref().is_some_and(Value::is_boolean)
        { return Err(de::Error::custom("invalid original caretaker header")); }
        roles.ok_or_else(|| de::Error::custom("missing original caretaker roles"))
    }
}

/// This checks every original role only to prevent an explicit import from
/// discarding another role's unknown fence. Actual bind still uses StonedunGuard.
pub(crate) fn clear_caretaker(mut file: File) -> Result<bool> {
    let before = file.metadata().map_err(|_|error())?;
    if !before.is_file() || before.len() > MAX_CARETAKER { return Err(error()); }
    let mut reader = BufReader::new((&mut file).take(MAX_CARETAKER+1));
    if reader.fill_buf().map_err(|_|error())?.starts_with(&[0xef,0xbb,0xbf]) {
        reader.consume(3);
    }
    let mut decoder = serde_json::Deserializer::from_reader(reader);
    let clear = Caretaker.deserialize(&mut decoder).map_err(|_|error())?;
    decoder.end().map_err(|_|error())?;
    drop(decoder);
    let after = file.metadata().map_err(|_|error())?;
    if after.len() != before.len() || after.modified().ok() != before.modified().ok() {
        return Err(error());
    }
    Ok(clear)
}

/// Diagnostic for retained original files, not a caller-created receipt permit.
pub(crate) fn clear_paid_receipt(name: &str, raw: &[u8]) -> bool {
    let Ok(value) = strict_json(raw,false) else { return false; };
    let Some(role) = value["role"].as_array().filter(|role|role.len()==2) else { return false; };
    let Some(rid) = role[0].as_u64().and_then(|rid|u32::try_from(rid).ok()) else { return false; };
    let Some(server) = role[1].as_str() else { return false; };
    let Ok(key) = super::receipt_key(rid,server) else { return false; };
    name == format!("{key}.json") && validate_receipt(raw,rid,server).is_ok()
}
