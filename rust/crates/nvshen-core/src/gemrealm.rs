//! Five native rooms, exact saved targets/budgets; no stored record grants a sender.
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "寶石秘境来源、目标、次数或交付未确认；原尝试保留".into()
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
#[path = "gemrealm_battle.rs"]
pub(crate) mod battle;
#[path = "gemrealm_auto.rs"]
pub(crate) mod auto;
#[path = "gemrealm_resources.rs"]
pub(crate) mod resources;
#[path = "gemrealm_targets.rs"]
pub(crate) mod targets;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Task {
    Gem,
}
impl Task {
    pub(crate) fn parse(s: &str) -> Result<Self> {
        if s == "gemrealm" {
            Ok(Self::Gem)
        } else {
            Err(bad())
        }
    }
    pub(crate) fn key(self) -> &'static str {
        "gemrealm"
    }
    pub(crate) fn combat(self) -> u32 {
        30
    }
    pub(crate) fn state_command(self) -> u16 {
        30704
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GemShortcut {
    target_name: String,
    cutoff_hours: f64,
}

impl GemShortcut {
    pub fn new(target_name: String, cutoff_hours: f64) -> Result<Self> {
        let input = Self { target_name: target_name.trim().to_owned(), cutoff_hours };
        input.validate()?;
        Ok(input)
    }

    pub(crate) fn normalized(self) -> Result<Self> {
        Self::new(self.target_name, self.cutoff_hours)
    }

    fn validate(&self) -> Result<()> {
        if self.target_name.chars().count() > 128
            || self.target_name.chars().any(char::is_control)
            || self.target_name != self.target_name.trim()
            || !self.cutoff_hours.is_finite()
            || !(0.0 < self.cutoff_hours && self.cutoff_hours <= 24.0)
        {
            return Err("寶石專殺目标或截止小时数无效，未执行".into());
        }
        Ok(())
    }

    pub(crate) fn apply(&self, saved: &Value) -> Result<Value> {
        self.validate()?;
        let mut row = saved.as_object().cloned().ok_or_else(bad)?;
        if row.contains_key("caretaker") || row.contains_key("_care") || row.contains_key(AUTO_OCCUPY) {
            return Err("寶石專殺不能覆盖托管参数，未执行".into());
        }
        for (key, value) in [
            ("dry_run", json!(false)),
            ("do_occupy", json!(true)),
            ("do_rob", json!(true)),
            ("target_name", json!(self.target_name)),
            ("nemesis_name", json!("")),
            ("target_rid", json!(0)),
            ("assassinate", json!(!self.target_name.is_empty())),
            ("cutoff_hours", json!(self.cutoff_hours)),
        ] {
            row.insert(key.into(), value);
        }
        Ok(Value::Object(row))
    }
}

const AUTO_OCCUPY: &str = "_auto_occupy";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoGemOccupation {
    dry_run: bool,
    vip_gate: u32,
    buy: bool,
    max_buy: u32,
    #[serde(default)]
    page_offset: u32,
}

impl AutoGemOccupation {
    pub fn new(dry_run: bool, vip_gate: u32, buy: bool, max_buy: u32) -> Result<Self> {
        let input = Self { dry_run, vip_gate, buy, max_buy, page_offset: 0 };
        input.validate()?;
        Ok(input)
    }

    fn validate(&self) -> Result<()> {
        if !(1..=15).contains(&self.vip_gate) || self.max_buy > 4 || self.page_offset >= 5 {
            return Err("自动上宝石的 VIP 分界或购买上限无效".into());
        }
        Ok(())
    }

    pub(crate) fn for_row(&mut self, index: usize) {
        self.page_offset = (index % 5) as u32;
    }

    fn overrides(&self) -> [(&'static str, Value); 15] {
        [
            ("dry_run", json!(self.dry_run)),
            ("do_occupy", json!(true)),
            ("do_rob", json!(false)),
            ("buy_rob", json!(self.buy && !self.dry_run)),
            ("max_buy", json!(if self.buy && !self.dry_run { self.max_buy } else { 0 })),
            ("max_act", json!(1)),
            ("max_robs", json!(0)),
            ("scan_max", json!(80)),
            ("optimize_team", json!(false)),
            ("list_players", json!(false)),
            ("show_detail", json!(false)),
            ("tiers", json!("")),
            ("target_name", json!("")),
            ("nemesis_name", json!("")),
            ("target_rid", json!(0)),
        ]
    }

    pub(crate) fn apply(&self, saved: &Value) -> Result<Value> {
        self.validate()?;
        let mut row = saved.as_object().cloned().ok_or_else(bad)?;
        if ["caretaker", "_care", AUTO_OCCUPY].iter().any(|key| row.contains_key(*key)) {
            return Err("自动上宝石不能覆盖托管参数".into());
        }
        row.extend(self.overrides().into_iter().map(|(key, value)| (key.into(), value)));
        row.insert("assassinate".into(), json!(false));
        row.insert(AUTO_OCCUPY.into(), json!(self));
        Ok(Value::Object(row))
    }

    pub(crate) fn vip(&self, role: &Value) -> Result<u16> {
        u16::try_from(n(role, "vip_lev")?).map_err(|_| bad())
    }

    pub(crate) fn policy(&self, role: &Value) -> Result<auto::Policy> {
        self.validate()?;
        auto::Policy::from_role(role, self.vip_gate as u8, self.page_offset as usize)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Options {
    pub(crate) task: Task,
    pub(crate) dry: bool,
    pub(crate) occupy: bool,
    pub(crate) rob: bool,
    pub(crate) buy: bool,
    pub(crate) optimize: bool,
    pub(crate) max: u32,
    pub(crate) max_robs: u32,
    pub(crate) max_buy: u32,
    pub(crate) scan: u32,
    pub(crate) wait: u32,
    pub(crate) tiers: BTreeSet<u32>,
    pub(crate) target_name: String,
    pub(crate) target_rid: u32,
    pub(crate) exact: bool,
    pub(crate) assassinate: bool,
    pub(crate) cutoff: f64,
    pub(crate) list_players: bool,
    pub(crate) detail: bool,
    pub(crate) care: Option<Value>,
    pub(crate) auto_occupy: Option<AutoGemOccupation>,
    raw: Value,
}
impl Options {
    pub(crate) fn parse(task: Task, raw: Option<&Value>) -> Result<Self> {
        let raw = raw.cloned().unwrap_or_else(|| json!({}));
        let m = raw.as_object().ok_or_else(bad)?;
        let flag = |k, d| m.get(k).map_or(Ok(d), |v| v.as_bool().ok_or_else(bad));
        let num = |k, d, max| {
            m.get(k).map_or(Ok(d), |v| {
                v.as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|v| *v <= max)
                    .ok_or_else(bad)
            })
        };
        if m.get("target_name").is_some_and(|v|!v.is_null()&&v!=&json!(false)&&v!=&json!(0)&&v!=&json!([])&&v!=&json!({})&&!v.is_string()){return Err(bad());}
        let target_name = m
            .get("target_name")
            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            .or_else(|| m.get("nemesis_name"))
            .map_or(Ok(String::new()), |v| {
                v.as_str().map(|s| s.trim().to_owned()).ok_or_else(bad)
            })?;
        let target_rid = m
            .get("target_rid")
            .or_else(|| m.get("nemesis_id"))
            .filter(|v| !v.is_null())
            .map_or(Ok(0), |v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(bad)
            })?;
        let exact = m
            .get("target_name")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        let cutoff = m
            .get("cutoff_hours")
            .map_or(Some(7.0), Value::as_f64)
            .filter(|n| n.is_finite() && *n > 0.0 && *n <= 24.0)
            .ok_or_else(bad)?;
        let mut tiers = BTreeSet::new();
        let names = m
            .get("tiers")
            .map_or(Some(""), Value::as_str)
            .ok_or_else(bad)?;
        for token in names
            .replace('，', ",")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tiers.insert(match token.to_lowercase().as_str() {
                "高" | "高级" | "高級" | "high" => 3,
                "中" | "中级" | "中級" | "mid" => 2,
                "低" | "初级" | "初級" | "普通" | "普" | "low" => 1,
                _ => return Err(bad()),
            });
        }
        let assassinate = flag("assassinate", false)?;
        if assassinate && target_name.is_empty() && target_rid == 0 {
            return Err("宝石专杀缺少目标，未攻击其他人".into());
        }
        let care = m.get("_care").cloned();
        if let Some(c) = &care {
            let mut profile = crate::care::defaults();
            profile["gem"] = c.clone();
            crate::care::validate(&profile)?;
        }
        let auto_occupy = m.get(AUTO_OCCUPY).map(|value|
            serde_json::from_value::<AutoGemOccupation>(value.clone()).map_err(|_| bad())
        ).transpose()?;
        if let Some(auto) = &auto_occupy {
            auto.validate()?;
            if care.is_some() || m.contains_key("caretaker") || m.get("assassinate") != Some(&json!(false))
                || auto.overrides().into_iter().any(|(key, value)| m.get(key) != Some(&value))
            {
                return Err(bad());
            }
        }
        Ok(Self {
            task,
            dry: flag("dry_run", true)?,
            occupy: flag("do_occupy", false)?,
            rob: flag("do_rob", false)?,
            buy: flag("buy_rob", false)?,
            optimize: flag("optimize_team", false)?,
            max: num("max_act", 1, 20)?,
            max_robs: num("max_robs", 3, 20)?,
            max_buy: num("max_buy", 0, 4)?,
            scan: num("scan_max", 80, 200)?,
            wait: num("battle_wait", 40, 120)?.min(20),
            tiers,
            target_name,
            target_rid,
            exact,
            assassinate,
            cutoff,
            list_players: flag("list_players", true)?,
            detail: flag("show_detail", false)?,
            care,
            auto_occupy,
            raw,
        })
    }
    pub(crate) fn saved(&self) -> &Value {
        &self.raw
    }
    pub(crate) fn writes(&self) -> bool {
        !self.dry && (self.occupy || self.rob) && self.max > 0
    }
    pub(crate) fn target(&self, t: &Value) -> Result<bool> {
        Ok((self.target_rid == 0 || n(t, "rid")? == self.target_rid)
            && (self.target_name.is_empty()
                || targets::name_matches(
                    t["name"].as_str().ok_or_else(bad)?,
                    &self.target_name,
                    self.exact,
                )))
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
pub(crate) fn query_allowed(c: u16, v: &Value) -> Result<()> {
    let valid = match c {
        1199 | 10300 | 10500..=10503 | 30704 | 30705 | 20030 | 11025 => v == &json!({}),
        11211 => v == &json!({"type":30}),
        20060 => v == &json!({"combat_type":30}),
        30700 => {
            n(v, "page_id").is_ok_and(|n| (1..=5).contains(&n))
                && v.as_object().is_some_and(|m| m.len() == 1)
        }
        30706 => location(v, false).is_ok() && v.as_object().is_some_and(|m| m.len() == 2),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(bad())
    }
}
pub(crate) fn location(v: &Value, empty: bool) -> Result<(u32, u32)> {
    let p = n(v, "page_id")?;
    let h = n(v, "hole_id")?;
    if empty && p == 0 && h == 0 || (1..=5).contains(&p) && (1..=16).contains(&h) {
        Ok((p, h))
    } else {
        Err(bad())
    }
}
pub(crate) fn owned(v: &Value) -> Result<(u32, u32)> {
    location(
        &json!({"page_id":v["occupy_page_id"],"hole_id":v["occupy_hole_id"]}),
        true,
    )
}
pub(crate) fn available(v: &Value) -> Result<u32> {
    n(v, "rob_cnt")?
        .checked_add(n(v, "rob_free_cnt")?)
        .ok_or_else(bad)
}
pub(crate) fn state(v: &Value) -> Result<()> {
    for k in [
        "rob_cnt",
        "rob_free_cnt",
        "rob_buy_cnt",
        "occupy_page_id",
        "occupy_hole_id",
        "occupy_time",
        "end_time",
        "multi_val",
        "privilege",
    ] {
        n(v, k)?;
    }
    owned(v)?;
    if n(v, "rob_buy_cnt")? > 4 {
        return Err(bad());
    }
    Ok(())
}
pub(crate) fn target(v: &Value) -> Result<()> {
    location(v, false)?;
    for k in ["rid", "left_time", "power", "occupy_begin_time"] {
        n(v, k)?;
    }
    v["name"].as_str().ok_or_else(bad)?;
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(crate) enum Plan {
    Buy,
    Abandon {
        target: Value,
    },
    Formation {
        values: Value,
    },
    Challenge {
        target: Value,
        rob_type: u32,
    },
    Resume {
        status_floor: u64,
        resume_sequence: u64,
        target: Value,
        rob_type: u32,
    },
}
impl Plan {
    pub(crate) fn command(&self, _: Task) -> u16 {
        match self {
            Self::Buy => 30701,
            Self::Abandon { .. } => 30702,
            Self::Formation { .. } => 11212,
            Self::Challenge { .. } => 30703,
            Self::Resume { .. } => 20028,
        }
    }
    pub(crate) fn commands(&self, t: Task) -> Result<Vec<u16>> {
        Ok(vec![self.command(t)])
    }
    pub(crate) fn values(&self, _: Task, b: &Snapshot) -> Result<Value> {
        Ok(match self {
            Self::Buy | Self::Resume { .. } => json!({}),
            Self::Abandon { .. } => {
                let (p, h) = owned(&b.state)?;
                json!({"page_id":p,"hole_id":h})
            }
            Self::Formation { values } => values.clone(),
            Self::Challenge { target, rob_type } => {
                json!({"page_id":target["page_id"],"hole_id":target["hole_id"],"rob_type":rob_type})
            }
        })
    }
    pub(crate) fn cost(&self) -> u64 {
        if matches!(self, Self::Buy) {
            200
        } else {
            0
        }
    }
    pub(crate) fn battle(&self) -> bool {
        matches!(self, Self::Challenge { .. } | Self::Resume { .. })
    }
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) role: Value,
    pub(crate) now: u32,
    pub(crate) state: Value,
    pub(crate) resources: resources::Resources,
    pub(crate) form: Value,
    pub(crate) roster: Option<Value>,
    pub(crate) target: Option<Value>,
    pub(crate) held: Option<Value>,
    pub(crate) logs: Value,
    pub(crate) global: Value,
    pub(crate) busy: Option<Value>,
    pub(crate) cursor: u64,
}
#[cfg(test)]
fn snapshot_refusal<T>(result: Result<T>, check: &str) -> Result<T> {
    if result.is_err() {
        eprintln!("[gem-snapshot] check={check}");
    }
    result
}

#[cfg(not(test))]
fn snapshot_refusal<T>(result: Result<T>, _: &str) -> Result<T> {
    result
}

pub(crate) fn snapshot(
    codec: &Codec,
    role: &Role,
    _: Task,
    packets: &[Packet],
    reads: &[Read],
) -> Result<Snapshot> {
    if packets.is_empty() || reads.is_empty() || packets.len() > 16384 || reads.len() > 128 {
        return snapshot_refusal(Err(bad()), "snapshot-size");
    }
    let mut seq = packets[0].sequence.checked_sub(1).ok_or_else(bad)?;
    for p in packets {
        if p.sequence != seq + 1 {
            return snapshot_refusal(Err(bad()), "packet-sequence");
        }
        seq = p.sequence;
        snapshot_refusal(native(codec, p), "native-packet")?;
    }
    let mut cursor = packets[0].sequence - 1;
    let mut selected = BTreeMap::new();
    let mut bags = vec![];
    let mut signature = None;
    let mut clock = 0;
    for r in reads {
        snapshot_refusal(query_allowed(r.command, &r.values), "query-values")?;
        if r.floor != cursor
            || r.through <= cursor
            || r.body != codec.encode(r.command, &r.values).map_err(|_| bad())?
        {
            #[cfg(test)]
            eprintln!("[gem-snapshot-window] command={} floor={} cursor={cursor} through={}", r.command, r.floor, r.through);
            return snapshot_refusal(Err(bad()), "query-window-or-body");
        }
        if let Some((i, t)) = snapshot_refusal(crate::usegift::outbound(codec, r.command, &r.wire, &r.body), "query-wire")? {
            if signature.is_some_and(|old: u32| old.checked_add(1) != Some(i))
                || clock > 0 && (t < clock || u64::from(t) >= u64::from(clock) + 9)
            {
                #[cfg(test)]
                eprintln!("[gem-snapshot-signature] command={} index={i} prev_index={signature:?} delta_from_clock={}", r.command, i64::from(t) - i64::from(clock));
                return snapshot_refusal(Err(bad()), "signature-lineage");
            }
            signature = Some(i);
        }
        let window = packets
            .iter()
            .filter(|p| r.floor < p.sequence && p.sequence <= r.through)
            .cloned()
            .collect::<Vec<_>>();
        if window.last().is_none_or(|p| p.sequence != r.through) {
            return snapshot_refusal(Err(bad()), "reply-window-tail");
        }
        for c in if r.command == 10300 {
            vec![10301, 10302]
        } else {
            vec![r.command]
        } {
            let hit = window.iter().filter(|p| p.command == c).collect::<Vec<_>>();
            if hit.len() != 1 {
                #[cfg(test)]
                eprintln!("[gem-snapshot-reply] request={} reply={c} count={}", r.command, hit.len());
                return snapshot_refusal(Err(bad()), "reply-count");
            }
            selected.insert(c, hit[0].clone());
        }
        if r.command == 1199 {
            let next = n(selected[&1199].data.as_ref().ok_or_else(bad)?, "time")?;
            if next < clock
                || next == 0
                || clock > 0
                    && crate::spending::server_day(i64::from(next)).ok()
                        != crate::spending::server_day(i64::from(clock)).ok()
            {
                return snapshot_refusal(Err(bad()), "reply-clock-lineage");
            }
            clock = next;
        }
        if (10500..=10503).contains(&r.command) {
            bags.push((r.command, window));
        }
        cursor = r.through;
    }
    if cursor != seq {
        return snapshot_refusal(Err(bad()), "snapshot-tail");
    }
    let v = |c| {
        selected
            .get(&c)
            .and_then(|p| p.data.as_ref())
            .ok_or_else(bad)
    };
    let observed = v(10301)?;
    if observed["rid"] != role.rid
        || observed["srv_id"] != role.server_id
        || observed["name"] != role.name
    {
        return snapshot_refusal(Err(bad()), "snapshot-role");
    }
    snapshot_refusal(state(v(30704)?), "realm-state")?;
    let floor = reads
        .iter()
        .find(|r| r.command == 10500)
        .ok_or_else(bad)?
        .floor;
    let end = reads
        .iter()
        .rev()
        .find(|r| r.command == 10300)
        .ok_or_else(bad)?
        .through;
    if packets.iter().any(|p| {
        floor < p.sequence && p.sequence <= end && matches!(p.command, 10305 | 10510..=10512)
    }) {
        return snapshot_refusal(Err(bad()), "resource-push");
    }
    let own_location = owned(v(30704)?)?;
    let held = packets
        .iter()
        .filter(|p| p.command == 30706)
        .find_map(|p| {
            p.data
                .as_ref()
                .filter(|t| location(t, false).ok() == Some(own_location))
        })
        .cloned();
    let target = selected
        .get(&30706)
        .map(|p| p.data.clone().ok_or_else(bad))
        .transpose()?;
    if let Some(t) = &target {
        snapshot_refusal(crate::gemrealm::target(t), "target")?;
    }
    let form = v(11211)?.clone();
    snapshot_refusal(targets::formation(&form), "formation")?;
    let busy = selected
        .get(&20060)
        .map(|p| p.data.clone().ok_or_else(bad))
        .transpose()?;
    if let Some(b) = &busy {
        if b["combat_type"] != 30 || n(b, "type")? > 1 {
            return snapshot_refusal(Err(bad()), "battle-status");
        }
    }
    Ok(Snapshot {
        role: observed.clone(),
        now: clock,
        state: v(30704)?.clone(),
        resources: snapshot_refusal(resources::Resources::capture(codec, v(10302)?, &bags), "resources")?,
        form,
        roster: selected
            .get(&11025)
            .map(|p| p.data.clone().ok_or_else(bad))
            .transpose()?,
        target,
        held,
        logs: v(30705)?.clone(),
        global: v(20030)?.clone(),
        busy,
        cursor,
    })
}
impl Snapshot {
    pub(crate) fn select(&self, o: &Options) -> Result<Option<Plan>> {
        if !o.writes() {
            return Ok(None);
        }
        if n(&self.role, "lev")? < 60 || n(&self.state, "end_time")? <= self.now {
            return Ok(None);
        }
        if self.global["is_in_combat"] != 0 || self.busy.as_ref().is_none_or(|v| v["type"] != 0) {
            return Err(bad());
        }
        let Some(t) = &self.target else {
            return Ok(None);
        };
        if !o.target(t)? {
            return Err(bad());
        }
        let held = owned(&self.state)?;
        if let Some(auto) = &o.auto_occupy {
            if !auto.policy(&self.role)?.eligible(&self.state, t, &BTreeSet::new())? {
                return Ok(None);
            }
        }
        if o.care.is_some() && !o.assassinate && held != (0, 0) {
            return Ok(None);
        }
        let rob_type = if held == (0, 0) && o.occupy { 2 } else { 1 };
        if rob_type == 1 && (!o.rob || n(t, "rid")? == 0)
            || rob_type == 2
                && n(t, "rid")? > 0
                && o.target_name.is_empty()
                && o.target_rid == 0
                && o.care.as_ref().is_none_or(|c| c["allow_players"] != true)
        {
            return Ok(None);
        }
        if o.assassinate && held != (0, 0) {
            if n(t, "left_time")? == 0 || f64::from(n(t, "left_time")?) >= o.cutoff * 3600.0 {
                return Ok(None);
            }
        }
        if let Some(values) =
            targets::planned_formation(&self.form, self.roster.as_ref(), o.optimize)?
        {
            return Ok(Some(Plan::Formation { values }));
        }
        if available(&self.state)? == 0 {
            return if o.buy && o.max_buy > 0 && n(&self.state, "rob_buy_cnt")? < 4 {
                Ok(Some(Plan::Buy))
            } else {
                Ok(None)
            };
        }
        if o.assassinate && held != (0, 0) {
            return Ok(Some(Plan::Abandon { target: t.clone() }));
        }
        Ok(Some(Plan::Challenge {
            target: t.clone(),
            rob_type,
        }))
    }
    pub(crate) fn resume_target(&self, v: &Value) -> Result<Value> {
        if v["combat_type"] != 30
            || v["actor_role_name"] != self.role["name"]
            || !list(v, "objects")?.iter().any(|o| {
                o["owner_id"] == self.role["rid"]
                    && o["owner_srv_id"] == self.role["srv_id"]
                    && o["group"] == 1
            })
        {
            return Err(bad());
        }
        let t = self.target.as_ref().ok_or_else(bad)?;
        if n(t, "rid")? > 0
            && !list(v, "objects")?
                .iter()
                .any(|o| o["owner_id"] == t["rid"] && o["group"] == 2)
        {
            return Err(bad());
        }
        Ok(t.clone())
    }
}

/// In-memory caretaker options preserve every original opaque key in storage.
pub(crate) fn effective(raw: &Value, care: Option<&Value>) -> Result<Value> {
    if raw.get(AUTO_OCCUPY).is_some() {
        return Err(bad());
    }
    let rules = if let Some(c) = care {
        Some(c)
    } else if raw.get("caretaker").is_some() {
        if raw["caretaker"] != true {
            return Err(bad());
        }
        Some(raw.get("rules").ok_or_else(bad)?)
    } else {
        None
    };
    let Some(rules) = rules else {
        return Ok(raw.clone());
    };
    let mut profile = crate::care::defaults();
    profile["gem"] = rules.clone();
    let checked = crate::care::validate(&profile)?;
    let rules = &checked["gem"];
    let mut out = raw.as_object().cloned().ok_or_else(bad)?;
    for (k, v) in [
        ("dry_run", json!(false)),
        ("do_occupy", json!(true)),
        ("do_rob", rules["assassinate"].clone()),
        ("optimize_team", rules["optimize_team"].clone()),
        ("buy_rob", json!(false)),
        ("max_buy", json!(0)),
        ("max_act", json!(1)),
        ("max_robs", json!(1)),
        ("scan_max", json!(80)),
        ("battle_wait", json!(20)),
        ("list_players", json!(false)),
        ("show_detail", json!(false)),
        ("assassinate", rules["assassinate"].clone()),
        (
            "target_name",
            if rules["assassinate"] == true {
                rules["target_name"].clone()
            } else {
                json!("")
            },
        ),
        (
            "target_rid",
            if rules["assassinate"] == true {
                rules["target_rid"].clone()
            } else {
                json!(0)
            },
        ),
        (
            "cutoff_hours",
            if rules["assassinate"] == true {
                json!(24.0)
            } else {
                rules["cutoff_hours"].clone()
            },
        ),
        ("_care", rules.clone()),
    ] {
        out.insert(k.into(), v);
    }
    let tiers = list(rules, "tiers")?
        .iter()
        .map(|v| match v.as_u64() {
            Some(3) => Ok("high"),
            Some(2) => Ok("mid"),
            Some(1) => Ok("low"),
            _ => Err(bad()),
        })
        .collect::<Result<Vec<_>>>()?
        .join(",");
    out.insert("tiers".into(), json!(tiers));
    Ok(Value::Object(out))
}

#[cfg(test)]
mod one_shot_tests {
    use super::*;

    #[test]
    fn gemrealm_one_shot_selects_exact_name_and_retains_saved_budgets() {
        let saved = json!({
            "dry_run":true, "target_name":"Old", "target_rid":17, "nemesis_id":29,
            "nemesis_name":"Legacy", "max_act":0, "max_robs":2, "max_buy":1,
            "buy_rob":false, "optimize_team":false, "opaque":{"zero":0,"keep":null}
        });
        let effective = GemShortcut::new("  Target  ".into(), 6.5).unwrap().apply(&saved).unwrap();
        let options = Options::parse(Task::Gem, Some(&effective)).unwrap();
        assert!(options.assassinate && options.exact && options.occupy && options.rob);
        assert!(!options.dry && !options.buy && !options.optimize && !options.writes());
        assert_eq!((options.target_rid, options.cutoff), (0, 6.5));
        assert_eq!((options.max, options.max_robs, options.max_buy), (0, 2, 1));
        assert_eq!(effective["opaque"], saved["opaque"]);
        assert_eq!(effective["nemesis_id"], 29);
        assert_eq!(saved["target_name"], "Old");
        assert_eq!(saved["nemesis_name"], "Legacy");
        assert!(options.target(&json!({"name":"Target","rid":123})).unwrap());
        assert!(!options.target(&json!({"name":"Target Plus","rid":123})).unwrap());
    }

    #[test]
    fn gemrealm_one_shot_blank_target_clears_old_target_without_enabling_purchase() {
        let saved = json!({"assassinate":true,"nemesis_name":"Legacy","nemesis_id":29,"buy_rob":false});
        let effective = GemShortcut::new(" \t ".into(), 7.0).unwrap().apply(&saved).unwrap();
        let options = Options::parse(Task::Gem, Some(&effective)).unwrap();
        assert!(!options.assassinate && !options.exact && !options.buy);
        assert!(options.target_name.is_empty() && options.target_rid == 0 && options.cutoff == 7.0);
        assert!(options.writes() && options.occupy && options.rob);
        assert_eq!(saved["nemesis_id"], 29);
    }

    #[test]
    fn gemrealm_one_shot_refuses_bad_hours_and_mixed_caretaker_parameters() {
        for hours in [0.0, -1.0, 25.0, f64::NAN, f64::INFINITY] {
            assert!(GemShortcut::new("Target".into(), hours).is_err());
        }
        assert!(GemShortcut::new("Control\nName".into(), 7.0).is_err());
        let shortcut = GemShortcut::new("Target".into(), 7.0).unwrap();
        assert!(shortcut.apply(&json!({"caretaker":true})).is_err());
        assert!(shortcut.apply(&json!({"_care":{}})).is_err());
        assert!(shortcut.apply(&json!(false)).is_err());
    }
}
