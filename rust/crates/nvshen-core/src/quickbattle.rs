//! Native quick battle: free, owned voucher, then the first ordinary 50-diamond tier.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const VOUCHER: u32 = 10004;
pub(crate) const PAID_COST: u32 = 50;
pub(crate) const CONTRACT: &str = "native-quickbattle-ordinary-50-v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub(crate) times: u8,
    pub(crate) stop_on_empty: bool,
    pub(crate) buy_50: bool,
    pub(crate) dry: bool,
}
impl Options {
    pub(crate) fn parse(value: Option<&Value>) -> Result<Self, String> {
        let empty = serde_json::Map::new();
        let row = value
            .map(|value| {
                value
                    .as_object()
                    .ok_or("Original quick-battle options are invalid")
            })
            .transpose()?
            .unwrap_or(&empty);
        let boolean = |key, default| {
            row.get(key).map_or(Ok(default), |value| {
                value
                    .as_bool()
                    .ok_or("Quick-battle switches require explicit booleans")
            })
        };
        let times = row
            .get("times")
            .map_or(Some(5), Value::as_u64)
            .filter(|value| *value <= 11)
            .ok_or("Quick-battle times must be an integer from 0 to 11")? as u8;
        Ok(Self {
            times,
            stop_on_empty: boolean("stop_on_empty", true)?,
            buy_50: boolean("buy_50", true)?,
            dry: boolean("dry_run", false)?,
        })
    }

    pub(crate) fn writes(&self) -> bool {
        self.times > 0 && !self.dry
    }

