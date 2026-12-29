//! Current Python caretaker preference validation, without touching scheduling state.
use serde_json::Value;
use std::collections::HashSet;

pub(crate) mod planner;
pub(crate) mod runtime_store;

pub fn defaults() -> Value {
    crate::settings::contract()["careDefaults"].clone()
}

type Result<T> = std::result::Result<T, String>;
fn invalid() -> String {
    "托管设置字段或数值无效，未保存".into()
}
fn object(value: &Value) -> Result<&serde_json::Map<String, Value>> {
    value.as_object().ok_or_else(invalid)
}
fn integer(value: &Value, low: u64, high: u64) -> Result<()> {
    value
        .as_u64()
        .filter(|n| *n >= low && *n <= high)
        .map(|_| ())
        .ok_or_else(invalid)
}
fn boolean(value: &Value) -> Result<()> {
    value.as_bool().map(|_| ()).ok_or_else(invalid)
}
fn clock(value: &Value) -> Result<()> {
    let text = value.as_str().ok_or_else(invalid)?.as_bytes();
    if text.len() != 5
        || text[2] != b':'
        || ![text[0], text[1], text[3], text[4]]
            .iter()
            .all(u8::is_ascii_digit)
        || (text[0] - b'0') * 10 + text[1] - b'0' > 23
        || (text[3] - b'0') * 10 + text[4] - b'0' > 59
    {
        return Err(invalid());
    }
    Ok(())
}
fn exact_keys(value: &Value, expected: &Value) -> Result<()> {
    let row = object(value)?;
    let expected = object(expected)?;
    if row.len() != expected.len() || row.keys().any(|key| !expected.contains_key(key)) {
        return Err(invalid());
    }
    Ok(())
}
fn choice(value: &Value, options: &[&str]) -> Result<()> {
    value
        .as_str()
        .filter(|s| options.contains(s))
        .map(|_| ())
        .ok_or_else(invalid)
}

pub fn validate(input: &Value) -> Result<Value> {
    normalize(input, 0)
}

fn merge_legacy_profile(
    previous: &Value, saved: &mut Value, incoming: &Value,
) -> Result<()> {
    let saved = saved.as_object_mut().ok_or_else(invalid)?;
    for (key, value) in object(incoming)? {
        if key == "roles" || previous.get(key) == Some(value) {
            continue;
        }
        // Targeting and spending retain the original policy units.
        if matches!(key.as_str(), "monitor" | "daily" | "dispatch" | "exploration" | "goldtouch") {
            if let (Some(before), Some(current), Some(next)) = (
                previous.get(key).and_then(Value::as_object),
                saved.get_mut(key).and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                let independent = |field: &str| key != "dispatch"
                    || matches!(field, "interval_min" | "max_orders");
                let grouped_change = before.iter().filter(|(field, _)| !independent(field))
                    .ne(next.iter().filter(|(field, _)| !independent(field)));
                for (field, item) in next {
                    if if independent(field) { before.get(field) != Some(item) } else { grouped_change } {
                        current.insert(field.clone(), item.clone());
                    }
                }
                continue;
            }
        }
        saved.insert(key.clone(), value.clone());
    }
    Ok(())
}

pub(crate) fn merge_legacy_reread(previous: &Value, saved: &Value, incoming: &Value) -> Result<Value> {
    let mut merged = saved.clone();
    merge_legacy_profile(previous, &mut merged, incoming)?;
    let root = merged.as_object_mut().ok_or_else(invalid)?;
    let prior_roles = object(&previous["roles"])?;
    let incoming_roles = object(&incoming["roles"])?;
    let roles = root.get_mut("roles").and_then(Value::as_object_mut).ok_or_else(invalid)?;
    // An omitted role must not silently begin using the global policy.
    for (key, value) in incoming_roles {
        if let (Some(before), Some(current)) = (prior_roles.get(key), roles.get_mut(key)) {
            merge_legacy_profile(before, current, value)?;
        } else if !prior_roles.contains_key(key) && !roles.contains_key(key) {
            roles.insert(key.clone(), value.clone());
        }
    }
    validate(&merged)
}

