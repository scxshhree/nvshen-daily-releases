//! Published player/partner inspection. Query DTOs grant no mutation or account rebinding.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) mod native;
#[cfg(test)]
mod tests;
mod unicode;
pub type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "公开资料回包不完整或目标身份不符".into()
}
pub(crate) fn n(v: &Value, key: &str) -> Result<u32> {
    v.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
pub(crate) fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.get(key).and_then(Value::as_str).ok_or_else(bad)
}
pub(crate) fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v.get(key).and_then(Value::as_array).ok_or_else(bad)
}
pub(crate) fn rules() -> &'static Value {
    static RULES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("public_profile/rules.json"))
            .expect("public profile native config")
    })
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub rid: u32,
    pub server: String,
}
impl Target {
    pub(crate) fn validate(&self) -> Result<()> {
        let s = &self.server;
        let first = s.as_bytes().first().copied();
        if self.rid == 0
            || s.len() > 64
            || first.is_none_or(|c| !c.is_ascii_alphabetic())
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err("玩家ID或完整区服标识无效".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Current {
    pub generation: u64,
    pub rid: u32,
    pub server_id: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub current: Current,
    pub target: Target,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PartnerQuery {
    pub query: Query,
    pub partner_id: u32,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchQuery {
    pub current: Current,
    pub nickname: String,
    pub server_filter: Option<String>,
    pub fuzzy: bool,
}
impl SearchQuery {
    pub(crate) fn validate(&self) -> Result<()> {
        let count = self.nickname.trim().chars().count();
        if !(1..=64).contains(&count)
            || self.nickname.len() > 192
            || !unicode::printable(&self.nickname)
        {
            return Err("请输入1至64字、最多192字节的有效昵称".into());
        }
        if let Some(server) = &self.server_filter {
            Target {
                rid: 1,
                server: server.clone(),
            }
            .validate()?;
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerOption {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub current: Current,
    pub channel: String,
    pub servers: Vec<ServerOption>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Partner {
    pub id: u32,
    pub bid: u32,
    pub name: String,
    pub level: u16,
    pub star: u8,
    pub quality: u8,
    pub awake: u32,
    pub display_sources: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    pub key: String,
    pub name: String,
    pub raw: u32,
    pub text: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Equipment {
    pub category: String,
    pub position: Option<u32>,
    pub id: u32,
    pub bid: u32,
    pub name: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Star {
    pub slot: u8,
    pub fish: u8,
    pub star: u8,
    pub name: String,
    pub extended: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub target: Target,
    pub partner_id: u32,
    pub bid: u32,
    pub level: u16,
    pub star: u8,
    pub power: String,
    pub attributes: Vec<Attribute>,
    pub equipment: Vec<Equipment>,
    pub stars: Option<Vec<Star>>,
    pub star_error: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totem {
    pub id: u32,
    pub name: String,
    pub star: u32,
    pub position: Option<u32>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub current: Current,
    pub target: Target,
    pub name: String,
    pub guild: String,
    pub level: u16,
    pub power: String,
    pub vip: Option<u32>,
    pub partners: Vec<Partner>,
    pub detail: Option<Detail>,
    pub totems: Option<Vec<Totem>>,
    pub totem_level: Option<u32>,
    pub totem_status: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub name: String,
    pub ok: bool,
    pub returned: usize,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub target: Target,
    pub name: String,
    pub level: u16,
    pub power: String,
    pub sources: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    pub current: Current,
    pub nickname: String,
    pub fuzzy: bool,
    pub server_filter: Option<String>,
    pub native_returned_count: usize,
    pub returned_count: usize,
    pub filtered_out: usize,
    pub candidates: Vec<Candidate>,
    pub sources: Vec<SourceStatus>,
}
pub(crate) const ATTRS: &[&str] = &[
    "atk",
    "hp",
    "def",
    "speed",
    "crit_rate",
    "crit_ratio",
    "hit_magic",
    "dodge_magic",
    "tenacity",
    "hit_rate",
    "res",
    "dodge_rate",
    "cure",
    "be_cure",
    "dam",
    "dam_p",
    "dam_s",
    "res_p",
    "res_s",
];
pub(crate) fn attributes(value: &Value) -> Result<Vec<Attribute>> {
    ATTRS
        .iter()
        .map(|key| {
            let raw = n(value, key)?;
            let cfg = &rules()["attributes"][*key];
            let name = cfg["name"].as_str().ok_or_else(bad)?.to_owned();
            let percent = cfg["percent"].as_bool().ok_or_else(bad)?;
            let text = if percent {
                if raw % 10 == 0 {
                    format!("{}%", raw / 10)
                } else {
                    format!("{}.{}%", raw / 10, raw % 10)
                }
            } else {
                raw.to_string()
            };
            Ok(Attribute {
                key: (*key).into(),
                name,
                raw,
                text,
            })
        })
        .collect()
}
pub(crate) fn partners(profile: &Value) -> Result<Vec<Partner>> {
    let mut found = BTreeMap::<u32, Partner>::new();
    for field in ["partner_list", "room_partner_list"] {
        for row in list(profile, field)? {
            let id = n(row, "id")?;
            let bid = n(row, "bid")?;
            if id == 0 || bid == 0 {
                return Err(bad());
            }
            let existing = found.get_mut(&id);
            if let Some(prior) = existing {
                if prior.bid != bid {
                    return Err("公开展示伙伴ID与种类冲突".into());
                }
                if !prior.display_sources.iter().any(|s| s == field) {
                    prior.display_sources.push(field.into());
                }
            } else {
                found.insert(
                    id,
                    Partner {
                        id,
                        bid,
                        name: crate::formation::rules()["partners"][bid.to_string()]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("伙伴{bid}")),
                        level: u16::try_from(n(row, "lev")?).map_err(|_| bad())?,
                        star: u8::try_from(n(row, "star")?).map_err(|_| bad())?,
                        quality: u8::try_from(n(row, "quality")?).map_err(|_| bad())?,
                        awake: n(row, "awaken_lev")?,
                        display_sources: vec![field.into()],
                    },
                );
            }
        }
    }
    Ok(found.into_values().collect())
}
pub(crate) fn decimal(value: &Value) -> Result<String> {
    if let Some(v) = value.as_u64() {
        return Ok(v.to_string());
    }
    let raw = value.as_str().ok_or_else(bad)?;
    if raw.is_empty() || raw.len() > 1024 || !raw.bytes().all(|c| c.is_ascii_digit()) {
        return Err("公开战力数值无效".into());
    }
    let trimmed = raw.trim_start_matches('0');
    Ok(if trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.into()
    })
}
pub(crate) fn match_name(fragment: &str, name: &str, fuzzy: bool) -> Result<bool> {
    unicode::matches(fragment, name, fuzzy)
}

pub(crate) fn star_name(id: u8) -> String {
    static STARS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let rules = STARS.get_or_init(|| {
        serde_json::from_str(include_str!("stargod/rules.json")).expect("native star names")
    });
    rules["fish"][id.to_string()]["name"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("星神{id}"))
}
