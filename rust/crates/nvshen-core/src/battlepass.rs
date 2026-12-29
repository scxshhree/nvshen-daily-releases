//! Pure pass/prayer domain rules. No session, receipt, mutation permit or I/O.
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, String>;
type Thresholds = BTreeMap<u32, u32>;
type Items = BTreeMap<u32, u64>;

const QUERIES: &[u16] = &[24952, 29331, 29620, 25219];
const MEME_ONLY: &[u16] = &[29620];
const SOURCE_HASHES: &[(&str, &str)] = &[
    (
        "src_lua/config/arena_elite_war_order_data.lua",
        "97816da7aaa01c99be06235bf72c2669bb77122fea756ff3edfadc57a5bab506",
    ),
    (
        "src_lua/config/blastia_activity_order_data.lua",
        "7a65b8ab436dd4ed56856a2be037728951f1f92c137304ba787a4f972e49b4dd",
    ),
    (
        "src_lua/config/holy_eqm_lottery_data.lua",
        "90d737c52e581c2c3c08a9c7e5b08336c56f3bb3fc38bc20b351d37aa81935ec",
    ),
    (
        "src_lua/config/arena_elite_data.lua",
        "8199a7250c31b5ace3f0fe705767f5240a1679507b19fe5a281854a275ec8b91",
    ),
    (
        "src_lua/config/holiday_new_war_order_data.lua",
        "d5a30b65375b93d9aed2929ed572553e3bcd97df31f44ae40335a5c45ddafb07",
    ),
    (
        "hotfix_lua/config/holiday_activity_order_data.lua",
        "e8e0a71da14cc220a9dbe2e3880721880bbeb8f042e01249dd19641ea4ed1777",
    ),
    (
        "hotfix_lua/config/item_data.lua",
        "c37a9add58366a9bcb72cb5df6fa8fbba258344c43519cd8bd629bc63edcc870",
    ),
];

fn ensure(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| "Expected a complete JSON object".into())
}

fn shape(value: &Value, fields: &[&str]) -> Result<()> {
    let row = object(value)?;
    ensure(
        row.len() == fields.len() && fields.iter().all(|key| row.contains_key(*key)),
        "Native/config fields are missing or unknown",
    )
}

fn number(value: &Value, maximum: u64) -> Result<u64> {
    value
        .as_u64()
        .filter(|value| *value <= maximum)
        .ok_or_else(|| "Expected an unsigned integer in its native range".into())
}

fn u32_value(value: &Value) -> Result<u32> {
    number(value, u32::MAX.into()).map(|value| value as u32)
}

fn flag(value: &Value) -> Result<u64> {
    number(value, 1)
}

fn array(value: &Value) -> Result<&Vec<Value>> {
    value
        .as_array()
        .ok_or_else(|| "Expected a complete native/config array".into())
}

fn key(value: &str, maximum: u32) -> Result<u32> {
    let ident = value
        .parse::<u32>()
        .map_err(|_| "Invalid numeric configuration identity")?;
    ensure(
        ident > 0 && ident <= maximum && ident.to_string() == value,
        "Noncanonical, zero or out-of-range configuration identity",
    )?;
    Ok(ident)
}

fn add_items(target: &mut Items, items: &Items) -> Result<()> {
    for (&bid, &count) in items {
        let total = target
            .get(&bid)
            .copied()
            .unwrap_or(0)
            .checked_add(count)
            .ok_or("Reward quantity overflow")?;
        target.insert(bid, total);
    }
    Ok(())
}

fn item_list(value: &Value) -> Result<Items> {
    let rows = array(value)?;
    ensure(!rows.is_empty(), "Configured reward items are missing")?;
    let mut items = Items::new();
    for row in rows {
        let pair = array(row)?;
        ensure(
            pair.len() == 2,
            "A reward item must contain exactly id and quantity",
        )?;
        let bid = u32_value(&pair[0])?;
        let count = number(&pair[1], u64::MAX)?;
        ensure(
            bid > 0 && count > 0,
            "Reward id and quantity must be positive",
        )?;
        // Native exports can contain the same item twice within one track.
        add_items(&mut items, &BTreeMap::from([(bid, count)]))?;
    }
    Ok(items)
}