fn normalize(input: &Value, depth: usize) -> Result<Value> {
    if depth > 1 {
        return Err(invalid());
    }
    let mut value = input.clone();
    let root = value.as_object_mut().ok_or_else(invalid)?;
    let default = defaults();
    for key in ["roles", "monitor", "spending", "exploration", "goldtouch"] {
        root.entry(key).or_insert_with(|| default[key].clone());
    }
    if let Some(spending) = root.get_mut("spending").and_then(Value::as_object_mut) {
        if let Some(categories) = spending
            .get_mut("categories")
            .and_then(Value::as_object_mut)
        {
            for key in ["stargod", "quickbattle"] {
                categories
                    .entry(key)
                    .or_insert_with(|| default["spending"]["categories"][key].clone());
            }
        }
    }
    if let Some(row) = root.get_mut("dispatch").and_then(Value::as_object_mut) {
        let old = row.get("enabled").cloned().unwrap_or(Value::Bool(false));
        row.entry("idle_enabled").or_insert(old);
        row.entry("unlimited").or_insert(Value::Bool(true));
    }
    for (section, keys) in [
        ("daily", vec!["retry_min", "max_retries"]),
        ("gem", vec!["sort_by", "players_first", "optimize_team"]),
    ] {
        if let Some(row) = root.get_mut(section).and_then(Value::as_object_mut) {
            for key in keys {
                row.entry(key)
                    .or_insert_with(|| default[section][key].clone());
            }
        }
    }
    exact_keys(&value, &default)?;
    if value["schema"].as_u64() != Some(1) {
        return Err(invalid());
    }
    integer(&value["concurrency"], 1, 12)?;
    exact_keys(&value["monitor"], &default["monitor"])?;
    boolean(&value["monitor"]["adaptive"])?;
    integer(&value["monitor"]["max_interval_min"], 1, 1440)?;
    let policy: crate::spending::Policy =
        serde_json::from_value(value["spending"].clone()).map_err(|_| invalid())?;
    policy.validate().map_err(|_| invalid())?;
    let roles = value["roles"].as_object_mut().ok_or_else(invalid)?;
    if roles.len() > 1000 {
        return Err(invalid());
    }
    for (key, profile) in roles {
        if key.len() != 64
            || !key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || object(profile)?.contains_key("roles")
        {
            return Err(invalid());
        }
        let mut copy = profile.clone();
        copy["roles"] = serde_json::json!({});
        let mut normalized = normalize(&copy, depth + 1)?;
        normalized.as_object_mut().unwrap().remove("roles");
        *profile = normalized;
    }
    for section in ["daily", "dispatch", "gem", "exploration", "goldtouch"] {
        exact_keys(&value[section], &default[section])?;
        boolean(&value[section]["enabled"])?;
    }
    let daily = &value["daily"];
    clock(&daily["time"])?;
    boolean(&daily["catch_up"])?;
    integer(&daily["retry_min"], 1, 1440)?;
    integer(&daily["max_retries"], 0, 10)?;
    for section in ["dispatch", "gem", "goldtouch", "exploration"] {
        integer(&value[section]["interval_min"], 1, 1440)?;
    }
    let exploration = &value["exploration"];
    clock(&exploration["time"])?;
    for key in ["interstellar", "labyrinth"] {
        boolean(&exploration[key])?;
    }
    integer(&exploration["max_rooms"], 1, 5000)?;
    let dispatch = &value["dispatch"];
    for key in ["diamond_refresh", "idle_enabled", "unlimited"] {
        boolean(&dispatch[key])?;
    }
    for key in ["cycle_gold", "day_gold", "idle_headroom"] {
        integer(&dispatch[key], 0, 100000)?;
    }
    integer(&dispatch["max_orders"], 0, 100)?;
    integer(&dispatch["max_refresh"], 0, 1000)?;
    let gem = &value["gem"];
    let tiers = gem["tiers"].as_array().ok_or_else(invalid)?;
    let mut seen = HashSet::new();
    if tiers.is_empty()
        || tiers.iter().any(|n| {
            n.as_u64()
                .is_none_or(|n| !(1..=3).contains(&n) || !seen.insert(n))
        })
    {
        return Err(invalid());
    }
    for key in [
        "allow_players",
        "empty_first",
        "assassinate",
        "players_first",
        "optimize_team",
    ] {
        boolean(&gem[key])?;
    }
    choice(
        &gem["policy"],
        &["normal", "prefer_blacklist", "only_blacklist"],
    )?;
    choice(&gem["sort_by"], &["power", "income"])?;
    if gem["players_first"] == true && (gem["allow_players"] != true || gem["empty_first"] == true)
    {
        return Err(invalid());
    }
    for key in ["white_names", "black_names"] {
        let rows = gem[key].as_array().ok_or_else(invalid)?;
        let mut seen = HashSet::new();
        if rows.len() > 1000
            || rows.iter().any(|row| {
                row.as_str().is_none_or(|s| {
                    s.trim().is_empty()
                        || s.chars().count() > 128
                        || s.contains(['\n', '\r'])
                        || !seen.insert(s)
                })
            })
        {
            return Err(invalid());
        }
    }
    for key in ["white_rids", "black_rids"] {
        let rows = gem[key].as_array().ok_or_else(invalid)?;
        let mut seen = HashSet::new();
        if rows.len() > 1000
            || rows.iter().any(|row| {
                row.as_u64()
                    .is_none_or(|n| n == 0 || n > u32::MAX as u64 || !seen.insert(n))
            })
        {
            return Err(invalid());
        }
    }
    integer(&gem["power_percent"], 0, 1000)?;
    integer(&gem["max_power"], 0, u32::MAX as u64)?;
    for key in ["min_left_min", "max_left_min"] {
        integer(&gem[key], 0, 480)?;
    }
    if gem["min_left_min"].as_u64() > gem["max_left_min"].as_u64() {
        return Err(invalid());
    }
    integer(&gem["target_rid"], 0, u32::MAX as u64)?;
    let name = gem["target_name"].as_str().ok_or_else(invalid)?;
    if name.chars().count() > 128 || name.contains(['\n', '\r']) {
        return Err(invalid());
    }
    let cutoff = gem["cutoff_hours"]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.0 && *v <= 24.0)
        .ok_or_else(invalid)?;
    let _ = cutoff;
    if gem["assassinate"] == true && name.trim().is_empty() && gem["target_rid"] == 0 {
        return Err(invalid());
    }
    Ok(value)
}

