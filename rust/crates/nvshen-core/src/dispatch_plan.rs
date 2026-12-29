//! Pure saved dispatch planning. These values are not admissions or wire permits.
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[path = "dispatch_plan_rules.rs"]
pub(crate) mod rules;
#[path = "dispatch_catalog.rs"]
pub mod catalog;
#[path = "dispatch_plan_selection.rs"]
pub(crate) mod selection;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RoleBinding {
    identity: String,
}
impl RoleBinding {
    pub(crate) fn new(account: &str, channel: &str, rid: u32, server: &str) -> Result<Self> {
        Ok(Self {
            identity: crate::spending::identity(account, channel, rid, server)
                .map_err(|error| error.to_string())?,
        })
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
}
fn digest(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
fn hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Provenance {
    revision: String,
    archive: String,
    sources: BTreeMap<String, Option<String>>,
    role: RoleBinding,
}
impl Provenance {
    pub(crate) fn new(
        revision: String,
        archive: String,
        sources: BTreeMap<String, Option<String>>,
        role: RoleBinding,
    ) -> Result<Self> {
        if !hash(&revision)
            || !hash(&archive)
            || sources.keys().map(String::as_str).collect::<Vec<_>>()
                != ["task_params.json", "unattended_settings.json"]
            || sources.values().flatten().any(|value| !hash(value))
        {
            return Err("Dispatch source/revision provenance is incomplete".into());
        }
        Ok(Self {
            revision,
            archive,
            sources,
            role,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum Entry {
    Manual,
    Daily,
    ManualDaily,
    Maintenance,
    CompleteDailyV8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum Mode {
    Normal,
    ClaimOnly,
    Maintenance,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum Preference {
    PowerAsc,
    PowerDesc,
    StarAsc,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum PickMode {
    Default,
    Auto,
    All,
    White,
    Black,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Options {
    pub(crate) dry: bool,
    pub(crate) maximum: u32,
    pub(crate) minimum: u8,
    pub(crate) only_diamond: bool,
    pub(crate) pick: PickMode,
    pub(crate) want: BTreeSet<u32>,
    pub(crate) legacy: BTreeSet<u32>,
    pub(crate) blocked: BTreeSet<u32>,
    pub(crate) effective_want: BTreeSet<u32>,
    pub(crate) auto_refresh: bool,
    pub(crate) refresh_first: bool,
    pub(crate) refresh_maximum: u32,
    pub(crate) stop_on_coin: bool,
    pub(crate) unlimited: bool,
    pub(crate) preference: Preference,
    pub(crate) claim_first: bool,
    pub(crate) idle_headroom: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CareDispatch {
    pub(crate) enabled: bool,
    pub(crate) idle_enabled: bool,
    pub(crate) diamond_refresh: bool,
    pub(crate) unlimited: bool,
    pub(crate) interval_min: u32,
    pub(crate) cycle_gold: u32,
    pub(crate) day_gold: u32,
    pub(crate) maximum: u32,
    pub(crate) refresh_maximum: u32,
    pub(crate) idle_headroom: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SpendingPolicy {
    pub(crate) day_limit: u32,
    pub(crate) reserve: u32,
    pub(crate) categories: BTreeMap<String, u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Phases {
    pub(crate) prepare_idle: bool,
    pub(crate) claim: bool,
    pub(crate) assign: bool,
    pub(crate) refresh: bool,
    pub(crate) maintenance_idle: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Remaining {
    binding: String,
    assignments: u32,
    refreshes: u32,
    gold: Option<u32>,
}
impl Remaining {
    pub(crate) fn restrict_assignments(&self, maximum: u32) -> Self {
        Self { assignments:self.assignments.min(maximum), ..self.clone() }
    }
    pub(crate) fn assignments(&self) -> u32 {
        self.assignments
    }
    pub(crate) fn refreshes(&self) -> u32 {
        self.refreshes
    }
    pub(crate) fn gold(&self) -> Option<u32> {
        self.gold
    }
    pub(crate) fn after_confirmed(
        &self,
        assignments: u32,
        refreshes: u32,
        gold: u32,
    ) -> Result<Self> {
        Ok(Self {
            binding: self.binding.clone(),
            assignments: self
                .assignments
                .checked_sub(assignments)
                .ok_or("Dispatch confirmed assignments exceed the remaining bound")?,
            refreshes: self
                .refreshes
                .checked_sub(refreshes)
                .ok_or("Dispatch confirmed refreshes exceed the remaining bound")?,
            gold: self
                .gold
                .map(|remaining| {
                    remaining
                        .checked_sub(gold)
                        .ok_or("Dispatch confirmed spend exceeds the remaining bound")
                })
                .transpose()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    provenance: Provenance,
    original_row: Option<Value>,
    care_document: Value,
    resolved_profile: Value,
    entry: Entry,
    mode: Mode,
    options: Options,
    care: CareDispatch,
    spending: SpendingPolicy,
    phases: Phases,
    remaining: Remaining,
    daily: Option<Value>,
    paid_refresh_allowed: bool,
    caretaker: Option<std::sync::Arc<crate::care::runtime_store::execution::Evidence>>,
    complete_daily_v8:Option<crate::daily_complete::profile::Profile>,
    manual_daily_refresh: Option<bool>,
    actchain_headroom: Option<u32>,
}
impl Plan {
    pub(crate) fn capture(
        original_row: Option<&Value>,
        care_document: &Value,
        provenance: Provenance,
        entry: Entry,
        daily: Option<&Value>,
    ) -> Result<Self> {
        if matches!(entry, Entry::ManualDaily | Entry::CompleteDailyV8) {
            return Err("Daily maintenance dispatch requires its closed recipe".into());
        }
        let empty = Map::new();
        let row = match original_row {
            None => &empty,
            Some(value) => object(value, "Invalid protected dispatch row")?,
        };
        bounded(original_row.unwrap_or(&Value::Null), 128_000)?;
        bounded(care_document, 256_000)?;
        let profile = profile(care_document, provenance.role.identity())?;
        let care = care_options(profile.get("dispatch").ok_or("Missing role dispatch profile")?)?;
        let spending = spending_options(
            profile.get("spending").ok_or("Missing role spending policy")?,
        )?;
        let dry = boolean(row, "dry_run", false)?;
        let claim_only = boolean(row, "claim_only", false)?;
        let maximum = number(row, "max_orders", 3, 0, 100)?;
        let minimum = number(row, "quality_min", 2, 0, 5)? as u8;
        let only_diamond = boolean(row, "only_diamond", true)?;
        let auto_refresh = boolean(row, "auto_refresh", false)?;
        let refresh_maximum = number(row, "refresh_max", 8, 0, 1000)?;
        let stop_on_coin = boolean(row, "stop_on_coin", true)?;
        let unlimited = boolean(row, "unlimited", false)?;
        let claim_first = boolean(row, "claim_first", true)?;
        let refresh_first = boolean(row, "refresh_first", false)?;
        let idle_headroom = number(row, "idle_headroom", 2000, 0, 100_000)?;
        if boolean(row, "auto_speedup", false)? {
            return Err("Dispatch speedup has no implemented independent confirmation".into());
        }
        let pick = match text(row, "pick_mode", "default")? {
            "default" => PickMode::Default,
            "auto" => PickMode::Auto,
            "all" => PickMode::All,
            "white" => PickMode::White,
            "black" => PickMode::Black,
            _ => return Err("Invalid dispatch pick mode".into()),
        };
        let preference = match text(row, "prefer", "power_asc")? {
            "power_asc" => Preference::PowerAsc,
            "power_desc" => Preference::PowerDesc,
            "star_asc" => Preference::StarAsc,
            _ => return Err("Invalid dispatch roster preference".into()),
        };
        let want = ids(row.get("want_ids"))?;
        let legacy = ids(row.get("task_ids"))?;
        let blocked = ids(row.get("block_ids"))?;
        let effective_want = if matches!(pick, PickMode::All | PickMode::Black)
            || !truthy(row.get("want_ids"))
        {
            legacy.clone()
        } else {
            want.clone()
        };
        if pick == PickMode::White && effective_want.is_empty() {
            return Err("An empty dispatch whitelist cannot broaden selection".into());
        }
        let maintenance = row
            .get("maintenance")
            .map(|value| value.as_bool().filter(|value| *value).ok_or("Invalid maintenance flag"))
            .transpose()?
            .unwrap_or(false);
        if maintenance != (entry == Entry::Maintenance) || maintenance && claim_only {
            return Err("Dispatch maintenance requires its distinct complete entry".into());
        }
        let saved_gold = optional_number(row, "gold_budget", 0, 100_000)?;
        let raw_diamond = row
            .get("diamond_refresh")
            .map(|value| value.as_bool().ok_or("Invalid maintenance diamond permission"))
            .transpose()?;
        let options = Options {
            dry,
            maximum,
            minimum,
            only_diamond,
            pick,
            want,
            legacy,
            blocked,
            effective_want,
            auto_refresh,
            refresh_first,
            refresh_maximum,
            stop_on_coin,
            unlimited,
            preference,
            claim_first,
            idle_headroom,
        };
        let mode = if maintenance {
            Mode::Maintenance
        } else if claim_only {
            Mode::ClaimOnly
        } else {
            Mode::Normal
        };
        let mut assignments = maximum;
        let mut refreshes = refresh_maximum;
        let mut gold = None;
        let mut paid_refresh_allowed = !stop_on_coin;
        let mut phases = Phases {
            prepare_idle: maximum > 0,
            claim: maximum > 0 && claim_first,
            assign: maximum > 0,
            refresh: maximum > 0 && (auto_refresh || refresh_first) && refreshes > 0,
            maintenance_idle: false,
        };
        if entry == Entry::Daily && mode == Mode::Normal {
            let daily = daily.ok_or("Dispatch daily progress is missing")?;
            let daily = object(daily, "Invalid dispatch daily progress")?;
            let finish = required_number(daily, "finish", 0, 2)?;
            let counters = daily
                .get("progress")
                .and_then(Value::as_array)
                .filter(|rows| rows.len() == 1)
                .ok_or("Dispatch daily counter must be present and unique")?;
            let counter = object(&counters[0], "Invalid dispatch daily counter")?;
            let before = required_number(counter, "value", 0, u32::MAX)?;
            let target = required_number(counter, "target", 1, u32::MAX)?;
            if finish == 0 {
                let deficit = target.checked_sub(before).filter(|value| *value > 0)
                    .ok_or("Dispatch daily completion is not independently established")?;
                assignments = maximum.min(deficit).min(3);
                phases.prepare_idle = assignments > 0;
                phases.assign = assignments > 0;
                phases.refresh &= assignments > 0;
            } else {
                assignments = 0;
                phases.prepare_idle = false;
                phases.assign = false;
                phases.refresh = false;
            }
        } else if entry != Entry::Daily && daily.is_some() {
            return Err("Daily progress cannot change a manual or maintenance maximum".into());
        }
        if mode == Mode::ClaimOnly {
            assignments = 0;
            refreshes = 0;
            paid_refresh_allowed = false;
            phases = Phases {
                prepare_idle: false,
                claim: true,
                assign: false,
                refresh: false,
                maintenance_idle: false,
            };
        }
        if maintenance {
            let supplied = row.get("options").ok_or("Complete maintenance options are missing")?;
            let supplied_care = care_options(supplied)?;
            if supplied != profile.get("dispatch").unwrap() || supplied_care != care {
                return Err("Maintenance options differ from this role's whole saved profile".into());
            }
            assignments = if care.enabled { care.maximum } else { 0 };
            refreshes = if care.enabled { care.refresh_maximum } else { 0 };
            gold = if row.contains_key("gold_budget") {
                saved_gold
            } else {
                Some(120)
            };
            if !care.unlimited {
                gold = Some(gold.unwrap_or(u32::MAX).min(care.cycle_gold).min(care.day_gold));
            }
            paid_refresh_allowed = raw_diamond.unwrap_or(care.diamond_refresh)
                && care.diamond_refresh;
            phases = Phases {
                prepare_idle: false,
                claim: assignments > 0,
                assign: assignments > 0,
                refresh: assignments > 0 && refreshes > 0,
                maintenance_idle: care.idle_enabled,
            };
        }
        let binding = digest(&serde_json::to_vec(&json!({
            "revision":provenance.revision,"archive":provenance.archive,
            "sources":provenance.sources,"identity":provenance.role.identity,
            "row":original_row,"care":care_document,"entry":entry,"daily":daily
        })).map_err(|_| "Dispatch plan binding could not be serialized")?);
        Ok(Self {
            provenance,
            original_row: original_row.cloned(),
            care_document: care_document.clone(),
            resolved_profile: profile.clone(),
            entry,
            mode,
            options,
            care,
            spending,
            phases,
            remaining: Remaining { binding, assignments, refreshes, gold },
            daily: daily.cloned(),
            paid_refresh_allowed,
            caretaker: None,
            complete_daily_v8:None,
            manual_daily_refresh: None,
            actchain_headroom: None,
        })
    }
    pub(crate) fn entry(&self) -> Entry { self.entry }
    pub(crate) fn mode(&self) -> Mode { self.mode }
    pub(crate) fn options(&self) -> &Options { &self.options }
    pub(crate) fn care(&self) -> &CareDispatch { &self.care }
    pub(crate) fn spending(&self) -> &SpendingPolicy { &self.spending }
    pub(crate) fn phases(&self) -> Phases { self.phases }
    pub(crate) fn remaining(&self) -> Remaining { self.remaining.clone() }
    pub(crate) fn owns_remaining(&self, remaining: &Remaining) -> bool {
        remaining.binding == self.remaining.binding
    }
    pub(crate) fn original_row(&self) -> Option<&Value> { self.original_row.as_ref() }
    pub(crate) fn resolved_profile(&self) -> &Value { &self.resolved_profile }
    pub(crate) fn paid_refresh_allowed(&self) -> bool { self.paid_refresh_allowed }
    pub(crate) fn effective_minimum(&self) -> u8 {
        if self.mode == Mode::Maintenance { 2 } else { self.options.minimum.max(2) }
    }
    pub(crate) fn effective_only_diamond(&self) -> bool {
        self.mode == Mode::Maintenance || self.options.only_diamond
    }
    pub(crate) fn effective_preference(&self) -> Preference {
        if self.mode == Mode::Maintenance { Preference::PowerAsc } else { self.options.preference }
    }
    pub(crate) fn evidence(&self) -> Value {
        let mut evidence = json!({
            "kind":"unadmitted-pure-dispatch-plan",
            "revision":self.provenance.revision,"archive":self.provenance.archive,
            "sourceHashes":self.provenance.sources,"identity":self.provenance.role.identity,
            "entry":self.entry,"mode":self.mode,"row":self.original_row,
            "careDocument":self.care_document,"resolvedProfile":self.resolved_profile,
            "options":self.options,"care":self.care,"spending":self.spending,
            "phases":self.phases,"remaining":self.remaining,"daily":self.daily,
            "paidRefreshAllowed":self.paid_refresh_allowed,"grantsAdmission":false
        });
        if let Some(profile)=&self.complete_daily_v8{evidence["completeDailyProfile"]=json!(profile);}
        if let Some(refresh)=self.manual_daily_refresh {
            evidence["manualDailyRefreshDiamonds"] = json!(refresh);
        }
        if let Some(caretaker) = &self.caretaker {
            evidence["caretakerReservation"] = json!(caretaker.as_ref());
        }
        if let Some(headroom) = self.actchain_headroom {
            evidence["actchainHangjiHeadroom"] = json!(headroom);
        }
        evidence
    }
}

fn object<'a>(value: &'a Value, error: &str) -> Result<&'a Map<String, Value>> {
    value.as_object().ok_or_else(|| error.into())
}
fn bounded(value: &Value, maximum: usize) -> Result<()> {
    if serde_json::to_vec(value).map_err(|_| "Invalid dispatch document")?.len() > maximum {
        return Err("Dispatch document exceeds its protected input bound".into());
    }
    Ok(())
}
fn boolean(row: &Map<String, Value>, key: &str, default: bool) -> Result<bool> {
    row.get(key).map_or(Ok(default), |value| {
        value.as_bool().ok_or_else(|| format!("Invalid dispatch boolean {key}"))
    })
}
fn text<'a>(row: &'a Map<String, Value>, key: &str, default: &'a str) -> Result<&'a str> {
    row.get(key).map_or(Ok(default), |value| {
        value.as_str().ok_or_else(|| format!("Invalid dispatch text {key}"))
    })
}
fn number(row: &Map<String, Value>, key: &str, default: u32, low: u32, high: u32) -> Result<u32> {
    if !row.contains_key(key) { return Ok(default); }
    required_number(row, key, low, high)
}
fn required_number(row: &Map<String, Value>, key: &str, low: u32, high: u32) -> Result<u32> {
    row.get(key).and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok())
        .filter(|value| (low..=high).contains(value))
        .ok_or_else(|| format!("Invalid dispatch integer {key}"))
}
fn optional_number(row: &Map<String, Value>, key: &str, low: u32, high: u32) -> Result<Option<u32>> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => required_number(row, key, low, high).map(Some),
    }
}
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::String(value)) => !value.is_empty(),
        Some(Value::Array(value)) => !value.is_empty(),
        Some(_) => true,
    }
}
fn ids(value: Option<&Value>) -> Result<BTreeSet<u32>> {
    let invalid = || "Invalid dispatch order ID selection".to_string();
    let rows = match value {
        None | Some(Value::Null) => return Ok(BTreeSet::new()),
        Some(Value::String(text)) => {
            if text.len() > 100_000 { return Err(invalid()); }
            text.split([',', ' ', '\u{ff0c}']).filter(|part| !part.is_empty())
                .map(|part| part.trim().parse::<u32>().ok().filter(|value| *value > 0).ok_or_else(invalid))
                .collect::<Result<Vec<_>>>()?
        }
        Some(Value::Array(rows)) if rows.len() <= 10_000 => rows.iter().map(|value| {
            value.as_u64().and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0).ok_or_else(invalid)
        }).collect::<Result<Vec<_>>>()?,
        _ => return Err(invalid()),
    };
    if rows.len() > 10_000 { return Err(invalid()); }
    Ok(rows.into_iter().collect())
}
pub(crate) fn editor_ids(value:Option<&Value>)->Result<String>{
    let parsed=ids(value)?;
    if parsed.is_empty() && truthy(value) {
        return Err("派遣订单列表非空但没有有效编号，不能从编辑器按空列表处理".into());
    }
    match value {
        // The picker retains the received CSV and only rewrites an explicitly
        // edited list. Do not drop valid IDs absent from today's catalog.
        Some(Value::String(s))=>Ok(s.clone()),
        Some(Value::Array(rows))=>Ok(rows.iter().map(Value::to_string).collect::<Vec<_>>().join(",")),
        _=>Ok(String::new()),
    }
}
fn profile<'a>(document: &'a Value, identity: &str) -> Result<&'a Value> {
    let root = object(document, "Invalid original caretaker document")?;
    if required_number(root, "schema", 1, 1)? != 1 {
        return Err("Unknown caretaker schema".into());
    }
    let roles = root.get("roles").and_then(Value::as_object)
        .filter(|roles| roles.len() <= 1000).ok_or("Invalid caretaker role profiles")?;
    if roles.iter().any(|(key, value)| {
        key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || !value.is_object() || value.get("roles").is_some()
    }) {
        return Err("Invalid caretaker role profile identity or shape".into());
    }
    let resolved = roles.get(identity).unwrap_or(document);
    let selected = object(resolved, "Invalid complete role profile")?;
    required_number(selected, "schema", 1, 1)?;
    Ok(resolved)
}
fn care_options(value: &Value) -> Result<CareDispatch> {
    let row = object(value, "Invalid whole caretaker dispatch profile")?;
    for field in ["enabled","idle_enabled","diamond_refresh","unlimited","interval_min",
        "cycle_gold","day_gold","max_orders","max_refresh","idle_headroom"] {
        if !row.contains_key(field) { return Err(format!("Missing caretaker dispatch field {field}")); }
    }
    Ok(CareDispatch {
        enabled: boolean(row, "enabled", false)?,
        idle_enabled: boolean(row, "idle_enabled", false)?,
        diamond_refresh: boolean(row, "diamond_refresh", false)?,
        unlimited: boolean(row, "unlimited", false)?,
        interval_min: required_number(row, "interval_min", 1, 1440)?,
        cycle_gold: required_number(row, "cycle_gold", 0, 100_000)?,
        day_gold: required_number(row, "day_gold", 0, 100_000)?,
        maximum: required_number(row, "max_orders", 0, 100)?,
        refresh_maximum: required_number(row, "max_refresh", 0, 1000)?,
        idle_headroom: required_number(row, "idle_headroom", 0, 100_000)?,
    })
}
fn spending_options(value: &Value) -> Result<SpendingPolicy> {
    let row = object(value, "Invalid role spending policy")?;
    let categories = row.get("categories").and_then(Value::as_object)
        .ok_or("Missing role spending categories")?;
    let expected = crate::spending::CATEGORIES;
    if categories.len() != expected.len() || expected.iter().any(|key| !categories.contains_key(*key)) {
        return Err("Role spending category contract changed".into());
    }
    let mut selected = BTreeMap::new();
    for &key in expected {
        selected.insert(key.into(), required_number(categories, key, 0, 10_000_000)?);
    }
    Ok(SpendingPolicy {
        day_limit: required_number(row, "day_limit", 0, 10_000_000)?,
        reserve: required_number(row, "reserve", 0, 10_000_000)?,
        categories: selected,
    })
}

#[cfg(test)]
#[path = "dispatch_plan_tests.rs"]
mod tests;

#[path = "dispatch_plan_saved.rs"]
mod saved;

#[path = "dispatch_receipt_plan.rs"]
pub(crate) mod receipt_replay;

#[path="dispatch_daily_v8_plan.rs"]
mod complete_daily_v8;
impl Plan {
    pub(crate) fn with_actchain_headroom(mut self, headroom: u32) -> Result<Self> {
        if headroom > 100_000 || !matches!(self.entry, Entry::Manual | Entry::Daily)
            || self.actchain_headroom.is_some()
        {
            return Err("原一条龙挂机预留不符合派遣原入口".into());
        }
        if self.options.idle_headroom != headroom {
            self.remaining.binding = digest(&serde_json::to_vec(&json!({
                "kind": "actchain-dispatch-headroom-v1",
                "original": self.remaining.binding,
                "headroom": headroom,
            })).map_err(|_| "Original actchain dispatch headroom could not be encoded")?);
            self.options.idle_headroom = headroom;
            self.actchain_headroom = Some(headroom);
        }
        Ok(self)
    }
}
