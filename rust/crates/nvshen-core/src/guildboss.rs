//! Daily 90013 only. Native observations and pure decisions never grant a sender.
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, String>;
fn bad() -> String {
    "公會Boss原生状态或保存参数未确认".into()
}
fn rules() -> Result<Value> {
    let r: Value = serde_json::from_str(include_str!("../../../data/guildboss-native-rules.json"))
        .map_err(|_| bad())?;
    let sources = r["sources"].as_object().ok_or_else(bad)?;
    if r["schema"] != 1
        || r["dailyId"] != 90013
        || r["dailyTarget"] != 3
        || r["savedFormationType"] != 4
        || r["combatType"] != 9
        || r["firstPaidCost"]
            != json!({"nativeAsset":15,"amount":20,"wallet":"gold","redGoldPermitted":false})
        || sources.len() < 10
        || sources.values().any(|h| {
            h.as_str()
                .is_none_or(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
        })
    {
        return Err(bad());
    }
    Ok(r)
}
fn n(v: &Value, k: &str) -> Result<u32> {
    v.get(k)
        .and_then(Value::as_u64)
        .and_then(|x| u32::try_from(x).ok())
        .ok_or_else(bad)
}
fn rows<'a>(v: &'a Value, k: &str) -> Result<&'a Vec<Value>> {
    v.get(k).and_then(Value::as_array).ok_or_else(bad)
}
pub(crate) fn validate_quota(value: &Value) -> Result<()> {
    for field in ["info", "combat_info"] {
        let mut ids = BTreeSet::new();
        for row in rows(value, field)? {
            let id = n(row, "boss_id")?;
            if id == 0 || !ids.insert(id) {
                return Err(bad());
            }
            n(row, if field == "info" { "hp" } else { "dps" })?;
        }
    }
    for key in ["fid", "max_id", "count", "buy_count", "ref_time"] {
        n(value, key)?;
    }
    Ok(())
}
fn last(p: &[Packet], c: u16) -> Result<&Value> {
    p.iter()
        .rev()
        .find(|p| p.command == c)
        .and_then(|p| p.data.as_ref())
        .ok_or_else(bad)
}
pub(crate) fn native<'a>(codec: &Codec, p: &'a Packet) -> Result<&'a Value> {
    let bundled = Codec::bundled().map_err(|_| bad())?;
    if codec.schema.recv.get(&p.command.to_string())
        != bundled.schema.recv.get(&p.command.to_string())
    {
        return Err(bad());
    }
    crate::economic_resources::complete_native_packet(codec, p).map_err(|_| bad())
}
pub(crate) fn history(codec: &Codec, p: &[Packet], floor: Option<u64>) -> Result<()> {
    if p.is_empty() || p.len() > 4096 {
        return Err(bad());
    }
    let mut cursor = floor;
    let mut bytes = 0usize;
    for packet in p {
        if cursor.is_some_and(|c| c.checked_add(1) != Some(packet.sequence)) {
            return Err(bad());
        }
        native(codec, packet)?;
        bytes = bytes
            .checked_add(packet.body.len() + 6)
            .filter(|x| *x <= 16 * 1024 * 1024)
            .ok_or_else(bad)?;
        cursor = Some(packet.sequence);
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub(crate) want: u32,
    pub(crate) buy_limit: u32,
    pub(crate) dry: bool,
}
impl Options {
    pub(crate) fn replay(saved: &Value, profile: Option<&Value>) -> Result<Self> {
        match profile {
            None => Self::parse(saved),
            Some(value) if value == &json!({"schema":1,"task":"guildboss","mode":"DAILY"}) => {
                Self::daily(saved)
            }
            Some(value) if value == &json!({"schema":2,"task":"guildboss","mode":"DAILY_V8"})=>Self::complete_daily(saved),
            _ => Err(bad()),
        }
    }
    pub(crate) fn parse(saved: &Value) -> Result<Self> {
        let p = saved.as_object().ok_or_else(bad)?;
        // The registered Python entry reads want, buy_limit and dry_run only.
        // times/formation_type/race_sweep remain stored but grant no different flow.
        let count = |k: &str, d: u32, max: u32| {
            p.get(k).map_or(Ok(d), |v| {
                v.as_u64()
                    .and_then(|x| u32::try_from(x).ok())
                    .filter(|x| *x <= max)
                    .ok_or_else(bad)
            })
        };
        let value = Self {
            want: count("want", 3, 20)?,
            buy_limit: count("buy_limit", 1, 1)?,
            dry: p
                .get("dry_run")
                .map_or(Ok(false), |v| v.as_bool().ok_or_else(bad))?,
        };
        Ok(value)
    }
    pub(crate) fn complete_daily(saved:&Value)->Result<Self>{
        let mut effective=saved.clone();let row=effective.as_object_mut().ok_or_else(bad)?;
        let cap=row.get("buy_limit").map_or(Ok(1),|v|v.as_u64().map(|n|n.min(1)).ok_or_else(bad))?;
        row.insert("want".into(),json!(3));row.insert("buy_limit".into(),json!(cap));Self::parse(&effective)
    }
    pub(crate) fn daily(saved: &Value) -> Result<Self> {
        let p = saved.as_object().ok_or_else(bad)?;
        let buy_limit = p.get("buy_limit").map_or(Ok(1), |v| {
            v.as_u64().map(|n| n.min(1) as u32).ok_or_else(bad)
        })?;
        Ok(Self {
            want: 3,
            buy_limit,
            dry: false,
        })
    }
    pub(crate) fn non_consuming(&self) -> bool {
        self.dry || self.want == 0
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Daily {
    pub(crate) row: Value,
    pub(crate) value: u32,
    pub(crate) complete: bool,
}
impl Daily {
    pub(crate) fn read(v: &Value) -> Result<Self> {
        let selected = rows(v, "quest_list")?
            .iter()
            .filter(|r| r["id"] == 90013)
            .collect::<Vec<_>>();
        if selected.len() != 1 {
            return Err(bad());
        }
        let row = selected[0];
        let finish = n(row, "finish")?;
        let progress = rows(row, "progress")?;
        if finish == 2 && progress.is_empty() {
            return Ok(Self {
                row: row.clone(),
                value: 3,
                complete: true,
            });
        }
        if finish > 2 || progress.len() != 1 || n(&progress[0], "target_val")? != 3 {
            return Err(bad());
        }
        let value = n(&progress[0], "value")?;
        if value > 3 || (finish > 0) != (value == 3) {
            return Err(bad());
        }
        Ok(Self {
            row: row.clone(),
            value,
            complete: finish > 0,
        })
    }
}
#[derive(Clone)]
pub(crate) struct Before {
    pub(crate) role: Role,
    pub(crate) quota: Value,
    pub(crate) daily: Daily,
    pub(crate) wallet: Value,
    pub(crate) now: u32,
    pub(crate) cursor: u64,
    pub(crate) idle: bool,
}
impl Before {
    pub(crate) fn observe(codec: &Codec, role: &Role, packets: &[Packet]) -> Result<Self> {
        rules()?;
        history(codec, packets, None)?;
        if role.rid == 0 || role.server_id.is_empty() {
            return Err(bad());
        }
        let native_role = last(packets, 10301)?;
        if n(native_role, "rid")? != role.rid || native_role["srv_id"] != role.server_id {
            return Err(bad());
        }
        let mut now = 0;
        for packet in packets.iter().filter(|p| p.command == 1199) {
            let next = n(packet.data.as_ref().ok_or_else(bad)?, "time")?;
            crate::spending::server_day(i64::from(next)).map_err(|_| bad())?;
            if next < now
                || now != 0 && (u64::from(now) + 28800) / 86400 != (u64::from(next) + 28800) / 86400
            {
                return Err(bad());
            }
            now = next;
        }
        if now == 0 {
            return Err(bad());
        }
        let quota = last(packets, 21300)?.clone();
        for field in ["info", "combat_info"] {
            let mut ids = BTreeSet::new();
            for row in rows(&quota, field)? {
                let id = n(row, "boss_id")?;
                if id == 0 || !ids.insert(id) {
                    return Err(bad());
                }
                n(row, if field == "info" { "hp" } else { "dps" })?;
            }
        }
        for key in ["fid", "max_id", "count", "buy_count", "ref_time"] {
            n(&quota, key)?;
        }
        let combat = n(last(packets, 20030)?, "is_in_combat")?;
        if combat > 1 {
            return Err(bad());
        }
        let wallet = last(packets, 10302)?.clone();
        if !crate::login::gateway::valid_assets(&wallet) {
            return Err(bad());
        }
        // A full wallet is queried last; an intervening asset update would make
        // the retained full snapshot stale, so publication must collect again.
        let wallet_at = packets
            .iter()
            .rev()
            .find(|p| p.command == 10302)
            .ok_or_else(bad)?
            .sequence;
        if packets
            .iter()
            .any(|p| p.sequence > wallet_at && p.command == 10305)
        {
            return Err(bad());
        }
        Ok(Self {
            role: role.clone(),
            quota,
            daily: Daily::read(last(packets, 10400)?)?,
            wallet,
            now,
            cursor: packets.last().ok_or_else(bad)?.sequence,
            idle: combat == 0,
        })
    }
    pub(crate) fn day(&self) -> Result<i64> {
        crate::spending::server_day(i64::from(self.now)).map_err(|_| bad())
    }
    pub(crate) fn boss(&self) -> Result<u32> {
        rows(&self.quota, "info")?
            .first()
            .map(|r| n(r, "boss_id"))
            .transpose()?
            .ok_or_else(bad)
    }
    pub(crate) fn count(&self) -> Result<u32> {
        n(&self.quota, "count")
    }
    pub(crate) fn bought(&self) -> Result<u32> {
        n(&self.quota, "buy_count")
    }
    pub(crate) fn dps(&self, boss: u32) -> Result<u32> {
        rows(&self.quota, "combat_info")?
            .iter()
            .find(|r| r["boss_id"] == boss)
            .map(|r| n(r, "dps"))
            .unwrap_or(Ok(0))
    }
    pub(crate) fn same_target(&self, other: &Self, boss: u32) -> Result<()> {
        if self.role.rid != other.role.rid
            || self.role.server_id != other.role.server_id
            || self.day() != other.day()
            || self.quota["fid"] != other.quota["fid"]
            || !rows(&other.quota, "info")?
                .iter()
                .any(|r| r["boss_id"] == boss)
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn paid_compatible(
        &self,
        after: &Self,
        elapsed: std::time::Duration,
        boss: u32,
    ) -> Result<()> {
        self.same_target(after, boss)?;
        let mut expected = self.quota.clone();
        expected["ref_time"] = after.quota["ref_time"].clone();
        expected["info"] = after.quota["info"].clone();
        let old = n(&self.quota, "ref_time")?;
        let next = n(&after.quota, "ref_time")?;
        if expected != after.quota
            || next > old
            || u64::from(old - next) > elapsed.as_secs().saturating_add(3)
        {
            return Err(bad());
        }
        let before = rows(&self.quota, "info")?
            .iter()
            .map(|r| Ok((n(r, "boss_id")?, n(r, "hp")?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let current = rows(&after.quota, "info")?
            .iter()
            .map(|r| Ok((n(r, "boss_id")?, n(r, "hp")?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        if before.len() != current.len()
            || before
                .iter()
                .any(|(id, hp)| current.get(id).is_none_or(|v| v > hp))
            || current.get(&boss).is_none_or(|hp| *hp == 0)
            || self.daily != after.daily
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"role":self.role,"quota":self.quota,"daily":self.daily,
        "wallet":self.wallet,"serverNow":self.now,"day":self.day().ok(),"cursor":self.cursor,"idle":self.idle})
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Squad {
    pub(crate) formation_type: u16,
    pub(crate) hallows_id: u32,
    pub(crate) pos_info: Vec<Position>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Position {
    pub(crate) pos: u8,
    pub(crate) id: u32,
}
pub(crate) fn squad(saved: &Value, partners: &[Value]) -> Result<Squad> {
    if n(saved, "type")? != 4 || partners.len() > 200000 {
        return Err(bad());
    }
    let mut owned = BTreeMap::new();
    for partner in partners {
        let id = n(partner, "partner_id")?;
        if id == 0 || n(partner, "bid")? == 0 || owned.insert(id, partner).is_some() {
            return Err(bad());
        }
        n(partner, "power")?;
        n(partner, "star")?;
        n(partner, "lev")?;
    }
    let formation_type = u16::try_from(n(saved, "formation_type")?).map_err(|_| bad())?;
    let hallows_id = n(saved, "hallows_id")?;
    let positions = rows(saved, "pos_info")?;
    if !positions.is_empty() {
        let layout = if formation_type < 10 {
            formation_type + 10
        } else {
            formation_type
        };
        // Owning formation_data.lua data_form6_data has 11..16, each orders1..6.
        let rules = rules()?;
        let legal = rules["formations"][layout.to_string()]
            .as_array()
            .ok_or_else(bad)?;
        if legal.len() != 6 || positions.len() > 6 {
            return Err(bad());
        }
        let mut places = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut bids = BTreeSet::new();
        let mut pos_info = Vec::new();
        for row in positions {
            let pos = u8::try_from(n(row, "pos")?).map_err(|_| bad())?;
            let id = n(row, "id")?;
            let hero = owned.get(&id).ok_or_else(bad)?;
            if !legal.iter().any(|p| p.as_u64() == Some(u64::from(pos)))
                || !places.insert(pos)
                || !ids.insert(id)
                || !bids.insert(n(hero, "bid")?)
            {
                return Err(bad());
            }
            pos_info.push(Position { pos, id });
        }
        return Ok(Squad {
            formation_type,
            hallows_id,
            pos_info,
        });
    }
    // fetch_partners first sorts power/star/level; Python's subsequent power
    // sort is stable. Retain that tie order rather than inventing an ID order.
    let mut sorted = partners.iter().enumerate().collect::<Vec<_>>();
    sorted.sort_by(|(i, a), (j, b)| {
        n(b, "power")
            .unwrap_or(0)
            .cmp(&n(a, "power").unwrap_or(0))
            .then_with(|| n(b, "star").unwrap_or(0).cmp(&n(a, "star").unwrap_or(0)))
            .then_with(|| n(b, "lev").unwrap_or(0).cmp(&n(a, "lev").unwrap_or(0)))
            .then(i.cmp(j))
    });
    let mut bids = BTreeSet::new();
    let mut pos_info = Vec::new();
    for (_, hero) in sorted {
        if n(hero, "power")? > 0 && bids.insert(n(hero, "bid")?) {
            pos_info.push(Position {
                pos: u8::try_from(pos_info.len() + 1).map_err(|_| bad())?,
                id: n(hero, "partner_id")?,
            });
            if pos_info.len() == 6 {
                break;
            }
        }
    }
    if pos_info.len() != 6 {
        return Err(bad());
    }
    Ok(Squad {
        formation_type: 11,
        hallows_id,
        pos_info,
    })
}
pub(crate) fn partners(codec: &Codec, packets: &[Packet], command: u16) -> Result<Vec<Value>> {
    if !matches!(command, 11025 | 11000) {
        return Err(bad());
    }
    history(codec, packets, None)?;
    let mut output = Vec::new();
    let mut indices = BTreeMap::<u32, usize>::new();
    let mut seen = false;
    for packet in packets.iter().filter(|p| p.command == command) {
        seen = true;
        let data = packet.data.as_ref().ok_or_else(bad)?;
        let mut group = BTreeSet::new();
        for row in rows(data, "partners")? {
            let id = n(row, "partner_id")?;
            if id == 0 || !group.insert(id) {
                return Err(bad());
            }
            if let Some(index) = indices.get(&id).copied() {
                output[index] = row.clone();
            } else {
                indices.insert(id, output.len());
                output.push(row.clone());
            }
        }
    }
    if !seen {
        return Err(bad());
    }
    Ok(output)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Action {
    Fight,
    FreeSweep,
    PaidSweep,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) action: Action,
    pub(crate) boss: u32,
    pub(crate) squad: Option<Squad>,
}
impl Plan {
    pub(crate) fn command(&self) -> u16 {
        if self.action == Action::Fight {
            21308
        } else {
            21317
        }
    }
    pub(crate) fn values(&self) -> Value {
        if let Some(s) = &self.squad {
            json!({"boss_id":self.boss,"formation_type":s.formation_type,"pos_info":s.pos_info,"hallows_id":s.hallows_id})
        } else {
            json!({"boss_id":self.boss})
        }
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"action":self.action,"boss":self.boss,"squad":self.squad,"command":self.command(),"values":self.values(),"dailyOnly":90013})
    }
    pub(crate) fn allowed(&self, before: &Before, options: &Options, bought: u32) -> Result<()> {
        if options.non_consuming()
            || before.daily.complete
            || !before.idle
            || self.boss == 0
            || !rows(&before.quota, "info")?
                .iter()
                .any(|r| r["boss_id"] == self.boss)
        {
            return Err(bad());
        }
        match self.action {
            Action::Fight
                if before.count()? > 0 && before.dps(self.boss)? == 0 && self.squad.is_some() => {}
            Action::FreeSweep if before.count()? > 0 && self.squad.is_none() => {}
            Action::PaidSweep
                if before.count()? == 0
                    && before.bought()? == 0
                    && options.buy_limit == 1
                    && bought == 0
                    && self.squad.is_none()
                    && n(&before.wallet, "gold")? >= 20
                    && n(&before.wallet, "red_gold")? == 0
                    && rows(&before.quota, "info")?.iter().any(|r| {
                        r["boss_id"] == self.boss && r["hp"].as_u64().is_some_and(|v| v > 0)
                    }) => {}
            _ => return Err(bad()),
        }
        Ok(())
    }
}
pub(crate) fn settle(
    codec: &Codec,
    before: &Before,
    plan: &Plan,
    events: &[Packet],
    after: &Before,
) -> Result<Value> {
    history(codec, events, Some(before.cursor))?;
    if events.last().map(|p| p.sequence) != Some(after.cursor) || after.cursor <= before.cursor {
        return Err(bad());
    }
    before.same_target(after, plan.boss)?;
    if after.daily.value != before.daily.value + 1 {
        return Err("公會Boss日常进度未独立确认，原尝试不重发".into());
    }
    let acks = events
        .iter()
        .filter(|p| p.command == plan.command())
        .collect::<Vec<_>>();
    if acks.len() != 1 || acks[0].data.as_ref().is_none_or(|v| v["code"] != 1) {
        return Err(bad());
    }
    let ack = acks[0];
    let data = ack.data.as_ref().ok_or_else(bad)?;
    if plan.action != Action::Fight && n(data, "do_count")? != 1 {
        return Err(bad());
    }
    if plan.action == Action::PaidSweep {
        if after.count()? != 0
            || after.bought()? != 1
            || before.bought()? != 0
            || before.count()? != 0
            || n(&after.wallet, "red_gold")? != n(&before.wallet, "red_gold")?
        {
            return Err(bad());
        }
    } else if before.count()? == 0
        || after.count()?.checked_add(1) != Some(before.count()?)
        || after.bought()? != before.bought()?
    {
        return Err(bad());
    }
    let spent = if plan.action == Action::PaidSweep {
        n(&before.wallet, "gold")?
            .checked_sub(n(&after.wallet, "gold")?)
            .filter(|s| *s <= 20)
            .ok_or_else(bad)?
    } else {
        0
    };
    {
        let labels: BTreeMap<u32, String> =
            serde_json::from_str(include_str!("../../../data/asset-labels.json"))
                .map_err(|_| bad())?;
        if labels.get(&3).map(String::as_str) != Some("gold") {
            return Err(bad());
        }
        let mut gold = n(&before.wallet, "gold")?;
        let mut red = n(&before.wallet, "red_gold")?;
        let mut observed_debit = 0u64;
        let maximum = if plan.action == Action::PaidSweep {
            20u64
        } else {
            0
        };
        for packet in events {
            let value = packet.data.as_ref().ok_or_else(bad)?;
            let mut observe = |key: &str, next: u32| -> Result<()> {
                let previous = match key {
                    "gold" => &mut gold,
                    "red_gold" => &mut red,
                    _ => return Ok(()),
                };
                if next < *previous {
                    if key == "red_gold" {
                        return Err("公會Boss紅鑽变化未获授权，原尝试待核实".into());
                    }
                    observed_debit = observed_debit
                        .checked_add(u64::from(*previous - next))
                        .ok_or_else(bad)?;
                    if observed_debit > maximum {
                        return Err("公會Boss钻石下降超出本次授权，原尝试待核实".into());
                    }
                }
                *previous = next;
                Ok(())
            };
            match packet.command {
                10302 => {
                    observe("gold", n(value, "gold")?)?;
                    observe("red_gold", n(value, "red_gold")?)?;
                }
                10305 => {
                    let mut seen = BTreeSet::new();
                    for row in rows(value, "assets")? {
                        let label = n(row, "label")?;
                        if !seen.insert(label) {
                            return Err(bad());
                        }
                        observe(labels.get(&label).ok_or_else(bad)?, n(row, "val")?)?;
                    }
                }
                _ => {}
            }
        }
    }
    let mut result = None;
    let mut ready = None;
    let mut initialized = false;
    let mut prepared = false;
    if plan.action == Action::Fight {
        for packet in events {
            let v = packet.data.as_ref().ok_or_else(bad)?;
            match packet.command {
                20027 | 20020 | 20013 if v["combat_type"] == 9 => {
                    initialized = true;
                    prepared = false;
                    ready = Some(if packet.command == 20013 {
                        20028
                    } else {
                        20001
                    });
                }
                20001 | 20028 if initialized && ready == Some(packet.command) => {
                    if v["code"] != 1 {
                        return Err(bad());
                    }
                    prepared = true;
                }
                20006 if v["combat_type"] == 9 => {
                    if !initialized || !prepared || result.is_some() {
                        return Err(bad());
                    }
                    result = Some(v.clone());
                }
                _ => {}
            }
        }
        if result.is_none() {
            return Err("公會Boss本次准备应答或type9结算未确认".into());
        }
    }
    Ok(
        json!({"action":plan.action,"boss":plan.boss,"dailyBefore":before.daily,"dailyAfter":after.daily,
        "nativeAck":data,"nativeBattle":result,"goldSpent":spent,
        "damageReported":if plan.action==Action::Fight {Value::Null}else{data["all_dps"].clone()},
        "nativeAwardList":if plan.action==Action::Fight {result.as_ref().map(|v|v["item_rewards"].clone()).unwrap_or(Value::Null)}else{data["award_list"].clone()},
        "killConfirmed":false,"separateGuildRewardsClaimed":false,"grantsReplay":false}),
    )
}
#[cfg(test)]
#[path = "guildboss_tests.rs"]
mod tests;

#[cfg(test)]
#[path="guildboss_v8_profile_tests.rs"]
mod complete_v8_tests;

// A new session has its own packet sequence. Never splice its reads onto the original history.
pub(crate) fn recheck_paid_sweep(before: &Before, plan: &Plan, ack: &Value, after: &Before) -> Result<Value> {
    if plan.action != Action::PaidSweep || plan.squad.is_some() || ack["code"] != 1
        || ack["do_count"] != 1 || n(ack,"all_dps")? == 0 {
        return Err("原付费扫荡缺少单次成功应答或伤害记录".into());
    }
    let awards=rows(ack,"award_list")?;
    if awards.is_empty() || awards.iter().any(|a|n(a,"bid").unwrap_or(0)==0 || n(a,"num").unwrap_or(0)==0) {
        return Err("原付费扫荡奖励无法确认".into());
    }
    before.same_target(after,plan.boss).map_err(|_|"复核时角色、服务日或首领已变化")?;
    if after.now < before.now || !after.idle || before.boss()? != plan.boss || after.boss()? != plan.boss {
        return Err("复核时点或首领状态不符".into());
    }
    if before.daily.value != 2 || before.daily.complete || after.daily.value != 3 || !after.daily.complete
        || before.count()? != 0 || after.count()? != 0 || before.bought()? != 0 || after.bought()? != 1 {
        return Err(format!("公会首领进度或次数不符：日常 {}/3，免费剩余 {}，已购 {}",after.daily.value,after.count()?,after.bought()?));
    }
    let previous=n(&before.wallet,"gold")?;
    let current=n(&after.wallet,"gold")?;
    if previous.checked_sub(current)!=Some(20) || n(&before.wallet,"red_gold")?!=n(&after.wallet,"red_gold")? {
        return Err(format!("公会首领钱包变动与首购不符：钻石 {previous} → {current}"));
    }
    Ok(json!({"action":plan.action,"boss":plan.boss,"dailyBefore":before.daily,"dailyAfter":after.daily,
        "nativeAck":ack,"nativeAwardList":awards,"damageReported":ack["all_dps"],"goldSpent":20,
        "goldBefore":previous,"goldAfter":current,"checkedAt":after.now,"independentRead":true,
        "killConfirmed":false,"separateGuildRewardsClaimed":false,"grantsReplay":false}))
}

#[cfg(test)]
mod paid_recheck_tests {
    use super::*;
    #[test]
    fn guildboss_paid_recheck_requires_matching_progress_purchase_and_wallet() {
        let pre=Before{role:Role{rid:7,server_id:"ns_300".into(),name:"test".into(),level:80},
            quota:json!({"fid":113,"info":[{"boss_id":11301}],"count":0,"buy_count":0}),
            daily:Daily{row:Value::Null,value:2,complete:false},wallet:json!({"gold":100,"red_gold":0}),
            now:1797807550,cursor:250,idle:true};
        let mut post=pre.clone(); post.now+=80;post.cursor=10;post.daily.value=3;post.daily.complete=true;
        post.quota["buy_count"]=json!(1);post.wallet["gold"]=json!(80);
        let plan=Plan{action:Action::PaidSweep,boss:11301,squad:None};
        let ack=json!({"code":1,"do_count":1,"all_dps":10,"award_list":[{"bid":10,"num":108}]});
        let check=|p:&Before,a:&Value| recheck_paid_sweep(&pre,&plan,a,p);
        assert_eq!(check(&post,&ack).unwrap()["goldSpent"],20);
        for field in ["code","do_count","award_list"] {let mut a=ack.clone();a[field]=json!(0);assert!(check(&post,&a).is_err());}
        for i in 0..9 {let mut p=post.clone(); match i {
            0=>p.role.rid+=1,1=>p.now+=86400,2=>p.quota["fid"]=json!(114),3=>p.quota["info"][0]["boss_id"]=json!(11302),
            4=>p.quota["buy_count"]=json!(0),5=>p.daily.value=2,6=>p.wallet["gold"]=json!(79),
            7=>p.wallet["red_gold"]=json!(1),_=>p.quota["count"]=json!(1)}
            assert!(check(&p,&ack).is_err());}
    }
}