    pub(crate) fn next(
        &self,
        state: &State,
        vouchers: &Vouchers,
        confirmed: usize,
    ) -> Result<Next, String> {
        state.validate()?;
        vouchers.validate()?;
        if self.times > 11 || confirmed > 12 {
            return Err("Quick-battle run exceeded its original bound".into());
        }
        if self.times == 0 {
            return Ok(Next::Limit);
        }
        let route = if state.fast_combat_free_num > 0 {
            Some(Mode::Free)
        } else if vouchers.total()? > 0 {
            Some(Mode::Voucher)
        } else if self.buy_50 && state.fast_combat_num == 0 && state.fast_combat_max > 0 {
            Some(Mode::Paid50)
        } else {
            None
        };
        // Preserve the original extra eligible 50-diamond use at a positive times limit.
        if confirmed >= usize::from(self.times) && route != Some(Mode::Paid50) {
            return Ok(Next::Limit);
        }
        Ok(route.map_or(Next::Exhausted, Next::Use))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Mode {
    Free,
    Voucher,
    Paid50,
}
impl Mode {
    pub(crate) fn cost(self) -> u32 {
        if self == Self::Paid50 {
            PAID_COST
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Use(Mode),
    Limit,
    Exhausted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    pub(crate) fast_combat_num: u8,
    pub(crate) fast_combat_max: u8,
    pub(crate) auto_num: u8,
    pub(crate) auto_num_max: u8,
    pub(crate) is_auto_combat: u8,
    pub(crate) fast_combat_add_time: u16,
    pub(crate) fast_combat_w_num: u8,
    pub(crate) fast_combat_p_num: u8,
    pub(crate) fast_combat_free_num: u8,
    pub(crate) is_holiday: u8,
}
impl State {
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        let state: Self =
            serde_json::from_value(value).map_err(|_| "Native quick-battle state is incomplete")?;
        state.validate()?;
        Ok(state)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.is_auto_combat > 1
            || self.is_holiday > 1
            || self.fast_combat_num > self.fast_combat_max
            || self.auto_num > self.auto_num_max
        {
            return Err("Native quick-battle flags or used counts are invalid".into());
        }
        Ok(())
    }

    pub(crate) fn transition(
        &self,
        before: &Vouchers,
        after: &Self,
        after_vouchers: &Vouchers,
        mode: Mode,
    ) -> Result<(), String> {
        self.validate()?;
        after.validate()?;
        before.validate()?;
        after_vouchers.validate()?;
        let mut expected = self.clone();
        match mode {
            Mode::Free if self.fast_combat_free_num > 0 => {
                expected.fast_combat_free_num -= 1;
                if before != after_vouchers {
                    return Err("Free quick battle changed owned vouchers".into());
                }
            }
            Mode::Voucher if self.fast_combat_free_num == 0 && before.total()? > 0 => {
                before.consumed_one(after_vouchers)?;
            }
            Mode::Paid50
                if self.fast_combat_free_num == 0
                    && before.total()? == 0
                    && self.fast_combat_num == 0
                    && self.fast_combat_max > 0 =>
            {
                expected.fast_combat_num = 1;
                if before != after_vouchers {
                    return Err("Paid quick battle changed owned vouchers".into());
                }
            }
            _ => return Err("Quick-battle route was not eligible in the original state".into()),
        }
        if expected != *after {
            return Err("Independent quick-battle counters do not confirm the original use".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct Vouchers(BTreeMap<u32, u32>);
impl<'de> Deserialize<'de> for Vouchers {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Instances;
        impl<'de> serde::de::Visitor<'de> for Instances {
            type Value = Vouchers;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("canonical voucher instance identifiers and quantities")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let mut instances = BTreeMap::new();
                while let Some((key, quantity)) = map.next_entry::<String, u32>()? {
                    let id = key.parse::<u32>().map_err(|_| {
                        serde::de::Error::custom("Invalid voucher instance identifier")
                    })?;
                    if id == 0
                        || key != id.to_string()
                        || instances.len() >= 65535
                        || instances.insert(id, quantity).is_some()
                    {
                        return Err(serde::de::Error::custom(
                            "Duplicate, noncanonical or excessive voucher instances",
                        ));
                    }
                }
                let vouchers = Vouchers(instances);
                vouchers.validate().map_err(serde::de::Error::custom)?;
                Ok(vouchers)
            }
        }
        // Tagged receipts buffer JSON keys as strings before nested deserialization.
        deserializer.deserialize_map(Instances)
    }
}
impl Vouchers {
    pub(crate) fn from_rows<'a>(rows: impl IntoIterator<Item = &'a Value>) -> Result<Self, String> {
        let mut vouchers = BTreeMap::new();
        for row in rows {
            let id = row["id"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("Invalid native bag instance")?;
            let bid = row["base_id"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("Invalid native bag item")?;
            let quantity = row["quantity"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Invalid native bag quantity")?;
            if bid == VOUCHER && vouchers.insert(id, quantity).is_some() {
                return Err("Duplicate native quick-battle voucher instance".into());
            }
        }
        let value = Self(vouchers);
        value.validate()?;
        Ok(value)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.0.len() > 65535 || self.0.keys().any(|id| *id == 0) {
            return Err("Invalid native quick-battle voucher collection".into());
        }
        self.total().map(|_| ())
    }

    pub(crate) fn total(&self) -> Result<u64, String> {
        self.0.values().try_fold(0u64, |total, quantity| {
            total
                .checked_add(u64::from(*quantity))
                .ok_or("Voucher quantity overflow".into())
        })
    }

    fn consumed_one(&self, after: &Self) -> Result<(), String> {
        if self.total()?.checked_sub(1) != Some(after.total()?) {
            return Err("Quick battle did not consume exactly one owned voucher".into());
        }
        let mut changed = 0usize;
        for (id, quantity) in &self.0 {
            let next = after.0.get(id).copied();
            if next == Some(*quantity) {
                continue;
            }
            if quantity.checked_sub(1) == next || *quantity == 1 && next.is_none() {
                changed += 1;
            } else {
                return Err("Native quick-battle voucher instances changed unexpectedly".into());
            }
        }
        if changed != 1 || after.0.keys().any(|id| !self.0.contains_key(id)) {
            return Err(
                "Native quick-battle voucher identity is not independently confirmed".into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wallet {
    pub(crate) gold: u32,
    pub(crate) red_gold: u32,
}
impl Wallet {
    pub(crate) fn permits(&self, mode: Mode) -> Result<(), String> {
        if mode == Mode::Paid50 && (self.gold < PAID_COST || self.red_gold != 0) {
            return Err("First 50-diamond quick battle needs enough gold and zero red-gold".into());
        }
        Ok(())
    }

    pub(crate) fn confirms(&self, after: &Self, mode: Mode) -> Result<(), String> {
        self.permits(mode)?;
        if mode == Mode::Paid50 {
            if self.gold.checked_sub(PAID_COST) != Some(after.gold) || after.red_gold != 0 {
                return Err("Quick-battle 50-diamond debit is not independently confirmed".into());
            }
        } else if after.gold < self.gold || after.red_gold < self.red_gold {
            return Err("Free or owned-voucher quick battle reduced diamonds".into());
        }
        Ok(())
    }
}

pub(crate) fn scope_record(value: &Value, rid: u32, server: &str, day: i64) -> Result<(), String> {
    if value["kind"] != "native-send-scope"
        || value["rid"].as_u64() != Some(u64::from(rid))
        || value["server"].as_str() != Some(server)
        || value["serviceDay"].as_i64() != Some(day)
        || value["sessionPinned"] != true
        || value["roleSequence"].as_u64().is_none_or(|n| n == 0)
        || value["clockSequence"].as_u64().is_none_or(|n| n == 0)
        || value["roleBodySha256"]
            .as_str()
            .is_none_or(|s| !digest_valid(s))
    {
        return Err("Stored native quick-battle scope is invalid".into());
    }
    for key in ["startedServerTime", "serverTime"] {
        let time = value[key]
            .as_i64()
            .ok_or("Stored quick-battle clock is missing")?;
        if crate::spending::server_day(time).ok() != Some(day) {
            return Err("Stored quick-battle scope crossed its original server day".into());
        }
    }
    if value["serverTime"].as_i64() < value["startedServerTime"].as_i64() {
        return Err("Stored quick-battle clock regressed".into());
    }
    Ok(())
}

pub(crate) fn digest_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn fingerprint(value: &impl Serialize) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let raw = serde_json::to_vec(value).map_err(|_| "Quick-battle evidence encoding failed")?;
    if raw.len() > 1024 * 1024 {
        return Err("Quick-battle evidence exceeds its bound".into());
    }
    Ok(format!("{:x}", Sha256::digest(raw)))
}

pub(crate) fn counters(free: usize, vouchers: usize, paid: usize) -> Value {
    json!({"kind":"quick-battle","confirmed":free+vouchers+paid,
        "free":free,"items":vouchers,"paid":paid,"spent":paid*PAID_COST as usize})
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredObservation {
    pub(crate) state: State,
    pub(crate) vouchers: Vouchers,
    pub(crate) wallet: Option<Wallet>,
    pub(crate) floor: u64,
    pub(crate) state_sequence: u64,
    pub(crate) bag_sequence: u64,
    pub(crate) bag_end: u64,
    pub(crate) asset_sequence: Option<u64>,
    pub(crate) cursor: u64,
    pub(crate) inventory_epoch: u64,
    pub(crate) now: i64,
    pub(crate) scope: Value,
}
impl StoredObservation {
    pub(crate) fn validate(&self, rid: u32, server: &str, day: i64) -> Result<(), String> {
        self.state.validate()?;
        self.vouchers.validate()?;
        scope_record(&self.scope, rid, server, day)?;
        if crate::spending::server_day(self.now).ok() != Some(day)
            || self.scope["serverTime"].as_i64() != Some(self.now)
            || self.floor >= self.state_sequence
            || self.state_sequence >= self.bag_sequence
            || self.bag_sequence > self.bag_end
            || self.bag_end > self.cursor
            || self.wallet.is_some() != self.asset_sequence.is_some()
            || self
                .asset_sequence
                .is_some_and(|seq| seq <= self.bag_end || seq > self.cursor)
        {
            return Err("Stored quick-battle native observation order is invalid".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredTarget {
    pub(crate) contract: String,
    pub(crate) identity: String,
    pub(crate) run_id: String,
    pub(crate) index: u8,
    pub(crate) rid: u32,
    pub(crate) server: String,
    pub(crate) day: i64,
    pub(crate) revision: Option<String>,
    pub(crate) options: Options,
    pub(crate) mode: Mode,
    pub(crate) before: StoredObservation,
    pub(crate) origin: Value,
}
impl StoredTarget {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.contract != CONTRACT
            || !digest_valid(&self.identity)
            || self.run_id.len() != 32
            || !self
                .run_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || self.index > 11
            || self.rid == 0
            || !crate::login::directory::valid_server_id(&self.server)
            || self.revision.as_deref().is_some_and(|s| !digest_valid(s))
            || !self.options.writes()
            || !self.origin.is_object()
            || self.origin["options"]
                != serde_json::to_value(&self.options)
                    .map_err(|_| "Stored quick-battle original options are invalid")?
            || self.origin["revision"].as_str() != self.revision.as_deref()
            || !self.origin["sourceHashes"].is_object()
            || Options::parse(self.origin.get("row").filter(|value| !value.is_null()))?
                != self.options
        {
            return Err("Stored quick-battle target or original admission is invalid".into());
        }
        complete_daily_origin(&self.origin,&self.options)?;
        self.before.validate(self.rid, &self.server, self.day)?;
        if self.options.next(
            &self.before.state,
            &self.before.vouchers,
            usize::from(self.index),
        )? != Next::Use(self.mode)
        {
            return Err("Stored quick-battle target violates its saved route or limit".into());
        }
        self.before
            .wallet
            .as_ref()
            .ok_or("Quick-battle wallet baseline is missing")?
            .permits(self.mode)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredSettlement {
    pub(crate) target_sha256: String,
    pub(crate) ack_sequence: u64,
    pub(crate) wire_sequence: u64,
    pub(crate) ack: Value,
    pub(crate) after: StoredObservation,
    pub(crate) cost: crate::assets::diamond_history::quickbattle::StoredCost,
    pub(crate) reward_pushes: Vec<Value>,
}
impl StoredSettlement {
    pub(crate) fn validate(&self, target: &StoredTarget) -> Result<(), String> {
        target.validate()?;
        self.after
            .validate(target.rid, &target.server, target.day)?;
        self.cost
            .validate(target.mode)
            .map_err(|error| error.to_string())?;
        if self.target_sha256 != fingerprint(target)?
            || self.ack_sequence <= self.wire_sequence
            || self.wire_sequence < target.before.cursor
            || self.after.floor < self.ack_sequence
            || self.after.now < target.before.now
            || self.ack.as_object().is_none_or(|value| value.len() != 2)
            || self.ack["code"].as_u64() != Some(1)
            || !self.ack["msg"].is_string()
            || self.cost.before_cursor != target.before.cursor
            || self.cost.wire_cursor != self.wire_sequence
            || self.cost.ack_cursor != self.ack_sequence
            || self.cost.after_cursor != self.after.cursor
            || Some(self.cost.before_full) != target.before.asset_sequence
            || Some(self.cost.after_full) != self.after.asset_sequence
            || Some(&self.cost.before) != target.before.wallet.as_ref()
            || Some(&self.cost.after) != self.after.wallet.as_ref()
            || self.reward_pushes.len() > 1
        {
            return Err("Stored quick-battle settlement is not bound to its original send".into());
        }
        for reward in &self.reward_pushes {
            if reward["sequence"]
                .as_u64()
                .is_none_or(|seq| seq <= self.wire_sequence || seq > self.after.cursor)
                || reward["nativeReply"]["type"].as_u64() != Some(2)
                || !reward["nativeReply"]["items"].is_array()
            {
                return Err(
                    "Stored quick-battle reward push is stale or belongs to idle rewards".into(),
                );
            }
        }
        target.before.state.transition(
            &target.before.vouchers,
            &self.after.state,
            &self.after.vouchers,
            target.mode,
        )
    }
}

#[cfg(test)]
#[path = "quickbattle_tests.rs"]
mod tests;
pub(crate) fn complete_daily_origin(origin:&Value,options:&Options)->Result<(),String>{if let Some(original)=origin.get("dailyOriginal"){if !original.is_object()||original["revision"]!=origin["revision"]||original["sourceHashes"]!=origin["sourceHashes"]||serde_json::to_value(Options::parse(original.get("row").filter(|v|!v.is_null()))?).map_err(|e|e.to_string())?!=original["options"]{return Err("Original DAILY quick-battle provenance differs".into());}let mut expected=original.get("row").filter(|v|!v.is_null()).cloned().unwrap_or_else(||json!({}));let map=expected.as_object_mut().ok_or("Original DAILY quick-battle row invalid")?;map.insert("times".into(),json!(5));map.insert("max_buy_gold".into(),json!(0));map.insert("buy_50".into(),json!(false));if origin["row"]!=expected||Options::parse(Some(&expected))?!=*options{return Err("Stored DAILY quick-battle derivation differs".into());}}Ok(())}
