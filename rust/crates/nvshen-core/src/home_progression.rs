//! 家園、徽章、閻浮寶樹的原选项、配置与独立状态/资源结算。
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "家園、徽章或閻浮寶樹原生状态、资源或选项未确认".into()
}
pub(crate) fn n(value: &Value, key: &str) -> Result<u32> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
pub(crate) fn list<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    value.get(key).and_then(Value::as_array).ok_or_else(bad)
}
pub(crate) fn native<'a>(codec: &Codec, packet: &'a Packet) -> Result<&'a Value> {
    let bundled = Codec::bundled().map_err(|_| bad())?;
    if codec.schema.recv.get(&packet.command.to_string())
        != bundled.schema.recv.get(&packet.command.to_string())
    {
        return Err(bad());
    }
    crate::economic_resources::complete_native_packet(codec, packet).map_err(|_| bad())
}
pub(crate) use crate::usegift::{outbound, Read};
pub(crate) const MUTATIONS: [u16; 6] = [22203, 26003, 26014, 26016, 29601, 29622];
pub(crate) const PAGES: [u16; 10] = [
    22200, 26001, 26004, 26009, 26013, 26019, 26020, 29604, 29607, 29620,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    saved: Value,
    pub(crate) task: String,
    pub(crate) dry: bool,
    pub(crate) maximum: u32,
    pub(crate) claim: bool,
    pub(crate) claim_coin: bool,
    pub(crate) visit: bool,
    pub(crate) energize: bool,
    pub(crate) per_id: u32,
    pub(crate) unlock: bool,
    pub(crate) advance: bool,
    pub(crate) max_claim: u32,
    pub(crate) upgrade: bool,
    pub(crate) max_upgrades: u32,
    // The common sealed executor has no legacy weekly operation for these tasks.
    pub(crate) cart: Vec<(String, u32, u32, u32)>,
    pub(crate) period: String,
}
impl Options {
    pub(crate) fn for_task(task: &str, raw: Option<&Value>) -> Result<Self> {
        Self::parse(Some(
            &json!({"task":task,"params":raw.cloned().unwrap_or(Value::Null)}),
        ))
    }
    pub(crate) fn parse(raw: Option<&Value>) -> Result<Self> {
        let saved = raw.cloned().ok_or_else(bad)?;
        let task = saved["task"]
            .as_str()
            .filter(|s| ["homeworld", "halidom", "yanfu"].contains(s))
            .ok_or_else(bad)?
            .to_owned();
        let original = &saved["params"];
        let empty = original.is_null()
            || (task != "homeworld"
                && [json!(false), json!(0), json!(""), json!([])].contains(original));
        let map = if empty {
            None
        } else {
            Some(original.as_object().ok_or_else(bad)?)
        };
        let flag = |key: &str, default| -> Result<bool> {
            map.and_then(|m| m.get(key))
                .map_or(Ok(default), |v| v.as_bool().ok_or_else(bad))
        };
        let number = |key: &str, default, max| -> Result<u32> {
            let value = map.and_then(|m| m.get(key)).map_or(Ok(default), |v| {
                v.as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(bad)
            })?;
            if value > max {
                Err(bad())
            } else {
                Ok(value)
            }
        };
        let dry = flag("dry_run", task != "yanfu")?;
        let mut value = Self {
            saved: saved.clone(),
            task: task.clone(),
            dry,
            maximum: 0,
            claim: false,
            claim_coin: false,
            visit: false,
            energize: false,
            per_id: 0,
            unlock: false,
            advance: false,
            max_claim: 0,
            upgrade: false,
            max_upgrades: 0,
            cart: vec![],
            period: "none".into(),
        };
        match task.as_str() {
            "homeworld" => {
                value.claim = flag("claim", true)?;
                value.claim_coin = flag("claim_coin", true)?;
                value.visit = flag("visit", false)?;
                value.maximum = 22;
            }
            "halidom" => {
                value.energize = flag("do", false)?;
                value.maximum = number("times", 20, 200)?;
                value.per_id = number("per_id", 6, 50)?;
                value.unlock = flag("unlock", false)?;
                value.advance = flag("advance", false)?;
            }
            "yanfu" => {
                value.claim = flag("claim", true)?;
                value.max_claim = number("max_claim", 13, 50)?;
                value.upgrade = flag("upgrade", false)?;
                value.max_upgrades = number("max_upgrades", 3, 50)?;
                value.maximum = value.max_claim + value.max_upgrades;
            }
            _ => return Err(bad()),
        }
        Ok(value)
    }
    pub(crate) fn saved(&self) -> &Value {
        &self.saved
    }
    pub(crate) fn writes(&self) -> bool {
        !self.dry
            && match self.task.as_str() {
                "homeworld" => self.claim || self.claim_coin || self.visit,
                "halidom" => self.energize && self.maximum > 0 && self.per_id > 0,
                "yanfu" => {
                    self.claim && self.max_claim > 0 || self.upgrade && self.max_upgrades > 0
                }
                _ => false,
            }
    }
    pub(crate) fn no_query(&self) -> bool {
        false
    }
    pub(crate) fn task_key(&self) -> &'static str {
        match self.task.as_str() {
            "homeworld" => "homeworld",
            "halidom" => "halidom",
            _ => "yanfu",
        }
    }
    pub(crate) fn options_evidence(&self) -> Value {
        json!({"raw":self.saved["params"],"dryRun":self.dry,"maximum":self.maximum,"perId":self.per_id,"claim":self.claim,"claimCoin":self.claim_coin,"visit":self.visit,"energize":self.energize,"unlock":self.unlock,"advance":self.advance,"upgrade":self.upgrade,"maxClaim":self.max_claim,"maxUpgrades":self.max_upgrades})
    }
}

