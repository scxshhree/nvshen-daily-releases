//! Original manual 公會副本 and 公會戰 state decisions; no packet or receipt authority.
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "公會副本或公會戰原状态、身份、资源或结算未确认".into()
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
    let original = Codec::bundled().map_err(|_| bad())?;
    if codec.schema.recv.get(&p.command.to_string())
        != original.schema.recv.get(&p.command.to_string())
    {
        return Err(bad());
    }
    crate::economic_resources::complete_native_packet(codec, p).map_err(|_| bad())
}
pub(crate) use crate::usegift::Read;
pub(crate) const MUTATIONS: [u16; 5] = [21312, 21317, 21308, 24202, 24221];
pub(crate) const PAGES: [u16; 10] = [
    21300, 24200, 24201, 24204, 24208, 24213, 24220, 20030, 10400, 11025,
];
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Task {
    GuildRace,
    GuildWar,
}
impl Task {
    pub(crate) fn parse(key: &str) -> Result<Self> {
        match key {
            "guildrace" => Ok(Self::GuildRace),
            "guildwar" => Ok(Self::GuildWar),
            _ => Err(bad()),
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::GuildRace => "guildrace",
            Self::GuildWar => "guildwar",
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::GuildRace => "公會副本",
            Self::GuildWar => "公會戰",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    saved: Value,
    pub(crate) task: Task,
    pub(crate) dry: bool,
    pub(crate) maximum: u32,
    pub(crate) frames: u32,
    pub(crate) wait: u32,
    pub(crate) allow_buy: bool,
    pub(crate) max_buy: u32,
    pub(crate) claim_box: bool,
    pub(crate) fight: bool,
    pub(crate) difficulty: u32,
    pub(crate) real_challenge: bool,
}
impl Options {
    pub(crate) fn for_task(task: &str, raw: Option<&Value>) -> Result<Self> {
        Self::parse(Some(
            &json!({"task":task,"params":raw.cloned().unwrap_or(Value::Null)}),
        ))
    }
    pub(crate) fn parse(raw: Option<&Value>) -> Result<Self> {
        let saved = raw.cloned().ok_or_else(bad)?;
        let task = Task::parse(saved["task"].as_str().ok_or_else(bad)?)?;
        let empty = serde_json::Map::new();
        let row = if saved["params"].is_null() {
            &empty
        } else {
            saved["params"].as_object().ok_or_else(bad)?
        };
        let flag = |key: &str, default: bool| {
            row.get(key)
                .map_or(Ok(default), |v| v.as_bool().ok_or_else(bad))
        };
        let number = |key: &str, default: u32, min: u32, max: u32| -> Result<u32> {
            let value = row.get(key).map_or(Ok(default), |v| {
                v.as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(bad)
            })?;
            if !(min..=max).contains(&value) {
                Err(bad())
            } else {
                Ok(value)
            }
        };
        let mut out = Self {
            saved: saved.clone(),
            task,
            dry: flag("dry_run", false)?,
            maximum: 0,
            frames: 1,
            wait: 180,
            allow_buy: false,
            max_buy: 0,
            claim_box: false,
            fight: false,
            difficulty: 1,
            real_challenge: false,
        };
        match task {
            Task::GuildRace => {
                out.frames = number("frames", 6, 2, 64)?;
                out.wait = number("wait_ms", 25000, 3000, 60000)?;
                out.allow_buy = flag("allow_buy", true)?;
                out.max_buy = number("max_buy", 1, 0, 4)?;
                out.real_challenge = flag("real_challenge", false)?;
                out.maximum = 2;
            }
            Task::GuildWar => {
                out.claim_box = flag("claim_box", true)?;
                out.fight = flag("fight", false)?;
                out.difficulty = number("difficulty", 1, 1, 3)?;
                out.maximum = number("max_fight", 1, 0, 5)?.min(2);
                out.wait = number("wait_seconds", 180, 1, 600)?;
            }
        }
        Ok(out)
    }
    pub(crate) fn saved(&self) -> &Value {
        &self.saved
    }
    pub(crate) fn writes(&self) -> bool {
        !self.dry
            && match self.task {
                Task::GuildRace => true,
                Task::GuildWar => self.claim_box || self.fight && self.maximum > 0,
            }
    }
    pub(crate) fn task_key(&self) -> &'static str {
        self.task.key()
    }
    pub(crate) fn no_query(&self) -> bool {
        false
    }
}
pub(crate) fn validate_page(command: u16, raw: &Value) -> Result<Value> {
    let mut value = raw.clone();
    match command {
        21300 => {
            crate::guildboss::validate_quota(&value)?;
        }
        10400 => {
            crate::guildboss::Daily::read(&value)?;
        }
        11025 => {
            n(&value, "sort_type")?;
            n(&value, "num")?;
            n(&value, "buy_num")?;
            let mut ids = BTreeSet::new();
            for row in list(&value, "partners")? {
                if n(row, "partner_id")? == 0
                    || n(row, "bid")? == 0
                    || !ids.insert(n(row, "partner_id")?)
                {
                    return Err(bad());
                }
                for key in [
                    "power",
                    "lev",
                    "star",
                    "break_lev",
                    "resonate_lev",
                    "resonate_break_lev",
                ] {
                    n(row, key)?;
                }
            }
        }
        24204 => {
            if !(1..=5).contains(&n(&value, "status")?)
                || n(&value, "flag")? > 1
                || n(&value, "end_time")? < n(&value, "start_time")?
            {
                return Err(bad());
            }
        }
        24220 => {
            if n(&value, "result")? > 1 || n(&value, "status")? > 1 {
                return Err(bad());
            }
            n(&value, "end_time")?;
            let mut ids = BTreeSet::new();
            let mut owners = BTreeSet::new();
            for row in list(&value, "guild_war_box")? {
                let order = n(row, "order")?;
                let rid = n(row, "rid")?;
                let server = row["sid"].as_str().ok_or_else(bad)?;
                if order == 0
                    || order > 65535
                    || !ids.insert(order)
                    || rid > 0 && (server.is_empty() || !owners.insert((rid, server)))
                {
                    return Err(bad());
                }
                n(row, "item_id")?;
                n(row, "item_num")?;
            }
            value["guild_war_box"]
                .as_array_mut()
                .ok_or_else(bad)?
                .sort_by_key(|row| row["order"].as_u64());
        }
        24200 => {
            if n(&value, "result")? > 3
                || n(&value, "g_id")? == 0
                || value["g_sid"].as_str().is_none_or(str::is_empty)
            {
                return Err(bad());
            }
            n(&value, "count")?;
            seats(&value)?;
        }
        24201 => {
            if n(&value, "pos")? == 0
                || n(&value, "hp")? > n(&value, "hp_max")?
                || n(&value, "hp_max")? > 65535
            {
                return Err(bad());
            }
            n(&value, "rid")?;
            value["srv_id"].as_str().ok_or_else(bad)?;
        }
        24208 => {
            if n(&value, "hp")? > 65535 {
                return Err(bad());
            }
            seats(&value)?;
        }
        24213 => {
            list(&value, "ranks")?;
        }
        20030 => {
            if n(&value, "is_in_combat")? > 1 {
                return Err(bad());
            }
        }
        _ => return Err(bad()),
    };
    Ok(value)
}
pub(crate) fn seats(raw: &Value) -> Result<BTreeMap<u32, Value>> {
    let mut out = BTreeMap::new();
    for row in list(raw, "defense")? {
        let pos = n(row, "pos")?;
        let rid = n(row, "rid")?;
        if !(1..=255).contains(&pos)
            || row["srv_id"]
                .as_str()
                .is_none_or(|v| rid > 0 && v.is_empty())
            || n(row, "status")? > 2
            || n(row, "hp_max")? == 0
            || n(row, "hp_max")? > 65535
            || n(row, "hp")? > n(row, "hp_max")?
            || out.insert(pos, row.clone()).is_some()
        {
            return Err(bad());
        }
        n(row, "power")?;
    }
    Ok(out)
}
pub(crate) fn partner_groups(codec: &Codec, groups: &[&Packet]) -> Result<Value> {
    let mut rows = Vec::<Value>::new();
    let mut positions = BTreeMap::new();
    let mut merged = None;
    for packet in groups {
        if packet.command != 11025 {
            return Err(bad());
        }
        let value = validate_page(11025, native(codec, packet)?)?;
        for row in list(&value, "partners")? {
            let id = n(row, "partner_id")?;
            if let Some(index) = positions.get(&id).copied() {
                rows[index] = row.clone();
            } else {
                positions.insert(id, rows.len());
                rows.push(row.clone());
            }
        }
        merged = Some(value);
    }
    let mut merged = merged.ok_or_else(bad)?;
    merged["partners"] = json!(rows);
    Ok(merged)
}
pub(crate) fn active(phase: &Value, now: u32) -> Result<bool> {
    Ok(n(phase, "status")? == 4
        && n(phase, "flag")? == 1
        && n(phase, "start_time")? <= now
        && now < n(phase, "end_time")?)
}
pub(crate) fn box_target(boxes: &Value, role: &Role, now: u32) -> Result<Option<u32>> {
    let boxes = validate_page(24220, boxes)?;
    if n(&boxes, "status")? != 1
        || n(&boxes, "end_time")? <= now
        || list(&boxes, "guild_war_box")?
            .iter()
            .any(|row| row["rid"] == role.rid && row["sid"] == role.server_id)
    {
        return Ok(None);
    }
    list(&boxes, "guild_war_box")?
        .iter()
        .find(|row| row["rid"] == 0)
        .map(|row| n(row, "order"))
        .transpose()
}
pub(crate) fn war_target(details: &Value, difficulty: u32) -> Result<Option<Value>> {
    let candidates = seats(details)?;
    Ok(candidates
        .values()
        .filter(|row| {
            row["status"] == 0
                && row["hp"]
                    .as_u64()
                    .is_some_and(|v| v >= u64::from(difficulty))
        })
        .min_by_key(|row| {
            (
                row["power"].as_u64().unwrap_or(u64::MAX),
                row["pos"].as_u64().unwrap_or(u64::MAX),
            )
        })
        .cloned())
}
pub(crate) fn buy_price(bought: u32) -> Result<u32> {
    [20, 30, 40, 60]
        .get(bought as usize)
        .copied()
        .ok_or_else(bad)
}
pub(crate) fn repeat_wire(
    codec: &Codec,
    command: u16,
    body: &[u8],
    wire: &[u8],
    count: u32,
) -> Result<Vec<u8>> {
    if command != 21317 || !(2..=64).contains(&count) {
        return Err(bad());
    }
    crate::usegift::outbound(codec, command, wire, body)?;
    let frame = crate::codec::frame(command, body).map_err(|_| bad())?;
    let mut out = wire.to_vec();
    for _ in 1..count {
        out.extend_from_slice(&frame);
    }
    Ok(out)
}
pub(crate) fn outbound(
    codec: &Codec,
    command: u16,
    wire: &[u8],
    body: &[u8],
) -> Result<Option<(u32, u32)>> {
    if command != 21317 {
        return crate::usegift::outbound(codec, command, wire, body);
    }
    if wire.len() < 6 {
        return Err(bad());
    }
    let size = u32::from_be_bytes(wire[..4].try_into().map_err(|_| bad())?) as usize;
    let end = size
        .checked_add(4)
        .filter(|end| *end <= wire.len())
        .ok_or_else(bad)?;
    if u16::from_be_bytes(wire[4..6].try_into().map_err(|_| bad())?) != 1197 {
        return Err(bad());
    }
    let frame = crate::codec::frame(command, body).map_err(|_| bad())?;
    let tail = &wire[end..];
    if tail.is_empty()
        || tail.len() % frame.len() != 0
        || !(2..=64).contains(&(tail.len() / frame.len()))
        || tail.chunks(frame.len()).any(|piece| piece != frame)
    {
        return Err(bad());
    }
    let mut single = wire[..end].to_vec();
    single.extend_from_slice(&frame);
    crate::usegift::outbound(codec, command, &single, body)
}
pub(crate) fn validate_repeat_count(wire: &[u8], body: &[u8], count: u32) -> Result<()> {
    if wire.len() < 6 || !(2..=64).contains(&count) {
        return Err(bad());
    }
    let signature = u32::from_be_bytes(wire[..4].try_into().map_err(|_| bad())?) as usize + 4;
    let frame = crate::codec::frame(21317, body).map_err(|_| bad())?;
    let wanted = signature
        .checked_add(frame.len().checked_mul(count as usize).ok_or_else(bad)?)
        .ok_or_else(bad)?;
    if wire.len() != wanted {
        return Err(bad());
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) task: Task,
    pub(crate) role: Value,
    pub(crate) now: u32,
    pub(crate) resources: crate::crossladder::resources::Resources,
    pub(crate) pages: BTreeMap<String, Value>,
    pub(crate) cursor: u64,
    pub(crate) weekly_count: u32,
}
impl Snapshot {
    pub(crate) fn evidence(&self) -> Value {
        json!(self)
    }
    pub(crate) fn page(&self, command: u16) -> Result<&Value> {
        self.pages.get(&command.to_string()).ok_or_else(bad)
    }
    pub(crate) fn role_value(&self) -> Result<Role> {
        Ok(Role {
            rid: n(&self.role, "rid")?,
            server_id: self.role["srv_id"].as_str().ok_or_else(bad)?.into(),
            name: self.role["name"].as_str().ok_or_else(bad)?.into(),
            level: u16::try_from(n(&self.role, "lev")?).map_err(|_| bad())?,
        })
    }
    pub(crate) fn balance(&self) -> Result<u32> {
        n(&self.resources.wallet, "gold")
    }
    pub(crate) fn seed(&self, options: &Options) -> Result<Progress> {
        if self.task != options.task {
            return Err(bad());
        }
        let rounds = if self.task == Task::GuildRace {
            n(self.page(21300)?, "count")?.min(2)
        } else {
            0
        };
        Ok(Progress {
            initial_races: rounds,
            races: 0,
            bought: 0,
            real_fights: 0,
            real_buys: 0,
            claims: 0,
            fights: 0,
            wins: 0,
            purchases: 0,
            units: 0,
            completed: vec![],
        })
    }
    pub(crate) fn quotes(&self, options: &Options) -> Result<Vec<Quote>> {
        if self.task != options.task {
            return Err(bad());
        }
        let mut out = vec![];
        match self.task {
            Task::GuildRace => {
                let state = self.page(21300)?;
                let boss = list(state, "info")?
                    .first()
                    .map(|row| n(row, "boss_id"))
                    .transpose()?
                    .unwrap_or(0);
                let count = n(state, "count")?;
                if count == 0 && options.allow_buy && n(state, "buy_count")? < options.max_buy {
                    let cost = buy_price(n(state, "buy_count")?)?;
                    let red = self.resources.total(4)?.min(u64::from(cost));
                    let gold = u64::from(cost) - red;
                    if self.resources.total(3)? >= gold {
                        let mut debits = BTreeMap::new();
                        if red > 0 {
                            debits.insert(4, red);
                        }
                        if gold > 0 {
                            debits.insert(3, gold);
                        }
                        out.push(Quote {
                            kind: "race_buy".into(),
                            owner: boss,
                            id: n(state, "buy_count")? + 1,
                            count: 1,
                            debits,
                            awards: BTreeMap::new(),
                            source: state.clone(),
                            expiry: 0,
                            weekly: false,
                            frames: 1,
                        });
                    }
                } else if count > 0 && boss > 0 {
                    out.push(Quote {
                        kind: "race".into(),
                        owner: boss,
                        id: boss,
                        count: 1,
                        debits: BTreeMap::new(),
                        awards: BTreeMap::new(),
                        source: state.clone(),
                        expiry: 0,
                        weekly: false,
                        frames: options.frames,
                    });
                }
                if options.real_challenge
                    && crate::guildboss::Daily::read(self.page(10400)?)?.value < 3
                {
                    if count == 0 && n(state, "buy_count")? < 4 {
                        let cost = buy_price(n(state, "buy_count")?)?;
                        let red = self.resources.total(4)?.min(u64::from(cost));
                        let gold = u64::from(cost) - red;
                        if self.resources.total(3)? >= gold {
                            let mut debits = BTreeMap::new();
                            if red > 0 {
                                debits.insert(4, red);
                            }
                            if gold > 0 {
                                debits.insert(3, gold);
                            }
                            out.push(Quote {
                                kind: "race_real_buy".into(),
                                owner: boss,
                                id: n(state, "buy_count")? + 1,
                                count: 1,
                                debits,
                                awards: BTreeMap::new(),
                                source: state.clone(),
                                expiry: 0,
                                weekly: false,
                                frames: 1,
                            });
                        }
                    } else if count > 0 && boss > 0 && n(self.page(20030)?, "is_in_combat")? == 0 {
                        let strongest = list(self.page(11025)?, "partners")?.iter().fold(
                            None,
                            |best: Option<&Value>, row| {
                                if best
                                    .is_none_or(|old| row["power"].as_u64() > old["power"].as_u64())
                                {
                                    Some(row)
                                } else {
                                    best
                                }
                            },
                        );
                        if let Some(partner) = strongest {
                            out.push(Quote{kind:"race_real".into(),owner:boss,id:boss,count:1,debits:BTreeMap::new(),awards:BTreeMap::new(),source:json!({"quota":state,"daily":self.page(10400)?,"partner":partner}),expiry:0,weekly:false,frames:1});
                        }
                    }
                }
            }
            Task::GuildWar => {
                let phase = self.page(24204)?;
                let role = self.role_value()?;
                if options.claim_box {
                    if let Some(order) = box_target(self.page(24220)?, &role, self.now)? {
                        out.push(Quote {
                            kind: "war_box".into(),
                            owner: role.rid,
                            id: order,
                            count: 1,
                            debits: BTreeMap::new(),
                            awards: BTreeMap::new(),
                            source: self.page(24220)?.clone(),
                            expiry: n(self.page(24220)?, "end_time")?,
                            weekly: false,
                            frames: 1,
                        });
                    }
                }
                if !out.is_empty() {
                    return Ok(out);
                }
                if options.fight && options.maximum > 0 && active(phase, self.now)? {
                    let details = self.page(24200)?;
                    if n(details, "count")? < 2 {
                        if n(self.page(20030)?, "is_in_combat")? != 0 {
                            return Err("当前已有战斗，未发起公會戰挑战".into());
                        }
                        if let Some(target) = war_target(details, options.difficulty)? {
                            let pos = n(&target, "pos")?;
                            let position =
                                self.pages.get(&format!("24201:{pos}")).ok_or_else(bad)?;
                            for key in ["pos", "rid", "srv_id", "hp", "hp_max"] {
                                if position[key] != target[key] {
                                    return Err("公會戰目标据点已经变化，未挑战".into());
                                }
                            }
                            out.push(Quote{kind:"war_fight".into(),owner:n(details,"g_id")?,id:pos,count:1,debits:BTreeMap::new(),awards:BTreeMap::new(),source:json!({"phase":phase,"details":details,"target":target,"position":position,"difficulty":options.difficulty}),expiry:n(phase,"end_time")?,weekly:false,frames:1});
                        }
                    }
                }
            }
        }
        Ok(out)
    }
    pub(crate) fn plan(&self, options: &Options, progress: &Progress) -> Result<Option<Plan>> {
        if !options.writes() {
            return Ok(None);
        }
        for quote in self.quotes(options)? {
            let allowed = match quote.kind.as_str() {
                "race_buy" => {
                    progress.initial_races == 0 && progress.bought == 0 && progress.races == 0
                }
                "race" => {
                    progress.races
                        < if progress.bought > 0 {
                            1
                        } else {
                            progress.initial_races
                        }
                }
                "war_box" => progress.claims == 0,
                "war_fight" => {
                    progress.fights < options.maximum && progress.fights == progress.wins
                }
                "race_real" | "race_real_buy" => {
                    progress.races
                        >= if progress.bought > 0 {
                            1
                        } else {
                            progress.initial_races
                        }
                        && progress.real_fights < 8
                }
                _ => false,
            };
            if !allowed {
                continue;
            }
            let total =
                u32::try_from(quote.debits.get(&3).copied().unwrap_or(0)).map_err(|_| bad())?;
            let cost = if total == 0 {
                BTreeMap::new()
            } else {
                BTreeMap::from([("guildboss".into(), total)])
            };
            return Ok(Some(Plan {
                quote,
                total,
                cost,
                progress: progress.clone(),
                currency: 0,
                amount: 0,
            }));
        }
        Ok(None)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Quote {
    pub(crate) kind: String,
    pub(crate) owner: u32,
    pub(crate) id: u32,
    pub(crate) count: u32,
    pub(crate) debits: BTreeMap<u32, u64>,
    pub(crate) awards: BTreeMap<u32, u64>,
    pub(crate) source: Value,
    pub(crate) expiry: u32,
    pub(crate) weekly: bool,
    pub(crate) frames: u32,
}
impl Quote {
    pub(crate) fn command(&self) -> u16 {
        match self.kind.as_str() {
            "race_buy" | "race_real_buy" => 21312,
            "race" => 21317,
            "race_real" => 21308,
            "war_box" => 24221,
            "war_fight" => 24202,
            _ => 0,
        }
    }
    pub(crate) fn values(&self) -> Value {
        match self.kind.as_str() {
            "race_buy" | "race_real_buy" => json!({"type":1}),
            "race_real" => {
                json!({"boss_id":self.owner,"formation_type":1,"pos_info":[{"pos":1,"id":self.source["partner"]["partner_id"]}],"hallows_id":0})
            }
            "race" => json!({"boss_id":self.owner}),
            "war_box" => json!({"order":self.id}),
            "war_fight" => json!({"pos":self.id,"hp":self.source["difficulty"],"flag":0}),
            _ => json!({}),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {
    pub(crate) initial_races: u32,
    pub(crate) races: u32,
    pub(crate) bought: u32,
    pub(crate) real_fights: u32,
    pub(crate) real_buys: u32,
    pub(crate) claims: u32,
    pub(crate) fights: u32,
    pub(crate) wins: u32,
    pub(crate) purchases: u32,
    pub(crate) units: u32,
    pub(crate) completed: Vec<String>,
}
impl Progress {
    pub(crate) fn advanced(&self, plan: &Plan, id: &str) -> Result<Self> {
        if self != &plan.progress || self.completed.iter().any(|old| old == id) {
            return Err(bad());
        }
        let mut out = self.clone();
        out.completed.push(id.into());
        out.purchases = out.purchases.checked_add(1).ok_or_else(bad)?;
        match plan.quote.kind.as_str() {
            "race_buy" => out.bought += 1,
            "race_real_buy" => out.real_buys += 1,
            "race_real" => {
                out.real_fights += 1;
                out.units += 1;
            }
            "race" => {
                out.races += 1;
                out.units += 1;
            }
            "war_box" => {
                out.claims += 1;
                out.units += 1;
            }
            "war_fight" => {
                out.fights += 1;
                out.units += 1;
            }
            _ => return Err(bad()),
        }
        Ok(out)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) quote: Quote,
    pub(crate) total: u32,
    pub(crate) cost: BTreeMap<String, u32>,
    pub(crate) progress: Progress,
    pub(crate) currency: u32,
    pub(crate) amount: u32,
}
impl Plan {
    pub(crate) fn command(&self) -> u16 {
        self.quote.command()
    }
    pub(crate) fn values(&self) -> Value {
        self.quote.values()
    }
    pub(crate) fn diamond_income(&self) -> Result<u64> {
        Ok(0)
    }
    pub(crate) fn allowed(&self, before: &Snapshot, options: &Options) -> Result<()> {
        if before.plan(options, &self.progress)?.as_ref() == Some(self) {
            Ok(())
        } else {
            Err(bad())
        }
    }
}

pub(crate) fn page_key(command: u16, value: &Value) -> Result<String> {
    if !PAGES.contains(&command) {
        return Err(bad());
    }
    Ok(if command == 24201 {
        format!("24201:{}", n(value, "pos")?)
    } else {
        command.to_string()
    })
}
pub(crate) fn query_specs(options: &Options) -> Result<Vec<(u16, Value)>> {
    let mut out = vec![(1199, json!({}))];
    out.extend(match options.task {
        Task::GuildRace => {
            let mut v = vec![(21300, json!({}))];
            if options.real_challenge {
                v.extend([(10400, json!({})), (11025, json!({})), (20030, json!({}))]);
            }
            v
        }
        Task::GuildWar => vec![(24204, json!({})), (24220, json!({}))],
    });
    for c in [10500, 10501, 10502, 10503, 10300, 1199] {
        out.push((c, json!({})));
    }
    Ok(out)
}
fn first(packets: &[Packet], command: u16) -> Result<&Value> {
    packets
        .iter()
        .find(|p| p.command == command)
        .and_then(|p| p.data.as_ref())
        .ok_or_else(bad)
}
fn latest(packets: &[Packet], command: u16) -> Result<&Value> {
    packets
        .iter()
        .rev()
        .find(|p| p.command == command)
        .and_then(|p| p.data.as_ref())
        .ok_or_else(bad)
}
pub(crate) fn extra_specs(options: &Options, packets: &[Packet]) -> Result<Vec<(u16, Value)>> {
    if options.task == Task::GuildRace {
        return Ok(vec![]);
    }
    let phase = first(packets, 24204)?;
    if n(phase, "flag")? != 1 || ![3, 4, 5].contains(&n(phase, "status")?) {
        return Ok(vec![]);
    }
    if !packets.iter().any(|p| p.command == 24200) {
        return Ok(vec![
            (24200, json!({})),
            (24208, json!({})),
            (24213, json!({})),
        ]);
    }
    if options.fight
        && options.maximum > 0
        && n(phase, "status")? == 4
        && n(first(packets, 24200)?, "count")? < 2
    {
        if !packets.iter().any(|p| p.command == 20030) {
            return Ok(vec![(20030, json!({})), (24200, json!({}))]);
        }
        if !packets.iter().any(|p| p.command == 24201) {
            if let Some(target) = war_target(latest(packets, 24200)?, options.difficulty)? {
                return Ok(vec![
                    (24201, json!({"pos":target["pos"]})),
                    (24204, json!({})),
                    (1199, json!({})),
                ]);
            }
        }
    }
    Ok(vec![])
}
pub(crate) fn snapshot_specs(options: &Options, packets: &[Packet]) -> Result<Vec<(u16, Value)>> {
    let mut out = query_specs(options)?;
    if options.task == Task::GuildWar {
        let phase = first(packets, 24204)?;
        if n(phase, "flag")? == 1 && [3, 4, 5].contains(&n(phase, "status")?) {
            out.extend([(24200, json!({})), (24208, json!({})), (24213, json!({}))]);
            if options.fight
                && options.maximum > 0
                && n(phase, "status")? == 4
                && n(first(packets, 24200)?, "count")? < 2
            {
                out.extend([(20030, json!({})), (24200, json!({}))]);
                if let Some(target) = war_target(latest(packets, 24200)?, options.difficulty)? {
                    out.extend([
                        (24201, json!({"pos":target["pos"]})),
                        (24204, json!({})),
                        (1199, json!({})),
                    ]);
                }
            }
        }
    }
    Ok(out)
}
pub(crate) fn query_allowed(options: &Options, command: u16, values: &Value) -> Result<bool> {
    if query_specs(options)?
        .iter()
        .any(|(c, v)| *c == command && v == values)
    {
        return Ok(true);
    }
    Ok(options.task == Task::GuildWar
        && match command {
            24200 | 24208 | 24213 | 20030 => *values == json!({}),
            24201 => {
                values.as_object().is_some_and(|m| m.len() == 1)
                    && n(values, "pos").is_ok_and(|pos| (1..=255).contains(&pos))
            }
            _ => false,
        })
}
pub(crate) fn continues(before: &Snapshot, after: &Snapshot, _options: &Options) -> Result<bool> {
    if before.role != after.role
        || before.resources != after.resources
        || before.task != after.task
        || after.now < before.now
    {
        return Ok(false);
    }
    if before.task == Task::GuildRace {
        let a = before.page(21300)?;
        let b = after.page(21300)?;
        return Ok(["fid", "max_id", "count", "buy_count"]
            .iter()
            .all(|key| a[*key] == b[*key])
            && list(a, "info")?
                .iter()
                .map(|row| row["boss_id"].clone())
                .collect::<Vec<_>>()
                == list(b, "info")?
                    .iter()
                    .map(|row| row["boss_id"].clone())
                    .collect::<Vec<_>>());
    }
    let a = before.page(24204)?;
    let b = after.page(24204)?;
    if ["start_time", "end_time"]
        .iter()
        .any(|key| a[*key] != b[*key])
    {
        return Ok(false);
    }
    if let (Some(a), Some(b)) = (before.pages.get("24200"), after.pages.get("24200")) {
        if ["g_id", "g_sid", "count"]
            .iter()
            .any(|key| a[*key] != b[*key])
        {
            return Ok(false);
        }
    }
    let a = before.page(24220)?;
    let b = after.page(24220)?;
    if a["end_time"] != b["end_time"] || a["result"] != b["result"] {
        return Ok(false);
    }
    let role = before.role_value()?;
    for owned in list(a, "guild_war_box")?
        .iter()
        .filter(|row| row["rid"] == role.rid && row["sid"] == role.server_id)
    {
        if !list(b, "guild_war_box")?.iter().any(|row| row == owned) {
            return Ok(false);
        }
    }
    Ok(true)
}
#[path = "guild_modes_battle.rs"]
pub(crate) mod battle;
#[path = "guild_modes_resources.rs"]
pub(crate) mod resources;
pub(crate) use battle::Control;
#[path = "guild_modes_settlement.rs"]
mod settlement;
pub(crate) use settlement::{delivered, native_snapshot};
pub(crate) fn ack_matches(plan: &Plan, command: u16) -> bool {
    command == plan.command() || plan.command() == 21317 && command == 21309
}