pub fn for_identity(settings: &Value, identity: &str) -> Result<Value> {
    let normalized = validate(settings)?;
    let mut selected = normalized["roles"]
        .get(identity)
        .cloned()
        .unwrap_or(normalized);
    selected["roles"] = serde_json::json!({});
    validate(&selected)
}

pub fn from_legacy_params(params: &Value) -> Result<Value> {
    let mut value = defaults();
    if let Some(stop) = params.pointer("/dispatch/stop_on_coin") {
        value["dispatch"]["diamond_refresh"] = Value::Bool(*stop == false);
    }
    if let Some(gem) = params.get("gemrealm").and_then(Value::as_object) {
        for key in ["assassinate", "cutoff_hours"] {
            if let Some(saved) = gem.get(key) {
                value["gem"][key] = saved.clone();
            }
        }
        value["gem"]["target_name"] = gem
            .get("target_name")
            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            .or_else(|| gem.get("nemesis_name"))
            .cloned()
            .unwrap_or(Value::String(String::new()));
        value["gem"]["target_rid"] = gem
            .get("target_rid")
            .filter(|v| **v != 0)
            .or_else(|| gem.get("nemesis_id"))
            .cloned()
            .unwrap_or(Value::from(0));
    }
    validate(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schema21_cached_defaults_are_independently_owned() {
        let expected: Value = serde_json::from_str(crate::settings::CONTRACT).unwrap();
        let mut changed = defaults();
        changed["dispatch"]["max_orders"] = Value::from(0);
        changed["roles"]["fixture"] = Value::Null;
        assert_eq!(defaults(), expected["careDefaults"]);
        assert_ne!(changed, defaults());
    }

    #[test]
    fn guarded_legacy_reread_retains_omitted_role_budget() {
        let identity = "a".repeat(64);
        let mut old = defaults();
        let mut role = defaults();
        role.as_object_mut().unwrap().remove("roles");
        role["spending"]["day_limit"] = 0.into();
        old["roles"][identity.as_str()] = role;
        let incoming = defaults();
        let merged = merge_legacy_reread(&old, &old, &incoming).unwrap();
        assert_eq!(merged["roles"], old["roles"]);
        assert_eq!(for_identity(&merged, &identity).unwrap()["spending"]["day_limit"], 0);
    }
    #[test]
    fn python_caretaker_validation_and_legacy_normalization_match() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../data/care-fixtures.json")).unwrap();
        for case in cases {
            let result = validate(&case["input"]);
            assert_eq!(result.is_ok(), case["valid"] == true, "{}", case["name"]);
            if let Ok(value) = result {
                assert_eq!(value, case["normalized"], "{}", case["name"]);
            }
        }
    }
    #[test]
    fn role_profiles_do_not_modify_global_or_other_roles() {
        let mut value = defaults();
        let mut profile = value.clone();
        profile.as_object_mut().unwrap().remove("roles");
        profile["dispatch"]["unlimited"] = Value::Bool(false);
        value["roles"]["a".repeat(64)] = profile;
        assert_eq!(
            for_identity(&value, &"a".repeat(64)).unwrap()["dispatch"]["unlimited"],
            false
        );
        assert_eq!(
            for_identity(&value, &"b".repeat(64)).unwrap()["dispatch"]["unlimited"],
            true
        );
        assert_eq!(value["dispatch"]["unlimited"], true);
    }
}