pub(crate) fn rules() -> Result<&'static Value> {
    static RULES: std::sync::OnceLock<Result<Value>> = std::sync::OnceLock::new();
    RULES
        .get_or_init(|| {
            let value: Value =
                serde_json::from_str(include_str!("../../../data/home-progression-rules.json"))
                    .map_err(|_| bad())?;
            if value["schema"] != 1
                || value["home_suits"]
                    .as_object()
                    .is_none_or(|m| m.len() != 20)
            {
                return Err(bad());
            }
            for (key, row) in value["home_suits"].as_object().ok_or_else(bad)? {
                let id = n(row, "id")?;
                if key != &id.to_string()
                    || !(1..=5).contains(&n(row, "set_id")?)
                    || ![3, 6, 10, 16].contains(&n(row, "num")?)
                {
                    return Err(bad());
                }
                costs(&row["rewards"])?;
            }
            let badges = value["badges"]
                .as_object()
                .filter(|m| !m.is_empty())
                .ok_or_else(bad)?;
            for (key, row) in badges {
                let id = n(row, "id")?;
                let max = n(row, "maxLevel")?;
                let camp = n(row, "camp")?;
                if key != &id.to_string()
                    || !(1..=255).contains(&id)
                    || !(1..=5).contains(&camp)
                    || max == 0
                    || max > 65535
                    || n(row, "maxStep")? == 0
                    || n(row, "maxStep")? > 255
                    || row["name"].as_str().is_none_or(str::is_empty)
                    || row["levels"]
                        .as_object()
                        .is_none_or(|m| m.len() != max as usize)
                {
                    return Err(bad());
                }
                for level in 1..=max {
                    let item = &row["levels"][level.to_string()];
                    let gain = n(item, "gain")?;
                    let total = n(item, "total")?;
                    let cost = costs(&item["cost"])?;
                    if n(item, "id")? != id
                        || n(item, "level")? != level
                        || cost.keys().copied().collect::<BTreeSet<_>>()
                            != BTreeSet::from([1, 17000 + camp])
                        || gain > total
                        || level == max && (gain != 0 || total != 0)
                        || level < max && (gain == 0 || total == 0)
                    {
                        return Err(bad());
                    }
                }
            }
            let yanfu = &value["yanfu"];
            for name in ["items", "levels", "stars"] {
                if yanfu[name].as_object().is_none_or(|m| m.is_empty()) {
                    return Err(bad());
                }
            }
            for (key, row) in yanfu["items"].as_object().ok_or_else(bad)? {
                if key != &n(row, "id")?.to_string() || !(1..=4).contains(&n(row, "type")?) {
                    return Err(bad());
                }
            }
            for (key, row) in yanfu["levels"].as_object().ok_or_else(bad)? {
                let level = n(row, "lev")?;
                if key != &format!("{}_{}", n(row, "type")?, level)
                    || level == 0
                    || level > 255
                    || !(1..=4).contains(&n(row, "type")?)
                    || n(row, "limit_star")? == 0
                {
                    return Err(bad());
                }
                let cost = costs(&row["expend"])?;
                if level == 1 && !cost.is_empty()
                    || level > 1
                        && cost.keys().copied().collect::<BTreeSet<_>>()
                            != BTreeSet::from([1, 72005])
                {
                    return Err(bad());
                }
            }
            for (key, row) in yanfu["stars"].as_object().ok_or_else(bad)? {
                if key != &format!("{}_{}", n(row, "type")?, n(row, "star")?)
                    || n(row, "star")? == 0
                    || yanfu["levels"]
                        .get(format!("{}_{}", n(row, "type")?, n(row, "limit_lev")?))
                        .is_none()
                {
                    return Err(bad());
                }
            }
            crate::pyramid::Rules::asset_labels()?;
            Ok(value)
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn costs(raw: &Value) -> Result<BTreeMap<u32, u64>> {
    let mut out = BTreeMap::new();
    for pair in raw.as_array().ok_or_else(bad)? {
        let row = pair
            .as_array()
            .filter(|row| row.len() == 2)
            .ok_or_else(bad)?;
        let id = row[0]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(bad)?;
        let amount = row[1]
            .as_u64()
            .filter(|n| *n > 0 && *n <= u32::MAX as u64)
            .ok_or_else(bad)?;
        if out.insert(id, amount).is_some() {
            return Err(bad());
        }
    }
    Ok(out)
}
pub(crate) fn pass_rules() -> Result<&'static crate::battlepass::Rules> {
    static RULES: std::sync::OnceLock<Result<crate::battlepass::Rules>> =
        std::sync::OnceLock::new();
    RULES
        .get_or_init(|| {
            let bytes = crate::embedded_json::battlepass_rules_bytes().map_err(|_| bad())?;
            crate::battlepass::Rules::parse(
                &serde_json::from_slice(bytes).map_err(|_| bad())?,
            )
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn attrs(raw: &Value, rows: &str, key: &str, val: &str) -> Result<Value> {
    let mut result = raw.clone();
    let list = result[rows].as_array_mut().ok_or_else(bad)?;
    let mut seen = BTreeSet::new();
    for row in list.iter() {
        let id = n(row, key)?;
        n(row, val)?;
        if id == 0 || !seen.insert(id) {
            return Err(bad());
        }
    }
    list.sort_by_key(|r| r[key].as_u64().unwrap_or(0));
    Ok(result)
}

pub(crate) fn validate_page(command: u16, raw: &Value) -> Result<Value> {
    let config = rules()?;
    let mut value = raw.clone();
    match command {
        22200 => {
            let mut seen = BTreeSet::new();
            for row in value["list"].as_array_mut().ok_or_else(bad)? {
                let id = n(row, "id")?;
                let rule = &config["badges"][id.to_string()];
                let level = n(row, "lev")?;
                let max = n(rule, "maxLevel")?;
                if !seen.insert(id)
                    || level == 0
                    || level > max
                    || n(row, "step")? > n(rule, "maxStep")?
                    || level == max && n(row, "exp")? != 0
                    || level < max
                        && n(row, "exp")? >= n(&rule["levels"][level.to_string()], "total")?
                {
                    return Err(bad());
                }
                *row = attrs(row, "all_attr", "name", "val")?;
            }
            value["list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .sort_by_key(|r| r["id"].as_u64().unwrap_or(0));
        }
        29604 => {
            let mut seen = BTreeSet::new();
            for row in value["list"].as_array_mut().ok_or_else(bad)? {
                let id = n(row, "id")?;
                let kind = n(&config["yanfu"]["items"][id.to_string()], "type")?;
                let lev = n(row, "lev")?;
                let star = n(row, "star")?;
                if !seen.insert(id)
                    || n(row, "is_control")? > 1
                    || lev == 0 && star != 0
                    || lev > 0
                        && lev
                            > n(
                                &config["yanfu"]["stars"][format!("{kind}_{star}")],
                                "limit_lev",
                            )?
                {
                    return Err(bad());
                }
                *row = attrs(row, "attrs", "attr_id", "attr_val")?;
            }
            value["list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .sort_by_key(|r| r["id"].as_u64().unwrap_or(0));
        }
        29607 => value = attrs(&value, "attrs", "attr_id", "attr_val")?,
        29620 => {
            value = crate::battlepass::State::parse(29620, value, pass_rules()?)?
                .value()
                .clone()
        }
        26004 => {
            if n(&value, "is_finish")? > 1 {
                return Err(bad());
            }
            n(&value, "use_id")?;
            n(&value, "max_soft")?;
            for row in list(&value, "list")? {
                n(row, "id")?;
            }
        }
        26013 => {
            let mut seen = BTreeSet::new();
            for row in value["list"].as_array_mut().ok_or_else(bad)? {
                let sid = n(row, "set_id")?;
                if !(1..=5).contains(&sid) || !seen.insert(sid) {
                    return Err(bad());
                }
                let mut ids = BTreeSet::new();
                for reward in list(row, "reward")? {
                    let id = n(reward, "id")?;
                    if config["home_suits"].get(id.to_string()).is_none()
                        || n(&config["home_suits"][id.to_string()], "set_id")? != sid
                        || !ids.insert(id)
                    {
                        return Err(bad());
                    }
                }
                for item in list(row, "collect")? {
                    if n(item, "bid")? == 0 {
                        return Err(bad());
                    }
                }
                row["reward"]
                    .as_array_mut()
                    .ok_or_else(bad)?
                    .sort_by_key(|v| v["id"].as_u64().unwrap_or(0));
                row["collect"]
                    .as_array_mut()
                    .ok_or_else(bad)?
                    .sort_by_key(|v| v["bid"].as_u64().unwrap_or(0));
            }
            value["list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .sort_by_key(|r| r["set_id"].as_u64().unwrap_or(0));
        }
        26001 => {
            if n(&value, "floor")? > 255 {
                return Err(bad());
            }
            n(&value, "acc_hook_time")?;
            n(&value, "soft")?;
            list(&value, "list")?;
        }
        26009 | 26019 => {
            for row in list(&value, "list")? {
                if n(row, "rid")? == 0 || row["srv_id"].as_str().is_none_or(str::is_empty) {
                    return Err(bad());
                }
            }
        }
        26020 => {
            n(&value, "my_rank")?;
            n(&value, "my_score")?;
            list(&value, "rank_list")?;
        }
        _ => return Err(bad()),
    }
    Ok(value)
}
pub(crate) fn page_key(command: u16, _value: &Value) -> Result<String> {
    if PAGES.contains(&command) {
        Ok(command.to_string())
    } else {
        Err(bad())
    }
}
pub(crate) fn query_specs(options: &Options) -> Result<Vec<(u16, Value)>> {
    let mut out = vec![(1199, json!({}))];
    let pages = match options.task.as_str() {
        "homeworld" => vec![26004, 26013, 26019, 26020],
        "halidom" => vec![22200],
        "yanfu" => vec![29604, 29607, 29620],
        _ => return Err(bad()),
    };
    out.extend(pages.into_iter().map(|c| (c, json!({}))));
    for c in [10500, 10501, 10502, 10503, 10300, 1199] {
        out.push((c, json!({})));
    }
    Ok(out)
}
pub(crate) fn extra_specs(options: &Options, packets: &[Packet]) -> Result<Vec<(u16, Value)>> {
    let mut out = vec![];
    if options.task == "homeworld" {
        let figure = packets
            .iter()
            .rev()
            .find(|p| p.command == 26004)
            .and_then(|p| p.data.as_ref())
            .ok_or_else(bad)?;
        if n(figure, "is_finish")? == 1 && n(figure, "use_id")? > 0 {
            out.push((26001, json!({"floor":0})));
            if options.visit {
                out.push((26009, json!({})));
            }
            out.push((1199, json!({})));
        }
    }
    Ok(out)
}
pub(crate) fn snapshot_specs(options: &Options, packets: &[Packet]) -> Result<Vec<(u16, Value)>> {
    let mut out = query_specs(options)?;
    out.extend(extra_specs(options, packets)?);
    Ok(out)
}
pub(crate) fn query_allowed(options: &Options, command: u16, values: &Value) -> Result<bool> {
    Ok(query_specs(options)?
        .iter()
        .any(|(c, v)| *c == command && v == values)
        || options.task == "homeworld"
            && ((command == 26001 && *values == json!({"floor":0}))
                || (command == 26009 && options.visit && *values == json!({}))))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Quote {
    pub(crate) kind: String,
    pub(crate) owner: u32,
    pub(crate) id: u32,
    pub(crate) count: u32,
    pub(crate) awards: BTreeMap<u32, u64>,
    pub(crate) debits: BTreeMap<u32, u64>,
    pub(crate) source: Value,
    pub(crate) expiry: u32,
    pub(crate) weekly: bool,
}
impl Quote {
    pub(crate) fn key(&self) -> String {
        format!("{}:{}:{}", self.kind, self.owner, self.id)
    }
    pub(crate) fn command(&self) -> u16 {
        match self.kind.as_str() {
            "suit" => 26014,
            "home_coin" => 26016,
            "visit" => 26003,
            "badge" => 22203,
            "treasure" => 29601,
            "pass" => 29622,
            _ => 0,
        }
    }
    pub(crate) fn values(&self) -> Value {
        match self.kind.as_str() {
            "home_coin" => json!({}),
            "visit" => self.source.clone(),
            "pass" => json!({"reward_id":self.id}),
            _ => json!({"id":self.id}),
        }
    }
}
fn quote(
    kind: &str,
    owner: u32,
    id: u32,
    awards: BTreeMap<u32, u64>,
    debits: BTreeMap<u32, u64>,
    source: Value,
) -> Quote {
    Quote {
        kind: kind.into(),
        owner,
        id,
        count: 1,
        awards,
        debits,
        source,
        expiry: 0,
        weekly: false,
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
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
    pub(crate) fn balance(&self) -> Result<u32> {
        n(&self.resources.wallet, "gold")
    }
    pub(crate) fn page(&self, command: u16) -> Result<&Value> {
        self.pages.get(&command.to_string()).ok_or_else(bad)
    }
    pub(crate) fn quotes(&self, options: &Options) -> Result<Vec<Quote>> {
        let config = rules()?;
        let mut out = vec![];
        match options.task.as_str() {
            "homeworld" => {
                if options.claim {
                    for row in list(self.page(26013)?, "list")? {
                        let sid = n(row, "set_id")?;
                        let claimed = list(row, "reward")?
                            .iter()
                            .map(|r| n(r, "id"))
                            .collect::<Result<BTreeSet<_>>>()?;
                        for tier in config["home_suits"].as_object().ok_or_else(bad)?.values() {
                            let id = n(tier, "id")?;
                            if n(tier, "set_id")? == sid
                                && list(row, "collect")?.len() >= n(tier, "num")? as usize
                                && !claimed.contains(&id)
                            {
                                out.push(quote(
                                    "suit",
                                    sid,
                                    id,
                                    costs(&tier["rewards"])?,
                                    BTreeMap::new(),
                                    row.clone(),
                                ));
                            }
                        }
                    }
                }
                out.sort_by_key(|q| (q.owner, q.id));
                let figure = self.page(26004)?;
                if n(figure, "is_finish")? == 0 {
                    return Ok(out);
                }
                if n(figure, "use_id")? == 0 {
                    if out.is_empty() {
                        return Err("家園尚未选择初始形象，需在游戏内选择；未自动更改".into());
                    }
                    return Ok(out);
                }
                let room = self.page(26001)?;
                if options.claim_coin && n(room, "acc_hook_time")? > 0 {
                    out.push(quote(
                        "home_coin",
                        0,
                        0,
                        BTreeMap::new(),
                        BTreeMap::new(),
                        room.clone(),
                    ));
                }
                if options.visit {
                    if let Some(target) = list(self.page(26009)?, "list")?.first() {
                        out.push(quote(
                            "visit",
                            0,
                            n(target, "rid")?,
                            BTreeMap::new(),
                            BTreeMap::new(),
                            json!({"rid":target["rid"],"srv_id":target["srv_id"],"floor":0}),
                        ));
                    }
                }
            }
            "halidom" => {
                if !options.energize || options.maximum == 0 || options.per_id == 0 {
                    return Ok(out);
                }
                if !options.dry && (options.unlock || options.advance) {
                    return Err(
                        "徽章激活、进阶需要在游戏内明确选取伙伴；未自动选卡，注能也未执行".into(),
                    );
                }
                for row in list(self.page(22200)?, "list")? {
                    let id = n(row, "id")?;
                    let rule = &config["badges"][id.to_string()];
                    let level = n(row, "lev")?;
                    if level < n(rule, "maxLevel")? {
                        out.push(quote(
                            "badge",
                            0,
                            id,
                            BTreeMap::new(),
                            costs(&rule["levels"][level.to_string()]["cost"])?,
                            row.clone(),
                        ));
                    }
                }
            }
            "yanfu" => {
                let state = crate::battlepass::State::parse(
                    29620,
                    self.page(29620)?.clone(),
                    pass_rules()?,
                )?;
                if options.claim && options.max_claim > 0 {
                    let pass_options = crate::battlepass::Options::parse(Some(
                        &json!({"claim":true,"meme_only":true,"unlock_profitable":false,"allow_meme_resources":false,"dry_run":false,"max_claim":1}),
                    ))?;
                    if let Some(target) = state.ready(pass_rules()?, u64::from(self.now))?.first() {
                        if let Some(plan) = crate::battlepass::plan_claim(
                            &state,
                            pass_rules()?,
                            &pass_options,
                            1,
                            u64::from(self.now),
                        )? {
                            out.push(quote(
                                "pass",
                                0,
                                target.identity().reward_id,
                                plan.items.clone(),
                                BTreeMap::new(),
                                state.value().clone(),
                            ));
                        }
                    }
                }
                if options.upgrade && options.max_upgrades > 0 {
                    for row in list(self.page(29604)?, "list")? {
                        let id = n(row, "id")?;
                        let kind = n(&config["yanfu"]["items"][id.to_string()], "type")?;
                        let level = n(row, "lev")?;
                        let star = n(row, "star")?;
                        if level == 0 {
                            continue;
                        }
                        let cap = &config["yanfu"]["stars"][format!("{kind}_{star}")];
                        let next = &config["yanfu"]["levels"][format!("{kind}_{}", level + 1)];
                        if level < n(cap, "limit_lev")?
                            && !next.is_null()
                            && star >= n(next, "limit_star")?
                        {
                            out.push(quote(
                                "treasure",
                                0,
                                id,
                                BTreeMap::new(),
                                costs(&next["expend"])?,
                                row.clone(),
                            ));
                        }
                    }
                }
            }
            _ => return Err(bad()),
        }
        Ok(out)
    }
    pub(crate) fn seed(&self, _options: &Options) -> Result<Progress> {
        Ok(Progress::initial(_options))
    }
    pub(crate) fn plan(&self, options: &Options, progress: &Progress) -> Result<Option<Plan>> {
        if !options.writes() || progress.purchases >= options.maximum {
            return Ok(None);
        }
        for quote in self.quotes(options)? {
            let count = progress.quantities.get(&quote.key()).copied().unwrap_or(0);
            let family = |kind: &str| {
                progress
                    .quantities
                    .iter()
                    .filter(|(key, _)| key.starts_with(&format!("{kind}:")))
                    .map(|(_, n)| u64::from(*n))
                    .sum::<u64>()
            };
            if (quote.kind == "badge" && count >= options.per_id)
                || (quote.kind != "badge" && count > 0)
                || (quote.kind == "visit" && family("visit") > 0)
                || (quote.kind == "pass" && family("pass") >= u64::from(options.max_claim))
                || (quote.kind == "treasure"
                    && family("treasure") >= u64::from(options.max_upgrades))
            {
                continue;
            }
            if quote.debits.iter().any(|(bid, amount)| {
                self.resources
                    .total(*bid)
                    .map_or(true, |have| have < *amount)
            }) {
                continue;
            }
            return Ok(Some(Plan {
                quote,
                currency: 0,
                amount: 0,
                total: 0,
                cost: BTreeMap::new(),
                progress: progress.clone(),
            }));
        }
        Ok(None)
    }
}
pub(crate) fn continues(before: &Snapshot, after: &Snapshot, options: &Options) -> Result<bool> {
    if before.role != after.role || before.resources != after.resources || after.now < before.now {
        return Ok(false);
    }
    if options.task != "homeworld" {
        let mut old = before.pages.clone();
        if options.task == "yanfu" {
            if let (Some(a), Some(b)) = (old.get_mut("29620"), after.pages.get("29620")) {
                let was = n(a, "end_time")?;
                let now = n(b, "end_time")?;
                if now > was || was - now > after.now - before.now + 3 {
                    return Ok(false);
                }
                a["end_time"] = json!(now);
            }
        }
        return Ok(old == after.pages);
    }
    for command in [26004, 26013] {
        if before.page(command)? != after.page(command)? {
            return Ok(false);
        }
    }
    if let (Some(a), Some(b)) = (before.pages.get("26001"), after.pages.get("26001")) {
        let mut expected = a.clone();
        let old = n(a, "acc_hook_time")?;
        let new = n(b, "acc_hook_time")?;
        if new < old || new - old > after.now - before.now + 3 {
            return Ok(false);
        }
        expected["acc_hook_time"] = json!(new);
        if &expected != b {
            return Ok(false);
        }
    }
    Ok(true)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {
    pub(crate) cart: Vec<(String, u32, u32, u32)>,
    pub(crate) quantities: BTreeMap<String, u32>,
    pub(crate) purchases: u32,
    pub(crate) units: u32,
    pub(crate) diamond_spent: u32,
    pub(crate) completed: Vec<String>,
}
impl Progress {
    pub(crate) fn initial(_options: &Options) -> Self {
        Self {
            cart: vec![],
            quantities: BTreeMap::new(),
            purchases: 0,
            units: 0,
            diamond_spent: 0,
            completed: vec![],
        }
    }
    pub(crate) fn advanced(&self, plan: &Plan, id: &str) -> Result<Self> {
        if self != &plan.progress || self.completed.iter().any(|v| v == id) {
            return Err(bad());
        }
        let mut out = self.clone();
        out.completed.push(id.into());
        out.purchases = out.purchases.checked_add(1).ok_or_else(bad)?;
        if plan.quote.kind != "visit" {
            out.units = out.units.checked_add(1).ok_or_else(bad)?;
        }
        let amount = out.quantities.entry(plan.quote.key()).or_default();
        *amount = amount.checked_add(1).ok_or_else(bad)?;
        Ok(out)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) quote: Quote,
    pub(crate) currency: u32,
    pub(crate) amount: u32,
    pub(crate) total: u32,
    pub(crate) cost: BTreeMap<String, u32>,
    pub(crate) progress: Progress,
}
impl Plan {
    pub(crate) fn diamond_income(&self) -> Result<u64> {
        Ok(self.quote.awards.get(&3).copied().unwrap_or(0))
    }
    pub(crate) fn command(&self) -> u16 {
        self.quote.command()
    }
    pub(crate) fn values(&self) -> Value {
        self.quote.values()
    }
    pub(crate) fn allowed(&self, before: &Snapshot, options: &Options) -> Result<()> {
        if before.plan(options, &self.progress)?.as_ref() == Some(self) {
            Ok(())
        } else {
            Err(bad())
        }
    }
}
pub(crate) fn resource_rewards(
    before: &Snapshot,
    after: &Snapshot,
    plan: &Plan,
) -> Result<BTreeMap<u32, u64>> {
    let mut rewards = plan.quote.awards.clone();
    if plan.quote.kind == "home_coin" {
        let bid = crate::pyramid::Rules::asset_labels()?
            .iter()
            .find(|(_, label)| label.as_str() == "home_coin")
            .map(|(bid, _)| *bid)
            .ok_or_else(bad)?;
        let amount = after
            .resources
            .total(bid)?
            .checked_sub(before.resources.total(bid)?)
            .filter(|v| *v > 0)
            .ok_or_else(bad)?;
        rewards.insert(bid, amount);
    }
    Ok(rewards)
}
#[path = "home_progression_settlement.rs"]
mod settlement;
pub(crate) use settlement::{delivered, native_snapshot};
#[path = "home_progression_resources.rs"]
mod resources;
#[cfg(test)]
#[path = "home_progression_tests.rs"]
mod tests;
