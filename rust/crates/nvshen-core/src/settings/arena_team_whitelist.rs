//! Original whitelist order and default values; captured source bytes stay live.
use super::*;
use crate::arena_team::{bad, n};
pub(super) fn allowed(
    target: &Value,
    whitelist: Option<&Value>,
    roles: Option<&Value>,
    accounts: Option<&Value>,
) -> Result<bool> {
    let map = whitelist
        .map(|v| v.as_object().ok_or_else(bad))
        .transpose()?;
    let flag = |key, default| {
        map.and_then(|m| m.get(key))
            .map_or(Ok(default), |v| v.as_bool().ok_or_else(bad))
    };
    let enabled = flag("enabled", true)?;
    let server = target["srv_id"].as_str().ok_or_else(bad)?;
    let name = target["name"].as_str().ok_or_else(bad)?;
    let rid = n(target, "rid")?;
    let mut owned = Vec::new();
    if let Some(roles) = roles {
        for value in roles.as_object().ok_or_else(bad)?.values() {
            owned.extend(
                value
                    .get("roles")
                    .and_then(Value::as_array)
                    .ok_or_else(bad)?
                    .iter(),
            );
        }
    }
    if let Some(accounts) = accounts {
        let rows = accounts
            .as_array()
            .or_else(|| accounts.get("accounts").and_then(Value::as_array))
            .ok_or_else(bad)?;
        for account in rows {
            if !account.is_object() {
                return Err(bad());
            }
            if let Some(role) = account.get("primary_role").filter(|v| !v.is_null()) {
                owned.push(role);
            }
        }
    }
    let mut known = false;
    for role in owned {
        if !role.is_object() {
            return Err(bad());
        }
        let own_name = role
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty());
        let own_rid = role.get("rid").and_then(Value::as_u64).filter(|n| *n > 0);
        let own_server = role
            .get("srv_id")
            .or_else(|| role.get("srv"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        known |= own_name.is_some() || own_rid.is_some() && own_server.is_some();
        if own_name == Some(name) || own_rid == Some(u64::from(rid)) && own_server == Some(server) {
            return Ok(false);
        }
    }
    if !known {
        return Err("未找到可确认的本人角色列表，未选择组队竞技对手".into());
    }
    if enabled
        && flag("allow_robots", true)?
        && ["robot", "robots", "npc"].contains(&server.to_lowercase().as_str())
    {
        return Ok(true);
    }
    let entries = |key| -> Result<Vec<Value>> {
        match map.and_then(|m| m.get(key)) {
            None | Some(Value::Null) => Ok(vec![]),
            Some(v) => v.as_array().cloned().ok_or_else(bad),
        }
    };
    if enabled {
        for row in entries("rids")? {
            let (key, srv) = match row {
                Value::Number(number) => (
                    number
                        .as_u64()
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or_else(bad)?,
                    String::new(),
                ),
                Value::Array(values) if values.len() >= 2 => (
                    values[0]
                        .as_u64()
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or_else(bad)?,
                    values[1].as_str().ok_or_else(bad)?.into(),
                ),
                Value::Object(_) => (n(&row, "rid")?, row["srv_id"].as_str().unwrap_or("").into()),
                _ => return Err(bad()),
            };
            if key == rid && (srv.is_empty() || srv == server) {
                return Ok(false);
            }
        }
        for key in ["srv_prefixes", "names", "gnames"] {
            for value in entries(key)? {
                let v = value.as_str().ok_or_else(bad)?;
                if !v.is_empty()
                    && match key {
                        "srv_prefixes" => server.starts_with(v),
                        "names" => name == v,
                        _ => target
                            .get("gname")
                            .and_then(Value::as_str)
                            .is_some_and(|g| g.contains(v)),
                    }
                {
                    return Ok(false);
                }
            }
        }
        for v in entries("name_keywords")? {
            let keyword = v.as_str().ok_or_else(bad)?;
            if !keyword.is_empty() && name.contains(keyword) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
