//! Current Python chains, native holiday boss and group10 lottery; one retained owner.
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "多玩法 / 假面舞會 / 萬靈圖譜原生进度、消耗或交付未确认；原尝试保留".into()
}
pub(crate) fn n(v: &Value, k: &str) -> Result<u32> {
    v.get(k)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
pub(crate) fn list<'a>(v: &'a Value, k: &str) -> Result<&'a Vec<Value>> {
    v.get(k).and_then(Value::as_array).ok_or_else(bad)
}
pub(crate) fn native<'a>(codec: &Codec, p: &'a Packet) -> Result<&'a Value> {
    if codec.schema.recv.get(&p.command.to_string())
        != Codec::bundled()
            .map_err(|_| bad())?
            .schema
            .recv
            .get(&p.command.to_string())
    {
        return Err(bad());
    }
    crate::economic_resources::complete_native_packet(codec, p).map_err(|_| bad())
}
#[path = "additional_play_battle.rs"]
pub(crate) mod battle;
#[path = "additional_play_claims.rs"]
pub(crate) mod claims;
#[path = "additional_play_resources.rs"]
pub(crate) mod resources;
pub(crate) fn rules() -> Result<&'static Value> {
    static R: std::sync::OnceLock<Result<Value>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let v: Value =
            serde_json::from_str(include_str!("additional_play_rules.json")).map_err(|_| bad())?;
        if v["schema"] != 1
            || v["totem"]["group"] != 10
            || v["totem"]["item"] != 500098
            || v["totem"]["single"] != json!([3, 300])
            || v["valentine"]["battleType"] != 41
        {
            return Err(bad());
        }
        Ok(v)
    })
    .as_ref()
    .map_err(Clone::clone)
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Task {
    Chains,
    Valentine,
    Totem,
}
impl Task {
    pub(crate) fn parse(s: &str) -> Result<Self> {
        match s {
            "chains" => Ok(Self::Chains),
            "valentine" => Ok(Self::Valentine),
            "totem" => Ok(Self::Totem),
            _ => Err(bad()),
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Chains => "chains",
            Self::Valentine => "valentine",
            Self::Totem => "totem",
        }
    }
    pub(crate) fn combat(self) -> u32 {
        41
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) task: Task,
    pub(crate) dry: bool,
    pub(crate) max: u32,
    pub(crate) max_buy: u32,
    pub(crate) budget: u32,
    pub(crate) times: u32,
    pub(crate) payment: u32,
    pub(crate) rounds: u32,
    pub(crate) allow_buy: bool,
    pub(crate) allow_items: bool,
    pub(crate) allow_diamonds: bool,
    pub(crate) wait: u32,
    raw: Value,
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|v| v != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

impl Options {
    pub(crate) fn parse(task: Task, raw: Option<&Value>) -> Result<Self> {
        let raw = raw.cloned().unwrap_or(Value::Null);
        let map = if raw.is_null() || task == Task::Chains && !truth(&raw) {
            None
        } else {
            Some(raw.as_object().ok_or_else(bad)?)
        };
        let num = |k, d, max| {
            map.and_then(|m| m.get(k)).map_or(Ok(d), |v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n <= max)
                    .ok_or_else(bad)
            })
        };
        let flag = |k, d| {
            map.and_then(|m| m.get(k))
                .map_or(Ok(d), |v| v.as_bool().ok_or_else(bad))
        };
        let dry = if task == Task::Chains {
            map.and_then(|m| m.get("dry_run")).is_some_and(truth)
        } else {
            flag("dry_run", task == Task::Totem)?
        };
        let allow_buy = if task == Task::Valentine {
            flag("allow_buy", false)?
        } else {
            false
        };
        let max_buy = if task == Task::Valentine {
            num("max_buy", 0, 2)?
        } else {
            0
        };
        let budget = if task == Task::Chains {
            0
        } else {
            num(
                "max_diamonds",
                0,
                if task == Task::Valentine { 400 } else { 100000 },
            )?
        };
        if task == Task::Valentine && max_buy > 0 && (!allow_buy || budget == 0) {
            return Err(bad());
        }
        let times = if task == Task::Totem {
            num("times", 1, 10)?
        } else {
            1
        };
        let payment = if task == Task::Totem {
            num("use_type", 1, 2)?
        } else {
            1
        };
        if task == Task::Totem && (![0, 1, 10].contains(&times) || ![1, 2].contains(&payment)) {
            return Err(bad());
        }
        Ok(Self {
            task,
            dry,
            max: if task == Task::Valentine {
                num("max_fights", 2, 4)?
            } else {
                0
            },
            max_buy,
            budget,
            times,
            payment,
            rounds: if task == Task::Totem {
                num("rounds", 1, 20)?
            } else {
                0
            },
            allow_buy,
            allow_items: task == Task::Totem && flag("allow_items", false)?,
            allow_diamonds: task == Task::Totem && flag("allow_diamonds", false)?,
            wait: 90,
            raw,
        })
    }
    pub(crate) fn saved(&self) -> &Value {
        &self.raw
    }
    pub(crate) fn writes(&self) -> bool {
        !self.dry
            && match self.task {
                Task::Chains => true,
                Task::Valentine => self.max > 0,
                Task::Totem => {
                    self.times > 0
                        && self.rounds > 0
                        && if self.payment == 1 {
                            self.allow_items
                        } else {
                            self.allow_diamonds
                        }
                }
            }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {
    pub(crate) command: u16,
    pub(crate) values: Value,
    pub(crate) floor: u64,
    pub(crate) through: u64,
    pub(crate) body: Vec<u8>,
    pub(crate) wire: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control {
    pub(crate) command: u16,
    pub(crate) token: u64,
    pub(crate) floor: u64,
    pub(crate) body: Vec<u8>,
    pub(crate) wire: Vec<u8>,
}
pub(crate) fn query_specs(task: Task, phase: u32) -> Result<Vec<(u16, Value)>> {
    Ok(match task {
        Task::Chains => match phase {
            0 => vec![(25200, json!({}))],
            1 => vec![(24900, json!({})), (24952, json!({}))],
            2 => vec![(28616, json!({}))],
            3 => vec![(24220, json!({}))],
            4 => vec![(26500, json!({}))],
            5 => [5, 1, 2, 3, 4].map(|t| (23903, json!({"type":t}))).to_vec(),
            6 => vec![(13300, json!({}))],
            _ => return Err(bad()),
        },
        Task::Valentine => vec![
            (16601, json!({})),
            (28800, json!({})),
            (11211, json!({"type":33})),
            (11025, json!({})),
            (20030, json!({})),
        ],
        Task::Totem => vec![(16601, json!({})), (16603, json!({"bid":993066}))],
    })
}
pub(crate) fn query_allowed(task: Task, phase: u32, c: u16, v: &Value) -> Result<()> {
    if matches!(c, 1199 | 10300 | 10500..=10503) && v == &json!({})
        || query_specs(task, phase)?
            .iter()
            .any(|(code, values)| *code == c && values == v)
    {
        Ok(())
    } else {
        Err(bad())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(crate) enum Plan {
    Claim {
        command: u16,
        values: Value,
        #[serde(deserialize_with="claim_reward_map")]
        rewards: BTreeMap<u32, u64>,
    },
    Buy,
    Challenge {
        target: u32,
    },
    Draw {
        count: u32,
        payment: u32,
        cost: u32,
    },
}
// Internally tagged serde enums buffer JSON object keys as strings. Preserve
// the original numeric-key JSON bytes while decoding the typed reward map.
fn claim_reward_map<'de,D:serde::Deserializer<'de>>(deserializer:D)->std::result::Result<BTreeMap<u32,u64>,D::Error>{
 let entries=BTreeMap::<String,u64>::deserialize(deserializer)?;let mut out=BTreeMap::new();
 for(id,count)in entries {let numeric=id.parse::<u32>().map_err(serde::de::Error::custom)?;
 if numeric==0||numeric.to_string()!=id||count==0{return Err(serde::de::Error::custom("invalid canonical claim reward"));}out.insert(numeric,count);}
 Ok(out)
}
impl Plan {
    pub(crate) fn command(&self, _: Task) -> u16 {
        match self {
            Self::Claim { command, .. } => *command,
            Self::Buy => 28803,
            Self::Challenge { .. } => 28801,
            Self::Draw { .. } => 29352,
        }
    }
    pub(crate) fn commands(&self, t: Task) -> Result<Vec<u16>> {
        Ok(vec![self.command(t)])
    }
    pub(crate) fn values(&self, _: Task, b: &Snapshot) -> Result<Value> {
        Ok(match self {
            Self::Claim { values, .. } => values.clone(),
            Self::Buy => json!({}),
            Self::Draw { count, payment, .. } => {
                json!({"group_id":10,"type1":payment,"type2":if *count==10{2}else{1}})
            }
            Self::Challenge { target } => {
                let form = b.value(11211)?;
                json!({"id":target,"formation_type":form["formation_type"],"pos_info":form["pos_info"],"hallows_id":form["hallows_id"]})
            }
        })
    }
    pub(crate) fn cost(&self) -> u64 {
        match self {
            Self::Buy => 200,
            Self::Draw { cost, .. } => u64::from(*cost),
            _ => 0,
        }
    }
    pub(crate) fn battle(&self) -> bool {
        matches!(self, Self::Challenge { .. })
    }
    pub(crate) fn item_cost(&self) -> Option<(u32, u64)> {
        match self {
            Self::Draw {
                count, payment: 1, ..
            } => Some((500098, u64::from(*count))),
            _ => None,
        }
    }
}
pub(crate) fn catalog_entry(task: Task, catalog: &Value) -> Result<Option<Value>> {
    let mut bids = BTreeSet::new();
    let mut found = None;
    for row in list(catalog, "holiday_list")? {
        let bid = n(row, "bid")?;
        if bid == 0 || !bids.insert(bid) {
            return Err(bad());
        }
        if task == Task::Valentine && (bid == 93050 || row["panel_type"] == 150)
            || task == Task::Totem && bid == 993066
        {
            if found.replace(row.clone()).is_some() {
                return Err(bad());
            }
        }
    }
    let Some(entry) = found else {
        return Ok(None);
    };
    if n(&entry, "remain_sec")? == 0 {
        return Ok(None);
    }
    if task == Task::Valentine
        && (entry["bid"] != 93050
            || entry["panel_type"] != 150
            || rules()?["valentine"]["camps"][n(&entry, "camp_id")?.to_string()].is_null())
    {
        return Err(bad());
    }
    Ok(Some(entry))
}
pub(crate) fn valentine_state(entry: &Value, state: &Value) -> Result<()> {
    let rule = &rules()?["valentine"]["camps"][n(entry, "camp_id")?.to_string()]
        [n(state, "id")?.to_string()];
    if rule.is_null()
        || n(state, "time")? > n(rule, "time")? + n(rule, "buy_time")?
        || n(state, "buy_time")? > n(rule, "buy_time")?
    {
        return Err(bad());
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) role: Value,
    pub(crate) now: u32,
    pub(crate) task: Task,
    pub(crate) phase: u32,
    pub(crate) pages: BTreeMap<String, Value>,
    pub(crate) resources: resources::Resources,
    pub(crate) cursor: u64,
}
impl Snapshot {
    pub(crate) fn value(&self, c: u16) -> Result<&Value> {
        self.pages.get(&c.to_string()).ok_or_else(bad)
    }
    pub(crate) fn cycle(&self) -> Result<Option<(Value, u32)>> {
        let Some(entry) = catalog_entry(self.task, self.value(16601)?)? else {
            return Ok(None);
        };
        if self.task == Task::Valentine {
            valentine_state(&entry, self.value(28800)?)?;
            return Ok(Some((entry.clone(), n(&entry, "remain_sec")?)));
        }
        let state = self.value(16603)?;
        if state["bid"] != 993066
            || list(state, "args")?.len() < 2
            || state["args"][0]["args_val"] != 10
            || n(&state["args"][1], "args_val")? > 10
        {
            return Err(bad());
        }
        let remaining = n(state, "remain_sec")?
            .min(n(&entry, "remain_sec")?)
            .saturating_sub(86400);
        if remaining == 0 {
            Ok(None)
        } else {
            Ok(Some((entry, remaining)))
        }
    }
    pub(crate) fn select(&self, o: &Options) -> Result<Option<Plan>> {
        if self.task != o.task || !o.writes() {
            return Ok(None);
        }
        match self.task {
            Task::Chains => claims::select(self),
            Task::Valentine => {
                if self.cycle()?.is_none() {
                    return Ok(None);
                }
                if self.value(20030)?["is_in_combat"] != 0 {
                    return Err(bad());
                }
                claims::formation(self.value(11211)?, self.value(11025)?)?;
                let state = self.value(28800)?;
                if n(state, "time")? > 0 {
                    Ok(Some(Plan::Challenge {
                        target: n(state, "id")?,
                    }))
                } else if o.allow_buy
                    && o.max_buy > 0
                    && o.budget >= 200
                    && n(state, "buy_time")? > 0
                    && self.resources.total(3)? >= 200
                {
                    Ok(Some(Plan::Buy))
                } else {
                    Ok(None)
                }
            }
            Task::Totem => {
                if self.cycle()?.is_none() {
                    return Ok(None);
                }
                let count = o.times;
                let cost = if o.payment == 2 {
                    if count == 10 {
                        2700
                    } else {
                        300
                    }
                } else {
                    0
                };
                if o.payment == 1 && self.resources.bag_total(10500,500098)? < u64::from(count)
                    || o.payment == 2
                        && (self.resources.total(3)? < u64::from(cost)
                            || n(&self.value(16603)?["args"][1], "args_val")? < count
                            || cost > o.budget)
                {
                    return Ok(None);
                }
                Ok(Some(Plan::Draw {
                    count,
                    payment: o.payment,
                    cost,
                }))
            }
        }
    }
}
pub(crate) fn partner_groups(codec:&Codec,groups:&[&Packet])->Result<Value>{
 let mut rows=BTreeMap::new();let mut merged=None;
 for packet in groups {let value=native(codec,packet)?;let mut seen=BTreeSet::new();for row in list(value,"partners")? {let id=n(row,"partner_id")?;if id==0||n(row,"bid")?==0||!seen.insert(id){return Err(bad());}rows.insert(id,row.clone());}merged=Some(value.clone());}
 let mut merged=merged.ok_or_else(bad)?;merged["partners"]=json!(rows.into_values().collect::<Vec<_>>());Ok(merged)
}
pub(crate) fn snapshot(
    codec: &Codec,
    role: &Role,
    task: Task,
    phase: u32,
    packets: &[Packet],
    reads: &[Read],
) -> Result<Snapshot> {
    if packets.is_empty() || reads.is_empty() || packets.len() > 16384 || reads.len() > 128 {
        return Err(bad());
    }
    let mut seq = packets[0].sequence.checked_sub(1).ok_or_else(bad)?;
    for p in packets {
        if p.sequence != seq + 1 {
            return Err(bad());
        }
        seq = p.sequence;
        native(codec, p)?;
    }
    let mut cursor = packets[0].sequence - 1;
    let mut pages = BTreeMap::new();
    let mut bags = vec![];
    let mut signature = None;
    let mut clock = 0;
    for r in reads {
        query_allowed(task, phase, r.command, &r.values)?;
        if r.floor != cursor
            || r.through <= cursor
            || r.body != codec.encode(r.command, &r.values).map_err(|_| bad())?
        {
            return Err(bad());
        }
        if let Some((i, t)) = crate::usegift::outbound(codec, r.command, &r.wire, &r.body)? {
            if signature.is_some_and(|old: u32| old.checked_add(1) != Some(i))
                || clock > 0 && (t < clock || u64::from(t) >= u64::from(clock) + 9)
            {
                return Err(bad());
            }
            signature = Some(i);
        }
        let window = packets
            .iter()
            .filter(|p| r.floor < p.sequence && p.sequence <= r.through)
            .cloned()
            .collect::<Vec<_>>();
        if window.last().is_none_or(|p| p.sequence != r.through) {
            return Err(bad());
        }
        for c in if r.command == 10300 {
            vec![10301, 10302]
        } else {
            vec![r.command]
        } {
            let hits = window.iter().filter(|p| p.command == c).collect::<Vec<_>>();
            if hits.is_empty() || c!=11025&&hits.len()!=1 {
                return Err(bad());
            }
            let key = if c == 23903 {
                format!("23903:{}", r.values["type"])
            } else {
                c.to_string()
            };
            pages.insert(key, if c==11025 {partner_groups(codec,&hits)?} else {native(codec,hits[0])?.clone()});
        }
        if r.command == 1199 {
            let next = n(&pages["1199"], "time")?;
            if next == 0
                || next < clock
                || clock > 0
                    && crate::spending::server_day(i64::from(next)).ok()
                        != crate::spending::server_day(i64::from(clock)).ok()
            {
                return Err(bad());
            }
            clock = next;
        }
        if (10500..=10503).contains(&r.command) {
            bags.push((r.command, window));
        }
        cursor = r.through;
    }
    if cursor != seq {
        return Err(bad());
    }
    let observed = pages.get("10301").ok_or_else(bad)?;
    if observed["rid"] != role.rid
        || observed["srv_id"] != role.server_id
        || observed["name"] != role.name
    {
        return Err(bad());
    }
    let from = reads
        .iter()
        .find(|r| r.command == 10500)
        .ok_or_else(bad)?
        .floor;
    let through = reads
        .iter()
        .rev()
        .find(|r| r.command == 10300)
        .ok_or_else(bad)?
        .through;
    if packets.iter().any(|p| {
        from < p.sequence && p.sequence <= through && matches!(p.command, 10305 | 10510..=10512)
    }) {
        return Err(bad());
    }
    let resources =
        resources::Resources::capture(codec, pages.get("10302").ok_or_else(bad)?, &bags)?;
    Ok(Snapshot {
        role: observed.clone(),
        now: clock,
        task,
        phase,
        pages,
        resources,
        cursor,
    })
}
pub(crate) fn pairs(v: &Value) -> Result<BTreeMap<u32, u64>> {
    let mut out = BTreeMap::new();
    for row in v.as_array().ok_or_else(bad)? {
        let id = row[0]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(bad)?;
        let num = row[1].as_u64().filter(|n| *n > 0).ok_or_else(bad)?;
        let sum = out.entry(id).or_insert(0u64);
        *sum = sum.checked_add(num).ok_or_else(bad)?;
    }
    Ok(out)
}

pub(crate) fn ack_key(command: u16) -> &'static str {
    match command {
        28801 | 28803 | 24953 | 28617 => "flag",
        24221 | 26506 => "result",
        _ => "code",
    }
}

#[cfg(test)]
#[path = "additional_play_tests.rs"]
mod tests;
