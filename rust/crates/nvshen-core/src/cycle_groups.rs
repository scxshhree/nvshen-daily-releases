//! Original five activity categories and six reset groups; no independent sender.
use crate::{
    codec::Codec,
    festivalclaim::{Catalog, Event},
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "原周期分组、目录、来源或当前角色状态未确认".into()
}
pub(crate) const KEYS: [&str; 11] = [
    "act_weekly",
    "act_biweekly",
    "act_daily",
    "act_perm",
    "act_other",
    "reset_daily",
    "reset_2day",
    "reset_3day",
    "reset_weekly",
    "reset_biweekly",
    "reset_season",
];
pub(crate) fn key(raw: &str) -> Result<&'static str> {
    KEYS.into_iter().find(|key| *key == raw).ok_or_else(bad)
}
pub(crate) fn activity(raw: &str) -> bool {
    KEYS[..5].contains(&raw)
}
pub(crate) fn title(key: &str) -> &'static str {
    match key {
        "act_weekly" => "每周活动",
        "act_biweekly" => "双周活动",
        "act_daily" => "每日活动",
        "act_perm" => "常驻活动",
        "act_other" => "其他活动",
        "reset_daily" => "每日重置",
        "reset_2day" => "每2天重置",
        "reset_3day" => "每3天重置",
        "reset_weekly" => "每周重置",
        "reset_biweekly" => "每14天重置",
        _ => "赛季重置",
    }
}
pub(crate) fn kind(key: &str) -> Result<&'static str> {
    match key {
        "act_weekly" | "reset_weekly" => Ok("weekly"),
        "act_biweekly" | "reset_biweekly" => Ok("biweekly"),
        "act_daily" | "reset_daily" => Ok("daily"),
        "act_perm" => Ok("permanent"),
        "act_other" => Ok("other"),
        "reset_2day" => Ok("two_day"),
        "reset_3day" => Ok("three_day"),
        "reset_season" => Ok("season"),
        _ => Err(bad()),
    }
}
fn n(v: &Value, k: &str) -> Result<u32> {
    v[k].as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub(crate) key: String,
    pub(crate) raw: Value,
    pub(crate) preview: bool,
}
impl Options {
    pub(crate) fn parse(key_value: &str, raw: Option<&Value>) -> Result<Self> {
        let key = key(key_value)?;
        let raw = raw.cloned().unwrap_or_else(|| {
            if key == "reset_2day" {
                json!({})
            } else {
                Value::Null
            }
        });
        if key == "reset_2day" && !raw.is_object() {
            return Err(bad());
        }
        let empty = serde_json::Map::new();
        let row = if raw.is_null()
            || raw == json!(false)
            || raw == json!(0)
            || raw == json!("")
            || raw == json!([])
        {
            &empty
        } else {
            raw.as_object().ok_or_else(bad)?
        };
        let flag = |name, default| {
            row.get(name)
                .map_or(Ok(default), |v| v.as_bool().ok_or_else(bad))
        };
        let preview = if activity(key) {
            let dry = flag("dry_run", true)?;
            let enabled = flag("do", true)?;
            dry || !enabled
        } else if key == "reset_2day" {
            flag("dry_run", false)?
        } else {
            true
        };
        Ok(Self {
            key: key.into(),
            raw,
            preview,
        })
    }
    pub(crate) fn writes(&self) -> bool {
        !self.preview && (activity(&self.key) || self.key == "reset_2day")
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fact {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
    data: Value,
}
impl Fact {
    pub(crate) fn capture(p: &Packet) -> Result<Self> {
        let codec = Codec::bundled().map_err(|_| bad())?;
        crate::economic_resources::complete_native_packet(codec, p).map_err(|_| bad())?;
        Ok(Self {
            sequence: p.sequence,
            command: p.command,
            body: p.body.to_vec(),
            data: p.data.clone().ok_or_else(bad)?,
        })
    }
    fn value(&self, command: u16) -> Result<&Value> {
        if self.sequence == 0 || self.command != command {
            return Err(bad());
        }
        let p = Packet {
            sequence: self.sequence,
            command: self.command,
            body: self.body.clone().into(),
            data: Some(self.data.clone()),
            tail: Vec::new().into(),
        };
        crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_| bad())?, &p)
            .map_err(|_| bad())?;
        Ok(&self.data)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActivityScope {
    pub(crate) schema: u8,
    pub(crate) options: Options,
    pub(crate) cadence: Value,
    pub(crate) catalog: Fact,
    pub(crate) ends: Vec<Fact>,
    pub(crate) selected: Vec<u32>,
    pub(crate) at: u32,
}
impl ActivityScope {
    pub(crate) fn capture(
        options: Options,
        cadence: Value,
        catalog: &Packet,
        ends: &[Packet],
        at: u32,
    ) -> Result<Self> {
        let mut scope = Self {
            schema: 1,
            options,
            cadence,
            catalog: Fact::capture(catalog)?,
            ends: ends.iter().map(Fact::capture).collect::<Result<_>>()?,
            selected: vec![],
            at,
        };
        scope.selected = scope.classified()?;
        scope.validate()?;
        Ok(scope)
    }
    fn classified(&self) -> Result<Vec<u32>> {
        let catalog = Catalog::parse(self.catalog.value(16601)?)?;
        let mut ends = BTreeMap::new();
        let mut sequence = self.catalog.sequence;
        for (batch, fact) in catalog.order.chunks(20).zip(&self.ends) {
            if fact.sequence <= sequence {
                return Err(bad());
            }
            sequence = fact.sequence;
            let mut seen = BTreeSet::new();
            for row in fact.value(16605)?["status"].as_array().ok_or_else(bad)? {
                let bid = n(row, "bid")?;
                if n(row, "code")? > 255
                    || !seen.insert(bid)
                    || ends.insert(bid, n(row, "end_time")?).is_some()
                {
                    return Err(bad());
                }
            }
            if seen != batch.iter().copied().collect() {
                return Err(bad());
            }
        }
        if self.ends.len() != catalog.order.len().div_ceil(20) || ends.len() != catalog.events.len()
        {
            return Err(bad());
        }
        if self.options.key == "reset_2day" {
            return Ok(catalog
                .order
                .iter()
                .copied()
                .filter(|bid| *bid == 93018)
                .collect());
        }
        let rows = catalog
            .order
            .iter()
            .map(|bid| (*bid, catalog.events[bid].remain, ends[bid]));
        let wanted = kind(&self.options.key)?;
        let mut selected = vec![];
        for (bid, actual) in classify_cadence(&self.cadence, self.at, rows)? {
            if actual.key() == wanted {
                if !catalog.events[&bid].raw["title"].is_string() {
                    return Err(bad());
                }
                selected.push(bid);
            }
        }
        Ok(selected)
    }
    pub(crate) fn validate(&self) -> Result<()> {
        if self.schema != 1
            || self.at == 0
            || (!activity(&self.options.key) && self.options.key != "reset_2day")
            || Options::parse(&self.options.key, Some(&self.options.raw))? != self.options
            || !self.cadence.is_object()
            || self.classified()? != self.selected
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn require_source(&self, source: &Value) -> Result<()> {
        self.validate()?;
        if Options::parse(
            &self.options.key,
            source["completeTaskRows"].get(&self.options.key),
        )? != self.options
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn require_catalog(&self, current: &Catalog) -> Result<()> {
        self.validate()?;
        Catalog::parse(self.catalog.value(16601)?)?.recheck(current)
    }
    pub(crate) fn expiry(&self) -> Result<Option<u32>> {
        let mut values = vec![];
        for fact in &self.ends {
            for row in fact.value(16605)?["status"].as_array().ok_or_else(bad)? {
                if self.selected.contains(&n(row, "bid")?) {
                    let end = n(row, "end_time")?;
                    if end > 0 {
                        values.push(end);
                    }
                }
            }
        }
        Ok(values.into_iter().min())
    }
    pub(crate) fn event(&self, bid: u32) -> Result<Event> {
        Catalog::parse(self.catalog.value(16601)?)?
            .events
            .get(&bid)
            .cloned()
            .ok_or_else(bad)
    }
}
fn cadence_days(data: &Value, bid: u32, inferred: &BTreeMap<u32, i64>) -> Result<i64> {
    if let Some(row) = data
        .get("per_bid")
        .and_then(|v| v.get(bid.to_string()))
        .filter(|v| v.is_object())
    {
        if let Some(days) = row.get("period_days").filter(|v| !v.is_null()) {
            return days
                .as_i64()
                .or_else(|| days.as_str().and_then(|v| v.parse().ok()))
                .ok_or_else(bad);
        }
    }
    if let Some(rows) = data.get("buckets").and_then(Value::as_object) {
        for (k, row) in rows {
            if row
                .get("bids")
                .and_then(Value::as_array)
                .is_some_and(|bids| {
                    bids.iter()
                        .any(|v| v == &json!(bid) || v == &json!(bid.to_string()))
                })
            {
                return row
                    .get("period_days")
                    .filter(|v| !v.is_null())
                    .map(|v| v.as_i64().ok_or_else(bad))
                    .unwrap_or(Ok(match k.as_str() {
                        "permanent" => 0,
                        "daily" => 1,
                        "weekly" => 7,
                        "biweekly" => 14,
                        _ => -1,
                    }));
            }
        }
    }
    Ok(*inferred.get(&bid).unwrap_or(&-1))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Cadence {
    Weekly,
    Biweekly,
    Daily,
    Permanent,
    Other,
}
impl Cadence {
    fn key(self) -> &'static str {
        match self {
            Self::Weekly => "weekly",
            Self::Biweekly => "biweekly",
            Self::Daily => "daily",
            Self::Permanent => "permanent",
            Self::Other => "other",
        }
    }
}
pub(crate) fn classify_cadence(
    data: &Value,
    now: u32,
    rows: impl IntoIterator<Item = (u32, u32, u32)>,
) -> Result<Vec<(u32, Cadence)>> {
    let rows: Vec<_> = rows.into_iter().collect();
    let inferred = infer(rows.iter().map(|&(bid, remain, _)| (bid, remain)), now);
    rows.into_iter()
        .map(|(bid, _, absolute_end)| {
            let days = cadence_days(data, bid, &inferred)?;
            let days = if absolute_end == 0 && bid != 993107 {
                0
            } else if days == 0 {
                if bid == 993107 {
                    7
                } else {
                    -1
                }
            } else {
                days
            };
            Ok((
                bid,
                match days {
                    0 => Cadence::Permanent,
                    1 => Cadence::Daily,
                    7 => Cadence::Weekly,
                    14 => Cadence::Biweekly,
                    _ => Cadence::Other,
                },
            ))
        })
        .collect()
}
fn infer(rows: impl IntoIterator<Item = (u32, u32)>, now: u32) -> BTreeMap<u32, i64> {
    let mut buckets = Vec::<(u64, Vec<u32>)>::new();
    let mut result = BTreeMap::new();
    for (bid, remain) in rows {
        if remain == 0 {
            result.insert(bid, 0);
            continue;
        }
        let end = (u64::from(now) + u64::from(remain)) / 60 * 60;
        if let Some((_, rows)) = buckets.iter_mut().find(|(at, _)| *at == end) {
            rows.push(bid);
        } else {
            buckets.push((end, vec![bid]));
        }
    }
    let Some((_, (base, _))) = buckets
        .iter()
        .enumerate()
        .max_by(|(ai, a), (bi, b)| a.1.len().cmp(&b.1.len()).then_with(|| bi.cmp(ai)))
    else {
        return result;
    };
    for (end, rows) in &buckets {
        let diff = (*end as f64 - *base as f64) / 86400.;
        let days = diff.round_ties_even() as i64;
        let period = match days {
            0 => 7,
            7 => 14,
            14 => 21,
            _ => -1,
        };
        for bid in rows {
            result.insert(*bid, period);
        }
    }
    result
}
pub(crate) const RESET_READS: [u16; 15] = [
    11320, 20200, 20600, 21300, 23900, 24204, 24300, 24312, 24900, 24952, 25000, 25200, 25600,
    28602, 29620,
];
pub(crate) fn reset_rows(key_value: &str, catalog: &Value) -> Result<Vec<Value>> {
    let selected = kind(key_value)?;
    if activity(key_value) || key_value == "reset_2day" {
        return Err(bad());
    }
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let codec = Codec::bundled().map_err(|_| bad())?;
    for raw in catalog[selected].as_array().ok_or_else(bad)? {
        let mut row = raw.clone();
        let name = raw["system"]
            .as_str()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(bad)?;
        let module = raw["module"].as_str().ok_or_else(bad)?;
        if !seen.insert(name) {
            return Err(bad());
        }
        let mut commands = raw["cmds"]
            .as_array()
            .ok_or_else(bad)?
            .iter()
            .map(|v| {
                v.as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .filter(|v| *v > 0)
                    .ok_or_else(bad)
            })
            .collect::<Result<Vec<_>>>()?;
        if commands.iter().copied().collect::<BTreeSet<_>>().len() != commands.len() {
            return Err(bad());
        }
        row["catalogSystem"] = json!(name);
        if module == "planesafk" && commands == [28600] {
            commands = vec![28602];
            row["correctedLegacyAction"] = json!(28600);
        }
        if module == "planes" && commands == [23100] {
            commands.clear();
            row["referenceReason"] = json!("旧位面目录，当前使用星際開拓，未发旧查询");
        }
        for command in &commands {
            if !RESET_READS.contains(command)
                || codec
                    .schema
                    .send
                    .get(&command.to_string())
                    .is_none_or(|v| !v.is_empty())
                || !codec.schema.recv.contains_key(&command.to_string())
            {
                return Err(bad());
            }
        }
        row["queries"] = json!(commands);
        row["status"] = json!(if commands.is_empty() {
            "catalog-reference"
        } else {
            "pending"
        });
        out.push(row);
    }
    Ok(out)
}
pub(crate) fn canonical_keys(keys: Vec<String>) -> Vec<String> {
    let grouped = keys.iter().any(|key| key == "reset_2day");
    let mut seen = false;
    let mut endless_seen = false;
    keys.into_iter()
        .filter_map(|key| {
            let key = if key == "heroexpedit" {
                "interstellar".to_owned()
            } else if key == "endless" {
                "endless2".to_owned()
            } else {
                key
            };
            if grouped && matches!(key.as_str(), "interstellar" | "labyrinth") {
                return None;
            }
            if key == "interstellar" {
                if seen {
                    return None;
                }
                seen = true;
            }
            if key == "endless2" {
                if endless_seen {
                    return None;
                }
                endless_seen = true;
            }
            Some(key)
        })
        .collect()
}
#[cfg(test)]
#[path = "cycle_groups_tests.rs"]
mod tests;
