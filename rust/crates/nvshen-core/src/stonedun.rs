//! Pure daily-dungeon observations and proposals, never execution authority.
use crate::{
    codec::Codec, economic_resources::complete_native_packet, transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

// Keep the payload beside this authored module until root chooses its bundle path.
const RULES: &str = include_str!("stonedun_rules.json");
const RULES_SHA256: &str =
    "6553A7FF3533EC3640CFF4C3BAC51705C0F6BF7216DF702579FCBD343258589C";
const NATIVE_SHA256: &str =
    "f0c94e7dbe2ae35811c9bf29cdc3eb161b63862e8c0800e1582997a0a71df715";
const ORDER: [u8; 6] = [1, 4, 2, 3, 5, 6];
const NORMALIZED_FIELDS: [&str; 7] = [
    "star_full", "clear_free", "sweep", "do_challenge", "max_sweep", "dun_id", "dry_run",
];
const OPTION_FIELDS: [&str; 9] = [
    "star_full", "clear_free", "sweep", "do_challenge", "max_sweep", "dun_id", "dry_run",
    "wait_seconds", "types",
];

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum StonedunError {
    #[error("the pinned native daily-dungeon contract is invalid")]
    Rules,
    #[error("invalid original daily-dungeon option: {0}")]
    Options(String),
    #[error("the native packet is incomplete or inconsistent")]
    Packet,
    #[error("the native daily-dungeon state is invalid")]
    State,
    #[error("an unlocked native daily-dungeon kind is missing: {0}")]
    MissingKind(u8),
    #[error("native level, VIP, identity or maximum power is invalid")]
    Stats,
    #[error("the native combat observation is invalid")]
    Combat,
    #[error("the native challenge result is invalid")]
    Battle,
    #[error("the native acknowledgement has a different command or stage")]
    Ack,
    #[error("the original request was not accepted: {0}")]
    Rejected(u8),
    #[error("the exact independent post-state or sequence does not match")]
    Transition,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StonedunOptions {
    max_sweep: u8,
    dun_id: u8,
    wait_seconds: u16,
    types: Option<Vec<u8>>,
    sweep: bool,
    do_challenge: bool,
    dry_run: bool,
    clear_free: bool,
    star_full: bool,
    retained: Map<String, Value>,
}

impl StonedunOptions {
    /// Mirrors direct Python runtime defaults, not settings-document defaulting.
    /// In particular, a missing star_full never creates a paid proposal here.
    pub(crate) fn parse(original_row: Option<&Value>) -> Result<Self, StonedunError> {
        let empty = Map::new();
        let row = match original_row {
            None => &empty,
            Some(value) => value
                .as_object()
                .ok_or_else(|| StonedunError::Options("row".into()))?,
        };
        let integer = |key: &str, default: u64, minimum: u64, maximum: u64| {
            let value = match row.get(key) {
                None => default,
                Some(value) => value
                    .as_u64()
                    .ok_or_else(|| StonedunError::Options(key.into()))?,
            };
            if !(minimum..=maximum).contains(&value) {
                return Err(StonedunError::Options(key.into()));
            }
            Ok(value)
        };
        let boolean = |key: &str, default: bool| {
            row.get(key).map_or(Ok(default), |value| {
                value
                    .as_bool()
                    .ok_or_else(|| StonedunError::Options(key.into()))
            })
        };
        let types = match row.get("types") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let values = value
                    .as_array()
                    .ok_or_else(|| StonedunError::Options("types".into()))?;
                let mut seen = BTreeSet::new();
                let mut types = Vec::new();
                for value in values {
                    let kind = value
                        .as_u64()
                        .filter(|kind| (1..=6).contains(kind))
                        .ok_or_else(|| StonedunError::Options("types".into()))?
                        as u8;
                    if !seen.insert(kind) {
                        return Err(StonedunError::Options("types".into()));
                    }
                    types.push(kind);
                }
                Some(types)
            }
        };
        Ok(Self {
            max_sweep: integer("max_sweep", 6, 0, 12)? as u8,
            dun_id: integer("dun_id", 1, 1, 1)? as u8,
            wait_seconds: integer("wait_seconds", 60, 1, 180)? as u16,
            types,
            sweep: boolean("sweep", true)?,
            do_challenge: boolean("do_challenge", true)?,
            dry_run: boolean("dry_run", false)?,
            clear_free: boolean("clear_free", false)?,
            star_full: boolean("star_full", false)?,
            retained: row
                .iter()
                .filter(|(key, _)| !OPTION_FIELDS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        })
    }

    /// The protected Settings view supplies every contract field, including its
    /// original explicit/defaulted star_full and clear_free values.
    pub(crate) fn parse_normalized(original_row: &Value) -> Result<Self, StonedunError> {
        let row = original_row
            .as_object()
            .ok_or_else(|| StonedunError::Options("row".into()))?;
        for key in NORMALIZED_FIELDS {
            if !row.contains_key(key) {
                return Err(StonedunError::Options(key.into()));
            }
        }
        Self::parse(Some(original_row))
    }

    #[cfg(test)]
    pub(crate) fn canonical(original_rows: &Value) -> Result<Self, StonedunError> {
        let rows = original_rows
            .as_object()
            .ok_or_else(|| StonedunError::Options("rows".into()))?;
        Self::parse_normalized(
            rows.get("stonedun")
                .ok_or_else(|| StonedunError::Options("stonedun".into()))?,
        )
    }

    pub(crate) fn saved_values(&self) -> Value {
        let mut values = self.retained.clone();
        let normalized = json!({
            "max_sweep": self.max_sweep, "dun_id": self.dun_id,
            "wait_seconds": self.wait_seconds, "types": self.types,
            "sweep": self.sweep, "do_challenge": self.do_challenge,
            "dry_run": self.dry_run, "clear_free": self.clear_free,
            "star_full": self.star_full
        });
        values.extend(normalized.as_object().unwrap().clone());
        Value::Object(values)
    }

    pub(crate) fn selected_kinds(&self) -> Vec<u8> {
        ORDER
            .iter()
            .copied()
            .filter(|kind| self.types.as_ref().is_none_or(|types| types.contains(kind)))
            .collect()
    }

    pub(crate) fn wait_seconds(&self) -> u16 {
        self.wait_seconds
    }

    pub(crate) fn max_sweep(&self) -> u8 {
        self.max_sweep
    }

    #[cfg(test)]
    pub(crate) fn sweep(&self) -> bool {
        self.sweep
    }

    #[cfg(test)]
    pub(crate) fn do_challenge(&self) -> bool {
        self.do_challenge
    }

    #[cfg(test)]
    pub(crate) fn dry_run(&self) -> bool {
        self.dry_run
    }

    pub(crate) fn clear_free(&self) -> bool {
        self.clear_free
    }

    pub(crate) fn star_full(&self) -> bool {
        self.star_full && self.sweep
    }

    pub(crate) fn workspace_free_only(mut self) -> Self {
        self.star_full = false;
        self
    }

    pub(crate) fn non_consuming(&self) -> bool {
        self.max_sweep == 0
            || self.dry_run
            || self.selected_kinds().is_empty()
            || !self.sweep && !self.do_challenge
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesExport {
    schema: u8,
    free: u8,
    order: Vec<u8>,
    types: BTreeMap<String, KindExport>,
    #[serde(rename = "sourceHashes")]
    source_hashes: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KindExport {
    id: u8,
    name: String,
    #[serde(rename = "nativeName")]
    native_name: String,
    activate: Vec<(String, u32)>,
    attempts: BTreeMap<String, AttemptRule>,
    stages: BTreeMap<String, StageRule>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AttemptRule {
    vip: u32,
    cost: u32,
}

impl AttemptRule {
    #[cfg(test)]
    pub(crate) fn minimum_vip(&self) -> u32 {
        self.vip
    }

    #[cfg(test)]
    pub(crate) fn cost(&self) -> u32 {
        self.cost
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StageRule {
    id: u32,
    dun_type: u8,
    difficulty: u32,
    pre_id: u32,
    lev_limit: u32,
    power: u32,
}

impl StageRule {
    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    pub(crate) fn kind(&self) -> u8 {
        self.dun_type
    }

    #[cfg(test)]
    pub(crate) fn predecessor(&self) -> u32 {
        self.pre_id
    }

    pub(crate) fn minimum_level(&self) -> u32 {
        self.lev_limit
    }

    pub(crate) fn minimum_max_power(&self) -> u32 {
        self.power
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunRules {
    table: std::sync::Arc<RulesExport>,
}

impl StonedunRules {
    pub(crate) fn bundled() -> Result<Self, StonedunError> {
        static BUNDLED: std::sync::OnceLock<Result<StonedunRules, StonedunError>> =
            std::sync::OnceLock::new();
        BUNDLED.get_or_init(|| Self::from_json(RULES)).clone()
    }

    fn from_json(raw: &str) -> Result<Self, StonedunError> {
        if digest(raw.as_bytes()) != RULES_SHA256 {
            return Err(StonedunError::Rules);
        }
        let table: RulesExport =
            serde_json::from_str(raw).map_err(|_| StonedunError::Rules)?;
        Self::validate(table)
    }

    fn validate(table: RulesExport) -> Result<Self, StonedunError> {
        if table.schema != 1
            || table.free != 2
            || table.order != ORDER
            || table.types.keys().map(String::as_str).collect::<Vec<_>>()
                != ["1", "2", "3", "4", "5", "6"]
            || table.source_hashes.len() != 1
            || table
                .source_hashes
                .get("hotfix_lua/config/dungeon_stone_data.lua")
                .map(String::as_str)
                != Some(NATIVE_SHA256)
        {
            return Err(StonedunError::Rules);
        }
        let mut seen = BTreeSet::new();
        for (key, kind) in &table.types {
            if kind.id.to_string() != *key
                || kind.name.trim().is_empty()
                || kind.native_name.trim().is_empty()
                || kind.activate.len() != 1
                || kind.activate[0].0 != "lev"
                || kind.activate[0].1 == 0
                || kind.attempts.len() != 9
                || kind.stages.len() != 9
            {
                return Err(StonedunError::Rules);
            }
            let mut last_vip = 0;
            for index in 1..=kind.attempts.len() {
                let row = kind
                    .attempts
                    .get(&index.to_string())
                    .ok_or(StonedunError::Rules)?;
                if row.vip < last_vip
                    || index <= usize::from(table.free) && (row.vip != 0 || row.cost != 0)
                    || index > usize::from(table.free) && (row.vip == 0 || row.cost == 0)
                {
                    return Err(StonedunError::Rules);
                }
                last_vip = row.vip;
            }
            let mut difficulties = BTreeSet::new();
            for (id, stage) in &kind.stages {
                if stage.id == 0
                    || stage.id.to_string() != *id
                    || stage.dun_type != kind.id
                    || stage.difficulty == 0
                    || stage.lev_limit == 0
                    || !seen.insert(stage.id)
                    || !difficulties.insert(stage.difficulty)
                    || stage.pre_id != 0
                        && !kind.stages.contains_key(&stage.pre_id.to_string())
                {
                    return Err(StonedunError::Rules);
                }
                let mut cursor = stage;
                let mut predecessors = BTreeSet::new();
                while cursor.pre_id != 0 {
                    if !predecessors.insert(cursor.id) {
                        return Err(StonedunError::Rules);
                    }
                    let previous = kind
                        .stages
                        .get(&cursor.pre_id.to_string())
                        .ok_or(StonedunError::Rules)?;
                    if previous.difficulty >= cursor.difficulty {
                        return Err(StonedunError::Rules);
                    }
                    cursor = previous;
                }
            }
        }
        Ok(Self { table: std::sync::Arc::new(table) })
    }

    fn kind(&self, kind: u8) -> Result<&KindExport, StonedunError> {
        self.table
            .types
            .get(&kind.to_string())
            .ok_or(StonedunError::State)
    }

    #[cfg(test)]
    pub(crate) fn contract_sha256(&self) -> &'static str {
        RULES_SHA256
    }

    pub(crate) fn order(&self) -> &[u8] {
        &self.table.order
    }

    pub(crate) fn free_attempts(&self) -> u8 {
        self.table.free
    }

    pub(crate) fn name(&self, kind: u8) -> Result<&str, StonedunError> {
        Ok(&self.kind(kind)?.name)
    }

    pub(crate) fn stages(&self, kind: u8) -> Result<impl Iterator<Item = &StageRule>, StonedunError> {
        Ok(self.kind(kind)?.stages.values())
    }

    #[cfg(test)]
    pub(crate) fn native_name(&self, kind: u8) -> Result<&str, StonedunError> {
        Ok(&self.kind(kind)?.native_name)
    }

    pub(crate) fn activation_level(&self, kind: u8) -> Result<u32, StonedunError> {
        Ok(self.kind(kind)?.activate[0].1)
    }

    pub(crate) fn stage(&self, id: u32) -> Option<&StageRule> {
        self.table
            .types
            .values()
            .find_map(|kind| kind.stages.get(&id.to_string()))
    }

    pub(crate) fn attempt(&self, kind: u8, index: u8) -> Option<&AttemptRule> {
        self.table
            .types
            .get(&kind.to_string())?
            .attempts
            .get(&index.to_string())
    }

    pub(crate) fn attempt_limit(
        &self,
        kind: u8,
        vip: u32,
        star_full: bool,
    ) -> Result<u8, StonedunError> {
        let row = self.kind(kind)?;
        let mut limit = self.table.free;
        if kind == 6 && star_full {
            while let Some(next) = row.attempts.get(&(limit + 1).to_string()) {
                if next.vip > vip {
                    break;
                }
                limit += 1;
            }
        }
        Ok(limit)
    }
}

#[derive(Clone, Debug)]
struct Fact {
    command: u16,
    sequence: u64,
    body_sha256: String,
    data: Value,
}

impl Fact {
    fn from_packet(codec: &Codec, packet: &Packet, command: u16) -> Result<Self, StonedunError> {
        if packet.command != command {
            return Err(StonedunError::Packet);
        }
        let data = complete_native_packet(codec, packet).map_err(|_| StonedunError::Packet)?;
        Ok(Self {
            command,
            sequence: packet.sequence,
            body_sha256: digest(&packet.body),
            data: data.clone(),
        })
    }

    fn evidence(&self) -> Value {
        json!({
            "command": self.command, "sequence": self.sequence,
            "bodySha256": self.body_sha256, "data": self.data
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateReply {
    list: Vec<CounterReply>,
    pass_list: Vec<PassReply>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CounterReply {
    #[serde(rename = "type")]
    kind: u8,
    day_num: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PassReply {
    id: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunState {
    full: Fact,
    used: BTreeMap<u8, u8>,
    passed: BTreeSet<u32>,
}

impl StonedunState {
    pub(crate) fn from_packet(
        codec: &Codec,
        packet: &Packet,
        rules: &StonedunRules,
        known_level: Option<u32>,
    ) -> Result<Self, StonedunError> {
        let full = Fact::from_packet(codec, packet, 13030)?;
        let reply: StateReply =
            serde_json::from_value(full.data.clone()).map_err(|_| StonedunError::State)?;
        let mut used = BTreeMap::new();
        for row in reply.list {
            let kind = rules.kind(row.kind)?;
            if usize::from(row.day_num) > kind.attempts.len()
                || used.insert(row.kind, row.day_num).is_some()
            {
                return Err(StonedunError::State);
            }
        }
        let mut passed = BTreeSet::new();
        for row in reply.pass_list {
            if rules.stage(row.id).is_none() || !passed.insert(row.id) {
                return Err(StonedunError::State);
            }
        }
        let value = Self { full, used, passed };
        if let Some(level) = known_level {
            value.validate_unlocked(rules, level)?;
        }
        Ok(value)
    }

    pub(crate) fn validate_unlocked(
        &self,
        rules: &StonedunRules,
        level: u32,
    ) -> Result<(), StonedunError> {
        if level == 0 {
            return Err(StonedunError::Stats);
        }
        for kind in rules.order() {
            if level >= rules.activation_level(*kind)? && !self.used.contains_key(kind) {
                return Err(StonedunError::MissingKind(*kind));
            }
        }
        Ok(())
    }

    pub(crate) fn used(&self, kind: u8) -> Option<u8> {
        self.used.get(&kind).copied()
    }

    pub(crate) fn passed(&self, id: u32) -> bool {
        self.passed.contains(&id)
    }

    pub(crate) fn same_state(&self, other: &Self) -> bool {
        self.used == other.used && self.passed == other.passed
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.full.sequence
    }

    pub(crate) fn canonical_values(&self) -> Value {
        json!({
            "list": self.used.iter().map(|(kind, used)| json!({
                "type": kind, "day_num": used
            })).collect::<Vec<_>>(),
            "pass_list": self.passed.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()
        })
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "native13030": self.full.evidence(), "counters": self.used,
            "passedIds": self.passed, "canonicalState": self.canonical_values(),
            "actorCoherenceEstablished": false
        })
    }
}

fn u32_field(value: &Value, name: &str) -> Result<u32, StonedunError> {
    value
        .get(name)
        .and_then(Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .ok_or(StonedunError::Stats)
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunStats {
    role: Fact,
    power: Fact,
    level: u32,
    vip: u32,
    max_power: u32,
}

impl StonedunStats {
    /// Power comes only from native10306, or native10301 when no10306 exists.
    /// A malformed present10306 cannot fall back to a partner sum or older base.
    pub(crate) fn from_packets(
        codec: &Codec,
        role_base: &Packet,
        power_push: Option<&Packet>,
    ) -> Result<Self, StonedunError> {
        let role = Fact::from_packet(codec, role_base, 10301)?;
        let power = match power_push {
            Some(packet) => Fact::from_packet(codec, packet, 10306)?,
            None => role.clone(),
        };
        let level = u32_field(&role.data, "lev")?;
        let vip = u32_field(&role.data, "vip_lev")?;
        let max_power = u32_field(&power.data, "max_power")?;
        let _ = u32_field(&power.data, "power")?;
        if level == 0
            || u32_field(&role.data, "rid")? == 0
            || !["srv_id", "name"]
                .iter()
                .all(|key| role.data[*key].as_str().is_some_and(|value| !value.is_empty()))
        {
            return Err(StonedunError::Stats);
        }
        Ok(Self { role, power, level, vip, max_power })
    }

    pub(crate) fn level(&self) -> u32 {
        self.level
    }

    pub(crate) fn vip(&self) -> u32 {
        self.vip
    }

    #[cfg(test)]
    pub(crate) fn max_power(&self) -> u32 {
        self.max_power
    }

    fn cursor(&self) -> u64 {
        self.role.sequence.max(self.power.sequence)
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "role10301": self.role.evidence(), "power": self.power.evidence(),
            "level": self.level, "vip": self.vip, "maxPower": self.max_power,
            "originalRoleSessionEstablished": false
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunCombatState {
    full: Fact,
    idle: bool,
}

impl StonedunCombatState {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, StonedunError> {
        let full = Fact::from_packet(codec, packet, 20030)?;
        let data = full
            .data
            .as_object()
            .filter(|data| data.len() == 1)
            .ok_or(StonedunError::Combat)?;
        let idle = match data.get("is_in_combat").and_then(Value::as_u64) {
            Some(0) => true,
            Some(1) => false,
            _ => return Err(StonedunError::Combat),
        };
        Ok(Self { full, idle })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StonedunCommand {
    Sweep,
    Challenge,
}

impl StonedunCommand {
    pub(crate) fn id(self) -> u16 {
        match self {
            Self::Sweep => 13032,
            Self::Challenge => 13031,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StonedunIdle {
    NonConsuming,
    Filtered,
    NotUnlocked,
    RoundCap,
    QuotaUsed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StonedunBlock {
    NoEligibleStage,
    NeedNativeIdle,
    InCombat,
}

#[derive(Clone, Debug)]
pub(crate) enum StonedunNext {
    Idle(StonedunIdle),
    Blocked(StonedunBlock),
    Proposal(Box<StonedunProposal>),
}

pub(crate) struct StonedunPlanner {
    rules: StonedunRules,
    options: StonedunOptions,
}

impl StonedunPlanner {
    pub(crate) fn new(rules: StonedunRules, options: StonedunOptions) -> Self {
        Self { rules, options }
    }

    pub(crate) fn round_limit(&self, stats: &StonedunStats) -> Result<u8, StonedunError> {
        if self.options.non_consuming() {
            return Ok(0);
        }
        let star_limit = if self.options.star_full()
            && self.options.selected_kinds().contains(&6)
            && stats.level >= self.rules.activation_level(6)?
        {
            self.rules.attempt_limit(6, stats.vip, true)?
        } else {
            0
        };
        Ok(self.options.max_sweep.max(star_limit))
    }

    pub(crate) fn plan_kind(
        &self,
        state: &StonedunState,
        stats: &StonedunStats,
        idle: Option<&StonedunCombatState>,
        kind: u8,
        round: u8,
    ) -> Result<StonedunNext, StonedunError> {
        let rule = self.rules.kind(kind)?;
        if self.options.non_consuming() {
            return Ok(StonedunNext::Idle(StonedunIdle::NonConsuming));
        }
        if !self.options.selected_kinds().contains(&kind) {
            return Ok(StonedunNext::Idle(StonedunIdle::Filtered));
        }
        state.validate_unlocked(&self.rules, stats.level)?;
        if stats.level < rule.activate[0].1 {
            return Ok(StonedunNext::Idle(StonedunIdle::NotUnlocked));
        }
        let star_full = kind == 6 && self.options.star_full();
        let limit = self.rules.attempt_limit(kind, stats.vip, star_full)?;
        if round >= self.options.max_sweep && !star_full || round >= self.round_limit(stats)? {
            return Ok(StonedunNext::Idle(StonedunIdle::RoundCap));
        }
        let used = state.used(kind).ok_or(StonedunError::MissingKind(kind))?;
        if used >= limit {
            return Ok(StonedunNext::Idle(StonedunIdle::QuotaUsed));
        }
        let attempt_index = used.checked_add(1).ok_or(StonedunError::State)?;
        let attempt = self
            .rules
            .attempt(kind, attempt_index)
            .ok_or(StonedunError::Rules)?;
        let paid = attempt.cost != 0;
        if (paid && (!star_full || attempt.vip > stats.vip))
            || (!paid && attempt.vip != 0)
        {
            return Err(StonedunError::Rules);
        }
        let mut eligible: Vec<_> = rule
            .stages
            .values()
            .filter(|stage| stage.lev_limit <= stats.level && stage.power <= stats.max_power)
            .collect();
        eligible.sort_by_key(|stage| (stage.difficulty, stage.id));
        let swept = self
            .options
            .sweep
            .then(|| eligible.iter().rev().find(|stage| state.passed(stage.id)).copied())
            .flatten();
        let (command, stage) = if let Some(stage) = swept {
            (StonedunCommand::Sweep, stage)
        } else if self.options.do_challenge && !paid {
            let Some(stage) = eligible.iter().find(|stage| {
                !state.passed(stage.id)
                    && (stage.pre_id == 0 || state.passed(stage.pre_id))
            }) else {
                return Ok(StonedunNext::Blocked(StonedunBlock::NoEligibleStage));
            };
            (StonedunCommand::Challenge, *stage)
        } else {
            return Ok(StonedunNext::Blocked(StonedunBlock::NoEligibleStage));
        };
        let combat = if command == StonedunCommand::Challenge {
            match idle {
                None => return Ok(StonedunNext::Blocked(StonedunBlock::NeedNativeIdle)),
                Some(value) if !value.idle => {
                    return Ok(StonedunNext::Blocked(StonedunBlock::InCombat))
                }
                Some(value) => Some(value.clone()),
            }
        } else {
            None
        };
        Ok(StonedunNext::Proposal(Box::new(StonedunProposal {
            before: state.clone(),
            stats: stats.clone(),
            combat,
            options: self.options.clone(),
            command,
            stage: stage.clone(),
            attempt_index,
            attempt: attempt.clone(),
            round,
        })))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MissingAuthority {
    OriginalProtectedSettingsAndAccounts,
    ActorOwnedContiguousSessionHistory,
    FreshNativeTimeAndSameServiceDay,
    LegacyAndNewPendingReceiptAdmission,
    DurablePendingBeforeSend,
    CurrentWalletAndGrossResourceHistory,
    PaidBudgetReserveAndCategoryAdmission,
    OriginalBattleResultCustody,
    DurableTerminalReceipt,
}

const MISSING_AUTHORITY: &[MissingAuthority] = &[
    MissingAuthority::OriginalProtectedSettingsAndAccounts,
    MissingAuthority::ActorOwnedContiguousSessionHistory,
    MissingAuthority::FreshNativeTimeAndSameServiceDay,
    MissingAuthority::LegacyAndNewPendingReceiptAdmission,
    MissingAuthority::DurablePendingBeforeSend,
    MissingAuthority::CurrentWalletAndGrossResourceHistory,
    MissingAuthority::PaidBudgetReserveAndCategoryAdmission,
    MissingAuthority::OriginalBattleResultCustody,
    MissingAuthority::DurableTerminalReceipt,
];

#[derive(Clone, Debug)]
pub(crate) struct StonedunProposal {
    before: StonedunState,
    stats: StonedunStats,
    combat: Option<StonedunCombatState>,
    options: StonedunOptions,
    command: StonedunCommand,
    stage: StageRule,
    attempt_index: u8,
    attempt: AttemptRule,
    round: u8,
}

impl StonedunProposal {
    pub(crate) fn command(&self) -> StonedunCommand {
        self.command
    }

    pub(crate) fn stage(&self) -> &StageRule {
        &self.stage
    }

    pub(crate) fn attempt_index(&self) -> u8 {
        self.attempt_index
    }

    pub(crate) fn required_gold(&self) -> u32 {
        self.attempt.cost
    }

    pub(crate) fn before(&self) -> &StonedunState {
        &self.before
    }

    pub(crate) fn missing_authority(&self) -> &'static [MissingAuthority] {
        MISSING_AUTHORITY
    }

    pub(crate) fn request_values(&self) -> Value {
        json!({"id": self.stage.id})
    }

    #[cfg(test)]
    pub(crate) fn request_preview(&self, codec: &Codec) -> Result<Value, StonedunError> {
        let values = self.request_values();
        let body = codec
            .encode(self.command.id(), &values)
            .map_err(|_| StonedunError::Packet)?;
        Ok(json!({
            "command": self.command.id(), "values": values,
            "bodySha256": digest(&body), "mutationAuthorized": false
        }))
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "command": self.command.id(), "stage": self.stage, "attempt": self.attempt,
            "attemptIndex": self.attempt_index, "round": self.round,
            "before": self.before.evidence(), "stats": self.stats.evidence(),
            "combat20030": self.combat.as_ref().map(|value| value.full.evidence()),
            "originalOptions": self.options.saved_values(), "contractSha256": RULES_SHA256,
            "missingAuthority": self.missing_authority(), "mutationAuthorized": false,
            "walletEstablished": false, "taskCompleted": false
        })
    }

    /// Only checks the observed request/result transition. Original-session
    /// custody, wallet history and durable settlement remain external.
    pub(crate) fn observe_post(
        &self,
        wire_cursor: u64,
        ack: &StonedunAck,
        battle: Option<&StonedunBattle>,
        after: &StonedunState,
    ) -> Result<StonedunPostObservation, StonedunError> {
        if ack.full.command != self.command.id()
            || self.command == StonedunCommand::Sweep && ack.stage_id != Some(self.stage.id)
            || self.command == StonedunCommand::Challenge && ack.stage_id.is_some()
        {
            return Err(StonedunError::Ack);
        }
        if ack.code != 1 {
            return Err(StonedunError::Rejected(ack.code));
        }
        let mut last_before = self.before.sequence().max(self.stats.cursor());
        if let Some(combat) = &self.combat {
            last_before = last_before.max(combat.full.sequence);
        }
        if last_before > wire_cursor
            || wire_cursor >= ack.full.sequence
            || after.sequence() <= ack.full.sequence
        {
            return Err(StonedunError::Transition);
        }
        let outcome = match (self.command, battle) {
            (StonedunCommand::Sweep, None) => StonedunObservedOutcome::Sweep,
            (StonedunCommand::Challenge, Some(result))
                if result.full.sequence > wire_cursor
                    && after.sequence() > result.full.sequence =>
            {
                if result.result == 1 {
                    StonedunObservedOutcome::ChallengeWin
                } else {
                    StonedunObservedOutcome::ChallengeLoss { result: result.result }
                }
            }
            _ => return Err(StonedunError::Battle),
        };
        let mut expected_used = self.before.used.clone();
        let used = expected_used
            .get_mut(&self.stage.dun_type)
            .ok_or(StonedunError::Transition)?;
        if used.checked_add(1) != Some(self.attempt_index) {
            return Err(StonedunError::Transition);
        }
        *used = self.attempt_index;
        let mut expected_passed = self.before.passed.clone();
        if outcome == StonedunObservedOutcome::ChallengeWin
            && !expected_passed.insert(self.stage.id)
        {
            return Err(StonedunError::Transition);
        }
        if after.used != expected_used || after.passed != expected_passed {
            return Err(StonedunError::Transition);
        }
        Ok(StonedunPostObservation {
            outcome,
            #[cfg(test)]
            proposal: self.clone(),
            #[cfg(test)]
            wire_cursor,
            #[cfg(test)]
            ack: ack.full.clone(),
            #[cfg(test)]
            battle: battle.map(|value| value.full.clone()),
            #[cfg(test)]
            after: after.clone(),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeAck {
    code: u8,
    msg: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SweepAck {
    code: u8,
    msg: String,
    id: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunAck {
    full: Fact,
    code: u8,
    stage_id: Option<u32>,
}

impl StonedunAck {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, StonedunError> {
        let full = Fact::from_packet(codec, packet, packet.command)?;
        let (code, stage_id) = match packet.command {
            13031 => {
                let data: ChallengeAck =
                    serde_json::from_value(full.data.clone()).map_err(|_| StonedunError::Ack)?;
                let _ = data.msg;
                (data.code, None)
            }
            13032 => {
                let data: SweepAck =
                    serde_json::from_value(full.data.clone()).map_err(|_| StonedunError::Ack)?;
                let _ = data.msg;
                (data.code, Some(data.id))
            }
            _ => return Err(StonedunError::Ack),
        };
        Ok(Self { full, code, stage_id })
    }

    pub(crate) fn code(&self) -> u8 {
        self.code
    }

    pub(crate) fn stage_id(&self) -> Option<u32> {
        self.stage_id
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.full.sequence
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunBattle {
    full: Fact,
    result: u8,
}

impl StonedunBattle {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, StonedunError> {
        let full = Fact::from_packet(codec, packet, 20006)?;
        let result = full.data["result"]
            .as_u64()
            .filter(|result| *result <= 2)
            .ok_or(StonedunError::Battle)? as u8;
        if full.data["combat_type"].as_u64() != Some(14) {
            return Err(StonedunError::Battle);
        }
        Ok(Self { full, result })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum StonedunObservedOutcome {
    Sweep,
    ChallengeWin,
    ChallengeLoss { result: u8 },
}

#[derive(Clone, Debug)]
pub(crate) struct StonedunPostObservation {
    outcome: StonedunObservedOutcome,
    #[cfg(test)]
    proposal: StonedunProposal,
    #[cfg(test)]
    wire_cursor: u64,
    #[cfg(test)]
    ack: Fact,
    #[cfg(test)]
    battle: Option<Fact>,
    #[cfg(test)]
    after: StonedunState,
}

impl StonedunPostObservation {
    pub(crate) fn outcome(&self) -> StonedunObservedOutcome {
        self.outcome
    }

    #[cfg(test)]
    pub(crate) fn must_stop_after_loss(&self) -> bool {
        matches!(self.outcome, StonedunObservedOutcome::ChallengeLoss { .. })
    }

    #[cfg(test)]
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "observedOutcome": self.outcome, "proposal": self.proposal.evidence(),
            "wireCursor": self.wire_cursor, "ack": self.ack.evidence(),
            "battle": self.battle.as_ref().map(Fact::evidence),
            "after": self.after.evidence(), "mustStopAfterLoss": self.must_stop_after_loss(),
            "walletEstablished": false, "grossResourceHistoryEstablished": false,
            "originalResultCustodyEstablished": false, "settlementAuthorized": false,
            "taskCompleted": false, "missingAuthority": MISSING_AUTHORITY
        })
    }
}

#[cfg(test)]
#[path = "stonedun_tests.rs"]
mod tests;
impl StonedunOptions{pub(crate) fn actchain_rewards_only(&self)->Result<Self,StonedunError>{let mut values=self.saved_values();values["do_challenge"]=json!(false);Self::parse(Some(&values))}}