fn thresholds(value: &Value, maximum_id: u32) -> Result<Thresholds> {
    let rows = object(value)?;
    ensure(!rows.is_empty(), "Configured reward thresholds are missing")?;
    rows.iter()
        .map(|(name, value)| {
            let ident = key(name, maximum_id)?;
            let need = u32_value(value)?;
            ensure(need > 0, "Reward threshold must be positive")?;
            Ok((ident, need))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) claim: bool,
    pub(crate) meme_only: bool,
    pub(crate) unlock_profitable: bool,
    pub(crate) allow_meme_resources: bool,
    pub(crate) max_unlock_cost: u32,
    pub(crate) dry_run: bool,
    pub(crate) max_claim: u32,
}

impl Options {
    pub(crate) fn parse(raw: Option<&Value>) -> Result<Self> {
        let empty = Map::new();
        let row = match raw {
            Some(value) => object(value)?,
            None => &empty,
        };
        ensure(
            row.keys().all(|name| {
                matches!(
                    name.as_str(),
                    "claim"
                        | "meme_only"
                        | "unlock_profitable"
                        | "allow_meme_resources"
                        | "max_unlock_cost"
                        | "dry_run"
                        | "max_claim"
                )
            }),
            "Unknown battlepass option",
        )?;
        let boolean = |name: &str, default: bool| -> Result<bool> {
            match row.get(name) {
                None => Ok(default),
                Some(value) => value
                    .as_bool()
                    .ok_or_else(|| "Battlepass switches must be booleans".into()),
            }
        };
        let limit = |name: &str, default: u32, maximum: u64| -> Result<u32> {
            row.get(name).map_or(Ok(default), |value| {
                number(value, maximum).map(|value| value as u32)
            })
        };
        Ok(Self {
            claim: boolean("claim", true)?,
            meme_only: boolean("meme_only", false)?,
            unlock_profitable: boolean("unlock_profitable", false)?,
            allow_meme_resources: boolean("allow_meme_resources", false)?,
            max_unlock_cost: limit("max_unlock_cost", 200, 10000)?,
            dry_run: boolean("dry_run", false)?,
            max_claim: limit("max_claim", 50, 50)?,
        })
    }

    pub(crate) fn queries(&self) -> &'static [u16] {
        if self.meme_only {
            MEME_ONLY
        } else {
            QUERIES
        }
    }

    pub(crate) fn preview(&self) -> bool {
        self.dry_run || !self.claim || self.max_claim == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RewardRule {
    need: u32,
    junior: Items,
    senior: Items,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PassRules {
    cost: u32,
    rewards: BTreeMap<u32, RewardRule>,
}

fn pass_rules(value: &Value) -> Result<PassRules> {
    shape(value, &["cost", "rewards"])?;
    let price = array(&value["cost"])?;
    ensure(
        price.len() == 2 && number(&price[0], u32::MAX.into())? == 3,
        "Only an explicit configured diamond junior price is supported",
    )?;
    let cost = number(&price[1], 10000)? as u32;
    ensure(cost > 0, "Missing or zero junior price cannot become free")?;
    let rows = object(&value["rewards"])?;
    ensure(!rows.is_empty(), "Managed pass rewards are missing")?;
    let mut rewards = BTreeMap::new();
    for (name, row) in rows {
        shape(row, &["need", "items", "seniorItems"])?;
        let ident = key(name, u32::MAX)?;
        let need = u32_value(&row["need"])?;
        ensure(need > 0, "Managed pass threshold must be positive")?;
        rewards.insert(
            ident,
            RewardRule {
                need,
                junior: item_list(&row["items"])?,
                senior: item_list(&row["seniorItems"])?,
            },
        );
    }
    Ok(PassRules { cost, rewards })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    elite: BTreeMap<u32, Thresholds>,
    fruit: Thresholds,
    prayer: BTreeMap<u32, Thresholds>,
    holiday: BTreeMap<u32, PassRules>,
    meme: PassRules,
    asset_fields: BTreeMap<u32, String>,
}

impl Rules {
    pub(crate) fn parse(raw: &Value) -> Result<Self> {
        let native: Value =
            serde_json::from_str(include_str!("../../../data/activity-native-config.json"))
                .map_err(|_| "Bundled native activity configuration is invalid")?;
        Self::parse_with_native(raw, &native)
    }

    fn parse_with_native(raw: &Value, native: &Value) -> Result<Self> {
        object(raw)?;
        ensure(
            number(&raw["schema"], 1)? == 1,
            "Unsupported battlepass rules schema",
        )?;
        let sources = object(&raw["sourceHashes"])?;
        ensure(
            sources.len() == SOURCE_HASHES.len()
                && SOURCE_HASHES.iter().all(|(name, digest)| {
                    sources.get(*name).and_then(Value::as_str) == Some(*digest)
                }),
            "Battlepass export source identity changed",
        )?;
        let grouped = |value: &Value| -> Result<BTreeMap<u32, Thresholds>> {
            let groups = object(value)?;
            ensure(
                !groups.is_empty(),
                "Battlepass threshold groups are missing",
            )?;
            groups
                .iter()
                .map(|(name, rows)| {
                    Ok((
                        key(name, u16::MAX.into())?,
                        thresholds(rows, u16::MAX.into())?,
                    ))
                })
                .collect()
        };
        let elite = grouped(&raw["elite"])?;
        let prayer = grouped(&raw["prayer"])?;
        let fruit = thresholds(&raw["fruit"], u16::MAX.into())?;
        let unlocks = &raw["diamondUnlocks"];
        shape(unlocks, &["holiday", "meme", "assetFields"])?;
        let holiday: BTreeMap<u32, PassRules> = object(&unlocks["holiday"])?
            .iter()
            .map(|(name, row)| Ok((key(name, u32::MAX)?, pass_rules(row)?)))
            .collect::<Result<_>>()?;
        ensure(
            !holiday.is_empty(),
            "Holiday prices and rewards are missing",
        )?;
        let meme = pass_rules(&unlocks["meme"])?;
        ensure(
            meme.rewards
                .iter()
                .map(|(&id, row)| (id, row.need))
                .collect::<Thresholds>()
                == fruit,
            "Meme thresholds differ between the two original rule sections",
        )?;
        let asset_fields = object(&unlocks["assetFields"])?
            .iter()
            .map(|(name, value)| {
                let field = value
                    .as_str()
                    .filter(|field| !field.is_empty())
                    .ok_or("Invalid asset field mapping")?;
                Ok((key(name, u32::MAX)?, field.to_owned()))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        ensure(
            asset_fields.get(&3).map(String::as_str) == Some("gold")
                && asset_fields.get(&4).map(String::as_str) == Some("red_gold"),
            "The native gold/red_gold identity is missing",
        )?;
        let rules = Self {
            elite,
            fruit,
            prayer,
            holiday,
            meme,
            asset_fields,
        };
        rules.check_holiday_native(native)?;
        Ok(rules)
    }

    fn check_holiday_native(&self, native: &Value) -> Result<()> {
        let groups = object(&native["battlePass"])?;
        ensure(
            groups.len() == self.holiday.len(),
            "Holiday native group inventory differs",
        )?;
        for (name, group) in groups {
            let ident = key(name, u32::MAX)?;
            let configured = self
                .holiday
                .get(&ident)
                .ok_or("Unknown native holiday group")?;
            ensure(
                u32_value(&group["groupId"])? == ident,
                "Native holiday group identity mismatch",
            )?;
            let price = array(&group["juniorUnlock"])?;
            ensure(
                price.len() == 2
                    && number(&price[0], u32::MAX.into())? == 3
                    && number(&price[1], 10000)? == u64::from(configured.cost),
                "Holiday native junior price differs",
            )?;
            let mut observed = Thresholds::new();
            for tier in array(&group["rows"])? {
                let id = u32_value(&tier["reward_id"])?;
                let need = u32_value(&tier["activity"])?;
                ensure(
                    u32_value(&tier["group_id"])? == ident
                        && id > 0
                        && need > 0
                        && observed.insert(id, need).is_none(),
                    "Unknown or duplicate native holiday reward",
                )?;
            }
            ensure(
                observed
                    == configured
                        .rewards
                        .iter()
                        .map(|(&id, row)| (id, row.need))
                        .collect(),
                "Holiday native reward thresholds differ",
            )?;
        }
        Ok(())
    }

    fn managed(&self, query: u16, group: u32) -> Result<&PassRules> {
        match query {
            29331 => self
                .holiday
                .get(&group)
                .ok_or_else(|| "Unknown holiday pass group".into()),
            29620 if group == 0 => Ok(&self.meme),
            _ => Err("Not a managed pass identity".into()),
        }
    }

    #[cfg(test)]
    pub(crate) fn asset_field(&self, bid: u32) -> Option<&str> {
        self.asset_fields.get(&bid).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct State {
    query: u16,
    value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ClaimIdentity {
    pub(crate) query: u16,
    pub(crate) command: u16,
    pub(crate) group: u32,
    pub(crate) reward_id: u32,
    pub(crate) prayer_count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    before: State,
    observed_at: u64,
    command: u16,
    values: Value,
    identity: ClaimIdentity,
}

impl Target {
    pub(crate) fn command(&self) -> u16 {
        self.command
    }
    pub(crate) fn values(&self) -> &Value {
        &self.values
    }
    pub(crate) fn identity(&self) -> &ClaimIdentity {
        &self.identity
    }
}

impl State {
    pub(crate) fn parse(query: u16, mut value: Value, rules: &Rules) -> Result<Self> {
        match query {
            24952 => {
                shape(
                    &value,
                    &[
                        "period",
                        "cur_day",
                        "end_time",
                        "lev",
                        "rmb_status",
                        "win_count",
                        "list",
                    ],
                )?;
                let period = number(&value["period"], u16::MAX.into())? as u32;
                for field in ["cur_day", "end_time", "lev", "win_count"] {
                    u32_value(&value[field])?;
                }
                let owned = flag(&value["rmb_status"])?;
                let rows = array(&value["list"])?;
                if period == 0 && u32_value(&value["lev"])? == 0 && rows.is_empty() {
                    return Ok(Self { query, value });
                }
                let tiers = rules
                    .elite
                    .get(&period)
                    .ok_or("Unknown elite pass period")?;
                ensure(
                    u32_value(&value["lev"])?
                        <= *tiers.keys().next_back().ok_or("Missing elite tiers")?,
                    "Elite pass level exceeds its configured tier inventory",
                )?;
                let mut found = BTreeMap::new();
                for row in rows {
                    shape(row, &["id", "award_status", "rmb_award_status"])?;
                    let id = u32_value(&row["id"])?;
                    flag(&row["award_status"])?;
                    let paid = flag(&row["rmb_award_status"])?;
                    ensure(
                        tiers.contains_key(&id)
                            && found.insert(id, row.clone()).is_none()
                            && (owned == 1 || paid == 0),
                        "Unknown, duplicate or locked elite reward track",
                    )?;
                }
                value["list"] = Value::Array(
                    tiers
                        .keys()
                        .map(|id| {
                            found.remove(id).unwrap_or_else(
                                || json!({"id":id,"award_status":0,"rmb_award_status":0}),
                            )
                        })
                        .collect(),
                );
            }
            29331 | 29620 => {
                let mut fields = vec![
                    "end_time",
                    "activity",
                    "junior_status",
                    "senior_status",
                    "reward_list",
                ];
                if query == 29331 {
                    fields.push("group_id");
                }
                shape(&value, &fields)?;
                u32_value(&value["end_time"])?;
                u32_value(&value["activity"])?;
                let junior = flag(&value["junior_status"])?;
                let senior = flag(&value["senior_status"])?;
                let group = if query == 29331 {
                    u32_value(&value["group_id"])?
                } else {
                    0
                };
                let rows = array(&value["reward_list"])?;
                if query == 29331 && group == 0 && rows.is_empty() {
                    return Ok(Self { query, value });
                }
                let config = rules.managed(query, group)?;
                let mut found = BTreeMap::new();
                for row in rows {
                    shape(row, &["reward_id", "status1", "status2"])?;
                    let id = u32_value(&row["reward_id"])?;
                    let first = flag(&row["status1"])?;
                    let second = flag(&row["status2"])?;
                    ensure(
                        config.rewards.contains_key(&id)
                            && found.insert(id, row.clone()).is_none()
                            && (junior == 1 || first == 0)
                            && (senior == 1 || second == 0),
                        "Unknown, duplicate or locked managed reward track",
                    )?;
                }
                value["reward_list"] = Value::Array(
                    config
                        .rewards
                        .keys()
                        .map(|id| {
                            found
                                .remove(id)
                                .unwrap_or_else(|| json!({"reward_id":id,"status1":0,"status2":0}))
                        })
                        .collect(),
                );
            }
            25219 => {
                shape(&value, &["recruit_list"])?;
                let mut groups = BTreeMap::new();
                for raw in array(&value["recruit_list"])? {
                    shape(
                        raw,
                        &[
                            "group_id",
                            "free_times",
                            "reset_time",
                            "baodi_count",
                            "lucky_holy_eqm",
                            "all_award_count",
                            "do_awards",
                            "day_count",
                            "is_open",
                        ],
                    )?;
                    let group = number(&raw["group_id"], u16::MAX.into())? as u32;
                    let config = rules
                        .prayer
                        .get(&group)
                        .ok_or("Unknown prayer reward group")?;
                    number(&raw["free_times"], u8::MAX.into())?;
                    flag(&raw["is_open"])?;
                    for field in ["reset_time", "baodi_count", "all_award_count", "day_count"] {
                        u32_value(&raw[field])?;
                    }
                    let mut positions = BTreeSet::new();
                    for lucky in array(&raw["lucky_holy_eqm"])? {
                        shape(lucky, &["pos", "lucky_holy_eqm"])?;
                        let position = number(&lucky["pos"], u8::MAX.into())?;
                        u32_value(&lucky["lucky_holy_eqm"])?;
                        ensure(positions.insert(position), "Duplicate prayer wish position")?;
                    }
                    let mut claimed = BTreeSet::new();
                    for award in array(&raw["do_awards"])? {
                        shape(award, &["award_id"])?;
                        let id = u32_value(&award["award_id"])?;
                        ensure(
                            config.contains_key(&id) && claimed.insert(id),
                            "Unknown or duplicate prayer award",
                        )?;
                    }
                    let mut normalized = raw.clone();
                    normalized["do_awards"] = Value::Array(
                        claimed
                            .into_iter()
                            .map(|id| json!({"award_id":id}))
                            .collect(),
                    );
                    ensure(
                        groups.insert(group, normalized).is_none(),
                        "Duplicate prayer group",
                    )?;
                }
                value["recruit_list"] = Value::Array(groups.into_values().collect());
            }
            _ => return Err("Not a battlepass/prayer state query".into()),
        }
        Ok(Self { query, value })
    }

    pub(crate) fn query(&self) -> u16 {
        self.query
    }
    pub(crate) fn value(&self) -> &Value {
        &self.value
    }

    fn group(&self) -> Result<u32> {
        if self.query == 29331 {
            u32_value(&self.value["group_id"])
        } else {
            Ok(0)
        }
    }

    fn target(
        &self,
        command: u16,
        values: Value,
        group: u32,
        reward_id: u32,
        prayer_count: Option<u32>,
        now: u64,
    ) -> Target {
        Target {
            before: self.clone(),
            observed_at: now,
            command,
            values,
            identity: ClaimIdentity {
                query: self.query,
                command,
                group,
                reward_id,
                prayer_count,
            },
        }
    }

    pub(crate) fn ready(&self, rules: &Rules, now: u64) -> Result<Vec<Target>> {
        let mut result = Vec::new();
        match self.query {
            24952 => {
                if u64::from(u32_value(&self.value["end_time"])?) <= now {
                    return Ok(result);
                }
                let level = u32_value(&self.value["lev"])?;
                let paid = flag(&self.value["rmb_status"])? == 1;
                for row in array(&self.value["list"])? {
                    if u32_value(&row["id"])? <= level
                        && (row["award_status"] == 0 || paid && row["rmb_award_status"] == 0)
                    {
                        result.push(self.target(24953, json!({"id":0}), 0, 0, None, now));
                        break;
                    }
                }
            }
            29331 | 29620 => {
                let remaining = u32_value(&self.value["end_time"])?;
                let group = self.group()?;
                if remaining == 0 || self.query == 29331 && group == 0 {
                    return Ok(result);
                }
                now.checked_add(u64::from(remaining))
                    .ok_or("Pass deadline overflow")?;
                let config = rules.managed(self.query, group)?;
                let activity = u32_value(&self.value["activity"])?;
                for row in array(&self.value["reward_list"])? {
                    let id = u32_value(&row["reward_id"])?;
                    let tier = config
                        .rewards
                        .get(&id)
                        .ok_or("Reward rules changed after state normalization")?;
                    if tier.need <= activity
                        && (self.value["junior_status"] == 1 && row["status1"] == 0
                            || self.value["senior_status"] == 1 && row["status2"] == 0)
                    {
                        let values = if self.query == 29331 {
                            json!({"group_id":group,"reward_id":id})
                        } else {
                            json!({"reward_id":id})
                        };
                        result.push(self.target(
                            if self.query == 29331 { 29333 } else { 29622 },
                            values,
                            group,
                            id,
                            None,
                            now,
                        ));
                    }
                }
            }
            25219 => {
                for row in array(&self.value["recruit_list"])? {
                    if row["is_open"] != 1 {
                        continue;
                    }
                    let group = u32_value(&row["group_id"])?;
                    let count = u32_value(&row["all_award_count"])?;
                    let claimed: BTreeSet<u32> = array(&row["do_awards"])?
                        .iter()
                        .map(|award| u32_value(&award["award_id"]))
                        .collect::<Result<_>>()?;
                    let config = rules
                        .prayer
                        .get(&group)
                        .ok_or("Prayer rules changed after normalization")?;
                    for (&id, &need) in config {
                        if need <= count && !claimed.contains(&id) {
                            result.push(self.target(
                                25231,
                                json!({"group_id":group,"id":id}),
                                group,
                                id,
                                Some(count),
                                now,
                            ));
                        }
                    }
                }
            }
            _ => return Err("Not a parsed battlepass state".into()),
        }
        Ok(result)
    }

    pub(crate) fn expected_after(&self, target: &Target, rules: &Rules) -> Result<Self> {
        ensure(
            target.before == *self,
            "Target is not bound to this complete before-state",
        )?;
        let mut value = self.value.clone();
        if matches!(target.command, 29332 | 29621) {
            ensure(
                matches!(self.query, 29331 | 29620)
                    && target.command == (if self.query == 29331 { 29332 } else { 29621 })
                    && self.value["junior_status"] == 0
                    && u32_value(&self.value["end_time"])? > 0
                    && (self.query != 29331 || self.group()? > 0),
                "Invalid junior activation transition",
            )?;
            value["junior_status"] = json!(1);
        } else {
            ensure(
                self.ready(rules, target.observed_at)?.contains(target),
                "Claim target is not currently earned and unclaimed",
            )?;
            match target.command {
                24953 => {
                    let level = u32_value(&value["lev"])?;
                    let paid = value["rmb_status"] == 1;
                    for row in value["list"]
                        .as_array_mut()
                        .ok_or("Missing normalized elite list")?
                    {
                        if u32_value(&row["id"])? <= level {
                            row["award_status"] = json!(1);
                            if paid {
                                row["rmb_award_status"] = json!(1);
                            }
                        }
                    }
                }
                29333 | 29622 => {
                    let junior = value["junior_status"] == 1;
                    let senior = value["senior_status"] == 1;
                    let row = value["reward_list"]
                        .as_array_mut()
                        .ok_or("Missing normalized pass list")?
                        .iter_mut()
                        .find(|row| row["reward_id"] == target.identity.reward_id)
                        .ok_or("Managed target tier disappeared")?;
                    if junior {
                        row["status1"] = json!(1);
                    }
                    if senior {
                        row["status2"] = json!(1);
                    }
                }
                25231 => {
                    let row = value["recruit_list"]
                        .as_array_mut()
                        .ok_or("Missing prayer groups")?
                        .iter_mut()
                        .find(|row| row["group_id"] == target.identity.group)
                        .ok_or("Prayer target group disappeared")?;
                    let config = rules
                        .prayer
                        .get(&target.identity.group)
                        .ok_or("Prayer group rules disappeared")?;
                    let mut claimed: BTreeSet<u32> = array(&row["do_awards"])?
                        .iter()
                        .map(|award| u32_value(&award["award_id"]))
                        .collect::<Result<_>>()?;
                    claimed.insert(target.identity.reward_id);
                    let count = u32_value(&row["all_award_count"])?;
                    let cycle = *config.values().max().ok_or("Prayer cycle is missing")?;
                    if claimed == config.keys().copied().collect() && count >= cycle {
                        row["all_award_count"] =
                            json!(count.checked_sub(cycle).ok_or("Prayer cycle underflow")?);
                        claimed.clear();
                    }
                    row["do_awards"] = Value::Array(
                        claimed
                            .into_iter()
                            .map(|id| json!({"award_id":id}))
                            .collect(),
                    );
                }
                _ => return Err("Not an earned claim transition".into()),
            }
        }
        Self::parse(self.query, value, rules)
    }

    pub(crate) fn confirm_after(
        &self,
        target: &Target,
        after: &Self,
        rules: &Rules,
        elapsed: u64,
    ) -> Result<bool> {
        let mut expected = self.expected_after(target, rules)?;
        target
            .observed_at
            .checked_add(elapsed)
            .ok_or("Observation time overflow")?;
        if matches!(self.query, 29331 | 29620) {
            let before_time = u32_value(&self.value["end_time"])?;
            let after_time = u32_value(&after.value["end_time"])?;
            let window = elapsed
                .checked_add(3)
                .ok_or("Observation interval overflow")?;
            if after_time == 0
                || after_time > before_time
                || u64::from(before_time - after_time) > window
            {
                return Ok(false);
            }
            expected.value["end_time"] = json!(after_time);
        }
        Ok(*after == expected && after != self)
    }

    pub(crate) fn claimed_tracks(&self) -> Result<ClaimedTracks> {
        ensure(
            matches!(self.query, 29331 | 29620),
            "Only managed passes have junior/senior track receipts",
        )?;
        let mut tracks = ClaimedTracks {
            junior: Vec::new(),
            senior: Vec::new(),
        };
        for row in array(&self.value["reward_list"])? {
            let id = u32_value(&row["reward_id"])?;
            if row["status1"] == 1 {
                tracks.junior.push(id);
            }
            if row["status2"] == 1 {
                tracks.senior.push(id);
            }
        }
        Ok(tracks)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClaimedTracks {
    pub(crate) junior: Vec<u32>,
    pub(crate) senior: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Policy {
    ImmediateDiamondReturn,
    UserAuthorizedMemeResources,
    AlreadyOwnedJunior,
    AlreadyOwnedTracks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrackRequirement {
    pub(crate) reward_id: u32,
    pub(crate) junior: bool,
    pub(crate) senior: bool,
    pub(crate) items: Items,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManagedPlan {
    pub(crate) query: u16,
    pub(crate) group: u32,
    pub(crate) cost: u32,
    pub(crate) reward_ids: Vec<u32>,
    pub(crate) items: Items,
    pub(crate) diamond_return: u64,
    pub(crate) policy: Policy,
    pub(crate) tracks: Vec<TrackRequirement>,
    pub(crate) activation: Option<Target>,
}

#[cfg(test)]
impl ManagedPlan {
    pub(crate) fn can_afford(&self, gold: u64, red_gold: u64) -> Result<bool> {
        Ok(gold
            .checked_add(red_gold)
            .ok_or("Combined diamond balance overflow")?
            >= u64::from(self.cost))
    }
}

fn managed_plan(
    state: &State,
    rules: &Rules,
    ids: Vec<u32>,
    purchasing: bool,
    policy: Policy,
    now: u64,
) -> Result<ManagedPlan> {
    let group = state.group()?;
    let config = rules.managed(state.query, group)?;
    let mut items = Items::new();
    let mut tracks = Vec::new();
    for &id in &ids {
        let row = array(&state.value["reward_list"])?
            .iter()
            .find(|row| row["reward_id"] == id)
            .ok_or("Planned reward is absent from normalized pass state")?;
        let tier = config
            .rewards
            .get(&id)
            .ok_or("Planned reward configuration is unknown")?;
        let junior = (purchasing || state.value["junior_status"] == 1) && row["status1"] == 0;
        let senior = state.value["senior_status"] == 1 && row["status2"] == 0;
        ensure(
            junior || senior,
            "A planned reward must contain a missing owned track",
        )?;
        let mut delivered = Items::new();
        if junior {
            add_items(&mut delivered, &tier.junior)?;
        }
        if senior {
            add_items(&mut delivered, &tier.senior)?;
        }
        add_items(&mut items, &delivered)?;
        tracks.push(TrackRequirement {
            reward_id: id,
            junior,
            senior,
            items: delivered,
        });
    }
    let activation = if purchasing {
        Some(state.target(
            if state.query == 29331 { 29332 } else { 29621 },
            if state.query == 29331 {
                json!({"group_id":group})
            } else {
                json!({})
            },
            group,
            0,
            None,
            now,
        ))
    } else {
        None
    };
    Ok(ManagedPlan {
        query: state.query,
        group,
        cost: if purchasing { config.cost } else { 0 },
        reward_ids: ids,
        diamond_return: items.get(&3).copied().unwrap_or(0),
        items,
        policy,
        tracks,
        activation,
    })
}

fn remaining_limit(options: &Options, remaining: u32) -> Result<()> {
    ensure(
        remaining <= options.max_claim && remaining <= 50,
        "Remaining claims exceed the saved run limit",
    )
}

pub(crate) fn plan_unlock(
    state: &State,
    rules: &Rules,
    options: &Options,
    remaining: u32,
    now: u64,
) -> Result<Option<ManagedPlan>> {
    remaining_limit(options, remaining)?;
    ensure(
        matches!(state.query, 29331 | 29620),
        "Only managed junior passes can be activated",
    )?;
    if !options.unlock_profitable
        || options.max_unlock_cost == 0
        || remaining == 0
        || state.value["junior_status"] != 0
        || u32_value(&state.value["end_time"])? == 0
        || state.query == 29331 && state.group()? == 0
    {
        return Ok(None);
    }
    now.checked_add(u64::from(u32_value(&state.value["end_time"])?))
        .ok_or("Pass deadline overflow")?;
    let config = rules.managed(state.query, state.group()?)?;
    let activity = u32_value(&state.value["activity"])?;
    let ids: Vec<u32> = config
        .rewards
        .iter()
        .filter(|(_, row)| row.need <= activity)
        .map(|(&id, _)| id)
        .collect();
    if ids.is_empty() || ids.len() > remaining as usize || config.cost > options.max_unlock_cost {
        return Ok(None);
    }
    let mut junior_items = Items::new();
    for id in &ids {
        add_items(&mut junior_items, &config.rewards[id].junior)?;
    }
    let refund = junior_items.get(&3).copied().unwrap_or(0);
    let cost = u64::from(config.cost);
    let policy = if refund >= cost && (refund > cost || junior_items.keys().any(|&bid| bid != 3)) {
        Policy::ImmediateDiamondReturn
    } else if state.query == 29620 && options.allow_meme_resources && !junior_items.is_empty() {
        Policy::UserAuthorizedMemeResources
    } else {
        return Ok(None);
    };
    managed_plan(state, rules, ids, true, policy, now).map(Some)
}

pub(crate) fn plan_claim(
    state: &State,
    rules: &Rules,
    options: &Options,
    remaining: u32,
    now: u64,
) -> Result<Option<ManagedPlan>> {
    remaining_limit(options, remaining)?;
    ensure(
        matches!(state.query, 29331 | 29620),
        "Only managed passes use resource claim plans",
    )?;
    let ids: Vec<u32> = state
        .ready(rules, now)?
        .into_iter()
        .take(remaining as usize)
        .map(|target| target.identity.reward_id)
        .collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let policy = if state.value["senior_status"] == 0 {
        Policy::AlreadyOwnedJunior
    } else {
        Policy::AlreadyOwnedTracks
    };
    managed_plan(state, rules, ids, false, policy, now).map(Some)
}

pub(crate) fn confirmed_ack(command: u16, raw: &Value) -> Result<()> {
    ensure(
        matches!(command, 24953 | 29332 | 29333 | 29621 | 29622 | 25231),
        "Not an allowed pass-domain mutation reply",
    )?;
    shape(raw, &["flag", "msg"])?;
    ensure(
        number(&raw["flag"], u8::MAX.into())? == 1 && raw["msg"].as_str().is_some(),
        "Pass mutation was rejected or its reply is malformed",
    )
}

#[cfg(test)]
#[path = "battlepass_tests.rs"]
mod tests;

// Exact Python caretaker overlay; original unknown fields remain original data.
impl Options{
    pub(crate) fn complete_daily_row(saved:Option<&Value>)->Result<Value>{
        let mut row=match saved{None=>Map::new(),Some(value)=>object(value)?.clone()};
        let cap=row.get("max_claim").map_or(Ok(20),|value|number(value,50).map(|n|n as u32))?.min(20);
        row.insert("max_claim".into(),json!(cap));
        for(name,default)in[("claim",true),("dry_run",false),("unlock_profitable",true),("allow_meme_resources",true)]{row.entry(name.to_owned()).or_insert(json!(default));}
        row.entry("max_unlock_cost".to_owned()).or_insert(json!(200));
        let derived=Value::Object(row);Self::complete_known(&derived)?;Ok(derived)
    }
    /// Python reads known switches from an original settings object and leaves
    /// extension metadata untouched. Canonical typed options still use parse.
    pub(crate) fn original_known(saved:Option<&Value>)->Result<Self>{
        match saved{None=>Self::parse(None),Some(row)=>Self::complete_known(row)}
    }
    fn complete_known(effective:&Value)->Result<Self>{
        let row=object(effective)?;let projected:Map<String,Value>=row.iter().filter(|(name,_)|matches!(name.as_str(),"claim"|"meme_only"|"unlock_profitable"|"allow_meme_resources"|"max_unlock_cost"|"dry_run"|"max_claim")).map(|(name,value)|(name.clone(),value.clone())).collect();Self::parse(Some(&Value::Object(projected)))
    }
    pub(crate) fn complete_daily(saved:Option<&Value>)->Result<Self>{Self::complete_known(&Self::complete_daily_row(saved)?) }
    pub(crate) fn replay_original_settings(saved:&Value)->Result<Self>{
        let row=if saved["row"].is_null(){None}else{Some(&saved["row"])};
        match saved.get("executionProfile"){
            None=>Self::original_known(row),
            Some(recipe)if recipe==&json!({"schema":1,"task":"battlepass","mode":"DAILY_V8"})=>Self::complete_daily(row),
            _=>Err("Original battlepass execution recipe changed".into()),
        }
    }
}

#[cfg(test)]
#[path="battlepass_v8_options_tests.rs"]
mod complete_v8_options_tests;
