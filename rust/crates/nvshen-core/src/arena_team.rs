//! Original saved-team modes. Matching is a durable mutation; previews never match.
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "组队竞技来源、队伍或整场交付未确认；原尝试保留".into()
}
pub(crate) fn n(v: &Value, key: &str) -> Result<u32> {
    v.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
pub(crate) fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v.get(key).and_then(Value::as_array).ok_or_else(bad)
}
pub(crate) fn native<'a>(codec: &Codec, p: &'a Packet) -> Result<&'a Value> {
    let pinned = Codec::bundled().map_err(|_| bad())?;
    if codec.schema.recv.get(&p.command.to_string())
        != pinned.schema.recv.get(&p.command.to_string())
    {
        return Err(bad());
    }
    crate::economic_resources::complete_native_packet(codec, p).map_err(|_| bad())
}
#[path = "arena_team_battle.rs"]
pub(crate) mod battle;
#[path = "arena_team_resources.rs"]
pub(crate) mod resources;
pub(crate) const DUMMY_TICKET: u32 = 0;
pub(crate) const MAX_ACTIONS: u32 = 30;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Task {
    Team,
    Many,
}
impl Task {
    pub(crate) fn parse(key: &str) -> Result<Self> {
        match key {
            "arenateam" => Ok(Self::Team),
            "arenamany" => Ok(Self::Many),
            _ => Err(bad()),
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Team => "arenateam",
            Self::Many => "arenamany",
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Team => "合縱連橫",
            Self::Many => "多人擂臺",
        }
    }
    pub(crate) fn state_command(self) -> u16 {
        match self {
            Self::Team => 27220,
            Self::Many => 29000,
        }
    }
    pub(crate) fn combat(self) -> u16 {
        match self {
            Self::Team => 35,
            Self::Many => 42,
        }
    }
    pub(crate) fn fight_command(self) -> u16 {
        match self {
            Self::Team => 27252,
            Self::Many => 29019,
        }
    }
    pub(crate) fn settle(self) -> u16 {
        match self {
            Self::Team => 27253,
            Self::Many => 29020,
        }
    }
    pub(crate) fn chest(self) -> u16 {
        match self {
            Self::Team => 27224,
            Self::Many => 29031,
        }
    }
    pub(crate) fn opened(self) -> u32 {
        match self {
            Self::Team => 2,
            Self::Many => 1,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) task: Task,
    pub(crate) times: u32,
    pub(crate) dry: bool,
    raw: Value,
}
impl Options {
    pub(crate) fn parse(task: Task, raw: Option<&Value>) -> Result<Self> {
        let raw = raw.cloned().unwrap_or(Value::Null);
        let empty = matches!(&raw, Value::Null | Value::Bool(false))
            || raw == json!(0)
            || raw == json!("")
            || raw == json!([])
            || raw == json!({});
        let map = if empty {
            None
        } else {
            Some(raw.as_object().ok_or_else(bad)?)
        };
        let times = map.and_then(|m| m.get("times")).map_or(
            Ok(if task == Task::Team { 3 } else { 2 }),
            |v| {
                v.as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|v| *v <= 20)
                    .ok_or_else(bad)
            },
        )?;
        let dry = map
            .and_then(|m| m.get("dry_run"))
            .map_or(Ok(true), |v| v.as_bool().ok_or_else(bad))?;
        if map
            .and_then(|m| m.get("buy"))
            .map_or(Ok(false), |v| v.as_bool().ok_or_else(bad))?
        {
            return Err("组队竞技仅使用现有次数，不自动购买".into());
        }
        Ok(Self {
            task,
            times,
            dry,
            raw,
        })
    }
    pub(crate) fn saved(&self) -> &Value {
        &self.raw
    }
    pub(crate) fn writes(&self) -> bool {
        !self.dry
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {
    pub(crate) command: u16,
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
pub(crate) fn query_values(task: Task, command: u16) -> Result<Value> {
    match command {
        20060 => Ok(json!({"combat_type":task.combat()})),
        1199 | 10300 | 10500..=10503 | 20030 => Ok(json!({})),
        27220 | 27221 | 27243 | 27251 if task == Task::Team => Ok(json!({})),
        29000 if task == Task::Many => Ok(json!({})),
        _ => Err(bad()),
    }
}
pub(crate) fn members(rows: &[Value], required: bool) -> Result<BTreeSet<(u32, String)>> {
    let mut ids = BTreeSet::new();
    let mut slots = BTreeSet::new();
    for row in rows {
        let rid = n(row, "rid")?;
        let sid = row["sid"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(bad)?;
        let pos = n(row, "pos")?;
        if rid == 0
            || !(1..=3).contains(&pos)
            || !ids.insert((rid, sid.to_owned()))
            || !slots.insert(pos)
        {
            return Err(bad());
        }
    }
    if required && ids.len() != 3 {
        return Err("组队竞技需要三位已保存出战队员".into());
    }
    Ok(ids)
}
pub(crate) fn awards_state(value: &Value) -> Result<BTreeMap<u32, u32>> {
    let mut out = BTreeMap::new();
    for row in list(value, "award_list")? {
        let id = n(row, "award_id")?;
        let status = n(row, "status")?;
        if id == 0 || status > 2 || out.insert(id, status).is_some() {
            return Err(bad());
        }
    }
    Ok(out)
}
pub(crate) fn state(task: Task, v: &Value) -> Result<()> {
    let s = n(v, "state")?;
    if task == Task::Team && s > 4 || task == Task::Many && s > 1 {
        return Err(bad());
    }
    n(v, "count")?;
    n(v, "end_time")?;
    awards_state(v)?;
    members(list(v, "team_members")?, false)?;
    if task == Task::Team && n(v, "is_sign")? > 1 {
        return Err(bad());
    }
    Ok(())
}
pub(crate) fn same_cycle(task: Task, before: &Value, after: &Value, elapsed: u32) -> Result<()> {
    let keys = if task == Task::Team {
        vec!["state", "tid", "srv_id"]
    } else {
        vec!["state", "end_time", "buy_count"]
    };
    if keys.iter().any(|k| before[*k] != after[*k])
        || members(list(before, "team_members")?, false)?
            != members(list(after, "team_members")?, false)?
    {
        return Err(bad());
    }
    if task == Task::Team {
        let a = n(before, "end_time")?;
        let b = n(after, "end_time")?;
        if b > a || a - b > elapsed.saturating_add(2) {
            return Err(bad());
        }
    }
    let old = awards_state(before)?;
    let new = awards_state(after)?;
    if old.len() != new.len()
        || old
            .iter()
            .any(|(id, s)| new.get(id).is_none_or(|next| next < s))
    {
        return Err(bad());
    }
    Ok(())
}
pub(crate) fn chest_reward(task: Task, id: u32) -> Result<BTreeMap<u32, u64>> {
    let rows: Vec<(u32, u64)> = match task {
        Task::Team => match id {
            1 => vec![(30, 300), (1, 150000)],
            2 | 4 => vec![(30, 300), (10403, 1)],
            3 => vec![(30, 300), (1, 200000)],
            5 => vec![(30, 300), (14001, 1)],
            _ => return Err(bad()),
        },
        Task::Many => {
            let (a, b) = match id {
                2 => (450, 100000),
                3 => (550, 150000),
                4 => (650, 200000),
                5 => (750, 250000),
                6 => (850, 350000),
                7 => (950, 450000),
                8 => (1050, 600000),
                9 => (1150, 750000),
                10 => (1250, 1000000),
                11 => (1350, 1250000),
                12 => (1500, 1500000),
                _ => return Err(bad()),
            };
            vec![(80267, a), (1, b)]
        }
    };
    Ok(rows.into_iter().collect())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(crate) enum Plan {
    Sign,
    Match,
    Challenge {
        target: Value,
        enter: bool,
    },
    Resume {
        status_floor: u64,
        resume_sequence: u64,
        target: Value,
    },
    Chest {
        id: u32,
    },
}
impl Plan {
    pub(crate) fn commands(&self, task: Task) -> Result<Vec<u16>> {
        Ok(match self {
            Self::Sign if task == Task::Team => vec![27240],
            Self::Match if task == Task::Many => vec![29016],
            Self::Challenge { enter: true, .. } if task == Task::Many => vec![29018, 29019],
            Self::Challenge { .. } => vec![task.fight_command()],
            Self::Resume { .. } => vec![20028],
            Self::Chest { .. } => vec![task.chest()],
            _ => return Err(bad()),
        })
    }
    pub(crate) fn values_for(&self, task: Task, command: u16) -> Result<Value> {
        if !self.commands(task)?.contains(&command) {
            return Err(bad());
        }
        Ok(match self {
            Self::Challenge { target, .. } if command == 27252 => {
                json!({"tid":target["tid"],"srv_id":target["srv_id"],"is_auto":1})
            }
            Self::Challenge { target, .. } if command == 29019 => {
                json!({"pos_info":list(target,"atk_team_members")?.iter().map(|r|json!({"rid":r["rid"],"sid":r["sid"],"pos":r["pos"]})).collect::<Vec<_>>()})
            }
            Self::Chest { id } => json!({"id":id}),
            _ => json!({}),
        })
    }
    pub(crate) fn battle(&self) -> bool {
        matches!(self, Self::Challenge { .. } | Self::Resume { .. })
    }
    pub(crate) fn debit(&self) -> u64 {
        0
    }
    pub(crate) fn reward(&self) -> Result<BTreeMap<u32, u64>> {
        Err(bad())
    }
    pub(crate) fn reward_for(&self, task: Task) -> Result<BTreeMap<u32, u64>> {
        match self {
            Self::Chest { id } => chest_reward(task, *id),
            _ => Ok(BTreeMap::new()),
        }
    }
    pub(crate) fn target(&self) -> Result<&Value> {
        match self {
            Self::Challenge { target, .. } | Self::Resume { target, .. } => Ok(target),
            _ => Err(bad()),
        }
    }
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) role: Value,
    pub(crate) now: u32,
    pub(crate) task: Task,
    pub(crate) state: Value,
    pub(crate) detail: Option<Value>,
    pub(crate) pool: Option<Value>,
    pub(crate) matched: Option<Value>,
    pub(crate) resources: resources::Resources,
    pub(crate) busy: Option<Value>,
    pub(crate) global: Value,
    pub(crate) cursor: u64,
}
pub(crate) fn snapshot(
    codec: &Codec,
    role: &Role,
    task: Task,
    packets: &[Packet],
    reads: &[Read],
    matched: Option<&Packet>,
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
    let mut selected = BTreeMap::<u16, &Value>::new();
    let mut cursor = packets[0].sequence - 1;
    let mut windows = vec![];
    let mut signature = None;
    let mut clock = 0;
    for r in reads {
        if r.floor != cursor
            || r.through <= cursor
            || r.body
                != codec
                    .encode(r.command, &query_values(task, r.command)?)
                    .map_err(|_| bad())?
        {
            return Err(bad());
        }
        if let Some((index, time)) = crate::usegift::outbound(codec, r.command, &r.wire, &r.body)? {
            if signature.is_some_and(|old: u32| old.checked_add(1) != Some(index))
                || clock > 0 && (time < clock || u64::from(time) >= u64::from(clock) + 9)
            {
                return Err(bad());
            }
            signature = Some(index);
        }
        let frames = packets
            .iter()
            .filter(|p| r.floor < p.sequence && p.sequence <= r.through)
            .cloned()
            .collect::<Vec<_>>();
        if frames.last().is_none_or(|p| p.sequence != r.through) {
            return Err(bad());
        }
        for command in if r.command == 10300 {
            vec![10301, 10302]
        } else {
            vec![r.command]
        } {
            let hits = packets
                .iter()
                .filter(|p| r.floor < p.sequence && p.sequence <= r.through && p.command == command)
                .collect::<Vec<_>>();
            if hits.len() != 1 {
                return Err(bad());
            }
            selected.insert(command, native(codec, hits[0])?);
        }
        if r.command == 1199 {
            let next = n(selected[&1199], "time")?;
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
            windows.push((r.command, frames));
        }
        cursor = r.through;
    }
    if cursor != seq {
        return Err(bad());
    }
    let v = |c| selected.get(&c).copied().ok_or_else(bad);
    let observed = v(10301)?;
    if observed["rid"] != role.rid
        || observed["srv_id"] != role.server_id
        || observed["name"] != role.name
    {
        return Err(bad());
    }
    let now = n(v(1199)?, "time")?;
    let info = v(task.state_command())?;
    state(task, info)?;
    let bag_floor = reads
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
        bag_floor < p.sequence
            && p.sequence <= through
            && matches!(p.command, 10305 | 10510..=10512)
    }) {
        return Err(bad());
    }
    let detail = selected.get(&27221).map(|v| (*v).clone());
    let pool = selected.get(&27251).map(|v| (*v).clone());
    let busy = selected.get(&20060).map(|v| (*v).clone());
    if let Some(b) = &busy {
        if n(b, "combat_type")? != u32::from(task.combat()) || n(b, "type")? > 1 {
            return Err(bad());
        }
    }
    let matched = matched
        .map(|p| {
            if p.command != 29016 || p.sequence >= packets[0].sequence {
                return Err(bad());
            }
            let m = native(codec, p)?;
            validate_match(role, 0, m)?;
            Ok(m.clone())
        })
        .transpose()?;
    let global = v(20030)?.clone();
    if n(&global, "is_in_combat")? > 1 {
        return Err(bad());
    }
    Ok(Snapshot {
        role: observed.clone(),
        now,
        task,
        state: info.clone(),
        detail,
        pool,
        matched,
        resources: resources::Resources::capture(codec, v(10302)?, &windows)?,
        busy,
        global,
        cursor,
    })
}
pub(crate) fn validate_match(role: &Role, now: u32, m: &Value) -> Result<()> {
    if n(m, "code")? != 1 || n(m, "is_enter")? > 1 || n(m, "end_time")? <= now {
        return Err(bad());
    }
    let a = members(list(m, "atk_team_members")?, true)?;
    let b = members(list(m, "def_team_members")?, true)?;
    if !a.contains(&(role.rid, role.server_id.clone())) || !a.is_disjoint(&b) {
        return Err(bad());
    }
    Ok(())
}
impl Snapshot {
    pub(crate) fn own_role(&self) -> Result<Role> {
        Ok(Role {
            rid: n(&self.role, "rid")?,
            server_id: self.role["srv_id"].as_str().ok_or_else(bad)?.into(),
            name: self.role["name"].as_str().ok_or_else(bad)?.into(),
            level: u16::try_from(n(&self.role, "lev")?).map_err(|_| bad())?,
        })
    }
    pub(crate) fn detail(&self) -> Result<&Value> {
        let d = self.detail.as_ref().ok_or_else(bad)?;
        if ["tid", "srv_id", "is_sign", "team_name"]
            .iter()
            .any(|k| d[*k] != self.state[*k])
        {
            return Err(bad());
        }
        let rows = list(d, "arena_team_member")?;
        let ids = members(rows, true)?;
        if !ids.contains(&(
            n(&self.role, "rid")?,
            self.role["srv_id"].as_str().ok_or_else(bad)?.into(),
        )) || rows
            .iter()
            .any(|r| list(r, "team_partner").map_or(true, |v| v.is_empty()))
        {
            return Err(bad());
        }
        Ok(d)
    }
    pub(crate) fn select(
        &self,
        options: &Options,
        mut allowed: impl FnMut(&Value) -> Result<bool>,
    ) -> Result<Option<Plan>> {
        if self.task != options.task {
            return Err(bad());
        }
        if !(self.task == Task::Many && self.state["state"] == 0) {
            for (id, status) in awards_state(&self.state)? {
                if status == 1 {
                    chest_reward(self.task, id)?;
                    return Ok(Some(Plan::Chest { id }));
                }
            }
        }
        if n(&self.state, "state")? != self.task.opened()
            || options.times == 0
            || n(&self.state, "count")? == 0
        {
            return Ok(None);
        }
        if self.global["is_in_combat"] != 0 || self.busy.as_ref().is_none_or(|v| v["type"] != 0) {
            return Err(bad());
        }
        if n(&self.role, "lev")? < if self.task == Task::Team { 70 } else { 55 } {
            return Err(bad());
        }
        if self.task == Task::Team {
            if n(&self.state, "tid")? == 0 {
                return Ok(None);
            }
            let d = self.detail()?;
            if n(d, "rid")? != n(&self.role, "rid")? || d["sid"] != self.role["srv_id"] {
                return Err("合纵连横需要由保存队伍的队长报名和挑战".into());
            }
            if self.state["is_sign"] == 0 {
                return Ok(Some(Plan::Sign));
            }
            let mut seen = BTreeSet::new();
            for target in list(self.pool.as_ref().ok_or_else(bad)?, "rival_list")? {
                let id = n(target, "tid")?;
                let srv = target["srv_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(bad)?;
                if id == 0 || !seen.insert((id, srv)) {
                    return Err(bad());
                }
                let rows = list(target, "team_members")?;
                members(rows, true)?;
                let mut yes = true;
                for row in rows {
                    let mut projected = row.clone();
                    projected["srv_id"] = row["sid"].clone();
                    yes &= allowed(&projected)?;
                }
                if yes {
                    return Ok(Some(Plan::Challenge {
                        target: target.clone(),
                        enter: false,
                    }));
                }
            }
            return Err("合纵连横没有允许挑战的对手，未刷新或购买".into());
        }
        let Some(m) = &self.matched else {
            return Ok(Some(Plan::Match));
        };
        validate_match(&self.own_role()?, self.now, m)?;
        for row in list(m, "def_team_members")? {
            let mut projected = row.clone();
            projected["srv_id"] = row["sid"].clone();
            if !allowed(&projected)? {
                return Err("多人擂台敌方包含白名单角色，保留匹配供手动处理".into());
            }
        }
        Ok(Some(Plan::Challenge {
            target: m.clone(),
            enter: m["is_enter"] == 0,
        }))
    }
}
