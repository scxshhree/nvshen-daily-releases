//! Pure tower observations and proposals, never a send or settlement permit.
use crate::{
    assets::{SessionNonce, WalletSnapshot},
    codec::{Codec, Field},
    economic_resources::complete_native_packet,
    login::gateway::Role,
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

const CONTRACT: &str = include_str!("../../../data/tower-contract.json");
const CONTRACT_SHA256: &str = "844576586723649C1517998C8616DB69E73CF544C60C60017B7109B0535AB971";
const CONTRACT_REVISION: &str = "B1AB7CF6587A9B415F81403EE35E76F44B45C017604FDEADBF84F0ABA0BAF2B4";
const QUEST_ID: u32 = 90012;
const DAILY_GOAL: u32 = 3;
const FIRST_BUY_COST: u32 = 20;
const MAX_SWEEPS: u8 = 3;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum TowerError {
    #[error("the pinned native tower contract is invalid")]
    Contract,
    #[error("invalid original saved tower option: {0}")]
    Options(String),
    #[error("the native packet is incomplete or inconsistent")]
    Packet,
    #[error("the native tower quota is invalid")]
    Quota,
    #[error("the native daily objective is missing, duplicated or invalid")]
    Daily,
    #[error("the native combat state is invalid")]
    Combat,
    #[error("the selected role or original session changed")]
    Identity,
    #[error("the native clock or original service day changed")]
    Day,
    #[error("independent native observations are missing or out of order")]
    Window,
    #[error("the full native wallet baseline does not match this session")]
    Wallet,
    #[error("the original bounded prefix or protected counters changed")]
    Prefix,
    #[error("the request, acknowledgement or independent post-state does not match")]
    PostState,
    #[error("the acknowledgement has an unsupported result")]
    UnknownResult,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct TowerOptions {
    times: u8,
    max_buy: u8,
    daily_only: bool,
    sweep_to: u32,
    dry_run: bool,
    mode: String,
    retained: Map<String,Value>,
}

impl TowerOptions {
    pub(crate) fn parse(original_row: Option<&Value>) -> Result<Self, TowerError> {
        let empty = Map::new();
        let row = match original_row {
            None => &empty,
            Some(value) => value
                .as_object()
                .ok_or_else(|| TowerError::Options("row".into()))?,
        };
        let integer = |key: &str, default: u64, maximum: u64| {
            let value = match row.get(key) {
                None => default,
                Some(value) => value
                    .as_u64()
                    .ok_or_else(|| TowerError::Options(key.into()))?,
            };
            if value > maximum {
                return Err(TowerError::Options(key.into()));
            }
            Ok(value)
        };
        let boolean = |key: &str, default: bool| {
            row.get(key).map_or(Ok(default), |value| {
                value
                    .as_bool()
                    .ok_or_else(|| TowerError::Options(key.into()))
            })
        };
        let mode = row.get("mode").map_or(Ok("sweep"), |value| {
            value
                .as_str()
                .ok_or_else(|| TowerError::Options("mode".into()))
        })?;
        if mode != "sweep" {
            return Err(TowerError::Options("mode".into()));
        }
        Ok(Self {
            times: integer("times", 3, 3)? as u8,
            max_buy: integer("max_buy", 1, 1)? as u8,
            daily_only: boolean("daily_only", true)?,
            sweep_to: integer("sweep_to", 0, 2000)? as u32,
            dry_run: boolean("dry_run", false)?,
            mode: mode.into(),
            retained:row.iter().filter(|(key,_)|!["times","max_buy","daily_only","sweep_to","dry_run","mode"].contains(&key.as_str()))
                .map(|(key,value)|(key.clone(),value.clone())).collect(),
        })
    }

    pub(crate) fn canonical(original_rows: &Value) -> Result<Self, TowerError> {
        let rows = original_rows
            .as_object()
            .ok_or_else(|| TowerError::Options("rows".into()))?;
        Self::parse(rows.get("tower"))
    }

    // This explicit adapter does not register or enable the fast alias.
    #[cfg(test)]
    pub(crate) fn fast_alias(original_rows: &Value) -> Result<Self, TowerError> {
        let rows = original_rows
            .as_object()
            .ok_or_else(|| TowerError::Options("rows".into()))?;
        let mut merged = Map::new();
        for key in ["fx_tower", "tower"] {
            if let Some(value) = rows.get(key) {
                let row = value
                    .as_object()
                    .ok_or_else(|| TowerError::Options(key.into()))?;
                merged.extend(row.clone());
            }
        }
        Self::parse(Some(&Value::Object(merged)))
    }

    pub(crate) fn requires_native_queries(&self) -> bool {
        self.times != 0
    }

    pub(crate) fn permits_first_purchase(&self) -> bool {
        self.requires_native_queries() && self.max_buy == 1 && !self.dry_run
    }

    pub(crate) fn saved_values(&self) -> Value {
        let mut values=self.retained.clone();
        values.extend(json!({
            "times": self.times, "max_buy": self.max_buy,
            "daily_only": self.daily_only, "sweep_to": self.sweep_to,
            "dry_run": self.dry_run, "mode": self.mode
        }).as_object().expect("fixed Tower option object").clone());
        Value::Object(values)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContractExport {
    schema: u8,
    kind: String,
    revision: String,
    protocols: ProtocolExport,
    tower: TowerExport,
    daily: DailyExport,
    currency: CurrencyExport,
    authority: AuthorityExport,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProtocolExport {
    send: BTreeMap<String, Value>,
    recv: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TowerExport {
    free_attempts: u8,
    attempts_per_sweep: u8,
    purchase_rows: Vec<PurchaseExport>,
    reset: ResetExport,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PurchaseExport {
    index: u8,
    currency_id: u32,
    amount: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResetExport {
    native_value: u32,
    native_description: String,
    rule_description: String,
    rule_clock_literal: String,
    resolved_hour: Option<u8>,
    ambiguous: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DailyExport {
    id: u32,
    name: String,
    event: String,
    raw_target: u32,
    target_val: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CurrencyExport {
    purchase_id: u32,
    purchase_label: String,
    asset_id_to_label: BTreeMap<String, String>,
    asset_label_to_id: BTreeMap<String, u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorityExport {
    precedence: Vec<String>,
    selected: BTreeMap<String, String>,
    sources: BTreeMap<String, SourcePin>,
    parser: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourcePin {
    sha256: String,
    bytes: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct TowerRules {
    revision: String,
    contract_sha256: String,
    free_attempts: u8,
    daily_goal: u8,
    first_buy_cost: u32,
}

fn uppercase_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte))
}

fn fields_equal(fields: &[Field], exported: &Value) -> bool {
    let Some(rows) = exported.as_array() else {
        return false;
    };
    fields.len() == rows.len()
        && fields.iter().zip(rows).all(|(field, row)| {
            let Some(object) = row.as_object() else {
                return false;
            };
            object.len() == (if field.kind == "array" { 3 } else { 2 })
                && row["name"].as_str() == Some(field.name.as_str())
                && row["type"].as_str() == Some(field.kind.as_str())
                && if field.kind == "array" {
                    fields_equal(&field.fields, &row["fields"])
                } else {
                    field.fields.is_empty() && row.get("fields").is_none()
                }
        })
}

impl TowerRules {
    pub(crate) fn bundled() -> Result<Self, TowerError> {
        static RULES: std::sync::OnceLock<Result<TowerRules, TowerError>> = std::sync::OnceLock::new();
        RULES.get_or_init(|| {
            let codec = Codec::bundled().map_err(|_| TowerError::Contract)?;
            Self::from_export(CONTRACT, codec)
        }).clone()
    }

    fn from_export(raw: &str, codec: &Codec) -> Result<Self, TowerError> {
        if digest(raw.as_bytes()) != CONTRACT_SHA256 {
            return Err(TowerError::Contract);
        }
        let contract: ContractExport =
            serde_json::from_str(raw).map_err(|_| TowerError::Contract)?;
        if contract.schema != 1
            || contract.kind != "towerNativeContract"
            || !uppercase_sha256(&contract.revision)
            || contract.revision != CONTRACT_REVISION
            || contract.tower.free_attempts != 2
            || contract.tower.attempts_per_sweep != 1
            || contract.tower.purchase_rows.len() != 3
            || contract.daily.id != QUEST_ID
            || contract.daily.name.trim().is_empty()
            || contract.daily.event != "evt_star_tower_pass"
            || contract.daily.raw_target != 0
            || contract.daily.target_val != DAILY_GOAL
            || contract.currency.purchase_id != 15
            || contract.currency.purchase_label != "red_gold_or_gold"
            || contract.tower.reset.native_value != 5
            || contract.tower.reset.native_description.is_empty()
            || contract.tower.reset.rule_description.is_empty()
            || contract.tower.reset.rule_clock_literal != "00:00"
            || !contract.tower.reset.ambiguous
            || contract.tower.reset.resolved_hour.is_some()
        {
            return Err(TowerError::Contract);
        }
        for (index, row) in contract.tower.purchase_rows.iter().enumerate() {
            if usize::from(row.index) != index + 1
                || row.currency_id != 15
                || row.amount != [20, 30, 40][index]
            {
                return Err(TowerError::Contract);
            }
        }
        let currency = &contract.currency;
        if currency.asset_id_to_label.len() != 43
            || currency.asset_label_to_id.len() != 43
            || currency.asset_id_to_label.get("1").map(String::as_str) != Some("coin")
            || currency.asset_id_to_label.get("3").map(String::as_str) != Some("gold")
            || currency.asset_id_to_label.get("4").map(String::as_str) != Some("red_gold")
            || currency.asset_id_to_label.get("15").map(String::as_str) != Some("red_gold_or_gold")
        {
            return Err(TowerError::Contract);
        }
        for (id, label) in &currency.asset_id_to_label {
            let parsed: u32 = id.parse().map_err(|_| TowerError::Contract)?;
            if parsed == 0
                || parsed.to_string() != *id
                || label.is_empty()
                || currency.asset_label_to_id.get(label) != Some(&parsed)
            {
                return Err(TowerError::Contract);
            }
        }
        let authority = &contract.authority;
        if authority.precedence != ["hotfix_lua/config", "src_lua/config"]
            || authority.parser != "bot/parse_proto_mate.py"
            || authority.sources.len() != 11
            || authority
                .selected
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                != ["currency", "daily", "protocolJson", "protocolLua", "tower"]
            || authority
                .selected
                .values()
                .any(|path| !authority.sources.contains_key(path))
            || authority.sources.iter().any(|(path, source)| {
                path.is_empty()
                    || path.starts_with('/')
                    || path.contains('\\')
                    || path.split('/').any(|part| part == ".." || part.is_empty())
                    || source.bytes == 0
                    || !uppercase_sha256(&source.sha256)
            })
        {
            return Err(TowerError::Contract);
        }
        for (path, hash) in [
            (
                "src_lua/config/star_tower_data.lua",
                "11E7B72918932D366A74577268B18434596F3BFD8D979096CF2639137285FF41",
            ),
            (
                "hotfix_lua/config/star_tower_data.lua",
                "11E7B72918932D366A74577268B18434596F3BFD8D979096CF2639137285FF41",
            ),
            (
                "tauri-client/data/protos.json",
                "8B4CE6BB20E76C304EA2056C3CDFC449DD0F8FB8A1D92EFD52C1EB02B89059D8",
            ),
        ] {
            if authority
                .sources
                .get(path)
                .map(|source| source.sha256.as_str())
                != Some(hash)
            {
                return Err(TowerError::Contract);
            }
        }
        let commands: Vec<_> = ["11320", "11321", "11324"].into_iter().collect();
        for (exported, native) in [
            (&contract.protocols.send, &codec.schema.send),
            (&contract.protocols.recv, &codec.schema.recv),
        ] {
            if exported.keys().map(String::as_str).collect::<Vec<_>>() != commands {
                return Err(TowerError::Contract);
            }
            for key in &commands {
                let fields = native.get(*key).ok_or(TowerError::Contract)?;
                if !fields_equal(fields, &exported[*key]) {
                    return Err(TowerError::Contract);
                }
            }
        }
        Ok(Self {
            revision: contract.revision,
            contract_sha256: digest(raw.as_bytes()),
            free_attempts: 2,
            daily_goal: 3,
            first_buy_cost: FIRST_BUY_COST,
        })
    }

    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    pub(crate) fn contract_sha256(&self) -> &str {
        &self.contract_sha256
    }
}

#[derive(Clone, Debug)]
struct Fact {
    command: u16,
    sequence: u64,
    body_sha256: String,
    data: Value,
}

fn fact(codec: &Codec, packet: &Packet, command: u16) -> Result<Fact, TowerError> {
    if packet.command != command {
        return Err(TowerError::Packet);
    }
    let data = complete_native_packet(codec, packet).map_err(|_| TowerError::Packet)?;
    Ok(Fact {
        command,
        sequence: packet.sequence,
        body_sha256: digest(&packet.body),
        data: data.clone(),
    })
}

impl Fact {
    fn evidence(&self) -> Value {
        json!({
            "command": self.command, "sequence": self.sequence,
            "bodySha256": self.body_sha256, "data": self.data
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuotaReply {
    result: u8,
    msg: String,
    max_tower: u32,
    count: u32,
    buy_count: u32,
    award_list: Vec<AwardReply>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AwardReply {
    id: u32,
    status: u8,
}

#[derive(Clone, Debug)]
pub(crate) struct Quota {
    full: Fact,
    max_tower: u32,
    count: u8,
    buy_count: u8,
    awards: BTreeMap<u32, u8>,
}

impl Quota {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, TowerError> {
        let full = fact(codec, packet, 11320)?;
        let reply: QuotaReply =
            serde_json::from_value(full.data.clone()).map_err(|_| TowerError::Quota)?;
        if reply.result != 1 || reply.count > 5 || reply.buy_count > 3 {
            return Err(TowerError::Quota);
        }
        let mut awards = BTreeMap::new();
        for row in reply.award_list {
            if row.id == 0 || row.status > 2 || awards.insert(row.id, row.status).is_some() {
                return Err(TowerError::Quota);
            }
        }
        let _ = reply.msg;
        Ok(Self {
            full,
            max_tower: reply.max_tower,
            count: reply.count as u8,
            buy_count: reply.buy_count as u8,
            awards,
        })
    }

    pub(crate) fn count(&self) -> u8 {
        self.count
    }

    pub(crate) fn buy_count(&self) -> u8 {
        self.buy_count
    }

    fn same_protected(&self, other: &Self) -> bool {
        self.max_tower == other.max_tower && self.awards == other.awards
    }

    fn same_state(&self, other: &Self) -> bool {
        self.same_protected(other) && self.count == other.count && self.buy_count == other.buy_count
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ExtraReply {
    key: u8,
    value: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ProgressReply {
    id: i16,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
    ext_data: Vec<ExtraReply>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct QuestReply {
    id: u32,
    finish: u8,
    accept_time: u32,
    progress: Vec<ProgressReply>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DailyReply {
    quest_list: Vec<QuestReply>,
}

#[derive(Clone, Debug)]
pub(crate) struct DailyProgress {
    full: Fact,
    objective: QuestReply,
}

impl DailyProgress {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, TowerError> {
        let full = fact(codec, packet, 10400)?;
        let reply: DailyReply =
            serde_json::from_value(full.data.clone()).map_err(|_| TowerError::Daily)?;
        let mut seen = BTreeSet::new();
        let mut objective = None;
        for mut quest in reply.quest_list {
            if quest.id == 0 || !seen.insert(quest.id) {
                return Err(TowerError::Daily);
            }
            if quest.id != QUEST_ID {
                continue;
            }
            if quest.finish > 2 {
                return Err(TowerError::Daily);
            }
            let mut ids = BTreeSet::new();
            for progress in &mut quest.progress {
                let mut keys = BTreeSet::new();
                if progress.finish > 2
                    || !ids.insert(progress.id)
                    || progress.ext_data.iter().any(|row| !keys.insert(row.key))
                {
                    return Err(TowerError::Daily);
                }
                progress.ext_data.sort_by_key(|row| row.key);
            }
            quest.progress.sort_by_key(|progress| progress.id);
            if quest.progress.len() > 1
                || quest.progress.first().is_some_and(|progress| {
                    progress.target_val != DAILY_GOAL || progress.value > DAILY_GOAL
                })
                || quest.finish == 0
                    && (quest.progress.len() != 1
                        || quest.progress[0].value >= DAILY_GOAL
                        || quest.progress[0].finish != 0)
            {
                return Err(TowerError::Daily);
            }
            objective = Some(quest);
        }
        Ok(Self {
            full,
            objective: objective.ok_or(TowerError::Daily)?,
        })
    }

    pub(crate) fn remaining(&self) -> u8 {
        if self.objective.finish != 0 {
            0
        } else {
            (DAILY_GOAL - self.objective.progress[0].value) as u8
        }
    }

    fn pending_value(&self) -> Option<u8> {
        (self.objective.finish == 0).then(|| self.objective.progress[0].value as u8)
    }

    fn same_state(&self, other: &Self) -> bool {
        self.objective == other.objective
    }

    fn advanced_once(&self, other: &Self) -> bool {
        let (Some(before), Some(after)) = (
            self.objective.progress.first(),
            other.objective.progress.first(),
        ) else {
            return false;
        };
        if self.objective.finish != 0
            || self.objective.progress.len() != 1
            || other.objective.progress.len() != 1
            || self.objective.id != other.objective.id
            || self.objective.accept_time != other.objective.accept_time
            || before.id != after.id
            || before.target != after.target
            || before.target_val != DAILY_GOAL
            || after.target_val != DAILY_GOAL
            || before.ext_data != after.ext_data
            || before.value.checked_add(1) != Some(after.value)
        {
            return false;
        }
        if after.value < DAILY_GOAL {
            other.objective.finish == 0 && after.finish == 0
        } else {
            after.value == DAILY_GOAL
                && [1, 2].contains(&other.objective.finish)
                && [0, 1, 2].contains(&after.finish)
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CombatReply {
    is_in_combat: u8,
}

#[derive(Clone, Debug)]
pub(crate) struct CombatState {
    full: Fact,
    idle: bool,
}

impl CombatState {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, TowerError> {
        let full = fact(codec, packet, 20030)?;
        let reply: CombatReply =
            serde_json::from_value(full.data.clone()).map_err(|_| TowerError::Combat)?;
        if reply.is_in_combat > 1 {
            return Err(TowerError::Combat);
        }
        Ok(Self {
            full,
            idle: reply.is_in_combat == 0,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AckReply {
    result: u8,
    msg: String,
    count: u32,
    buy_count: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct TowerAck {
    full: Fact,
    result: u8,
    count: u8,
    buy_count: u8,
}

impl TowerAck {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, TowerError> {
        if ![11321, 11324].contains(&packet.command) {
            return Err(TowerError::Packet);
        }
        let full = fact(codec, packet, packet.command)?;
        let reply: AckReply =
            serde_json::from_value(full.data.clone()).map_err(|_| TowerError::Packet)?;
        if reply.count > 5 || reply.buy_count > 3 {
            return Err(TowerError::Packet);
        }
        let _ = reply.msg;
        Ok(Self {
            full,
            result: reply.result,
            count: reply.count as u8,
            buy_count: reply.buy_count as u8,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SelectedRole {
    rid: u32,
    server: String,
    name: String,
}

impl SelectedRole {
    fn from_selected(role: &Role) -> Result<Self, TowerError> {
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.trim().is_empty()
            || role.name.len() > 512
        {
            return Err(TowerError::Identity);
        }
        Ok(Self {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
        })
    }
}

/// The caller supplies actual retained frames, not reconstructed Value packets.
/// Packet has no session field: actor ownership remains an explicit missing gate.
pub(crate) struct TowerPackets<'a> {
    pub(crate) role: &'a Packet,
    pub(crate) quota: &'a Packet,
    pub(crate) daily: &'a Packet,
    pub(crate) combat: &'a Packet,
    pub(crate) wallet: &'a Packet,
    pub(crate) clock: &'a Packet,
}

#[derive(Clone, Debug)]
pub(crate) struct TowerInspection {
    nonce: SessionNonce,
    selected: SelectedRole,
    native_role: Fact,
    quota: Quota,
    daily: DailyProgress,
    combat: CombatState,
    full_wallet: Fact,
    gold: u32,
    red_gold: u32,
    clock: Fact,
    server_time: i64,
    original_day: i64,
}

impl TowerInspection {
    pub(crate) fn from_packets(
        codec: &Codec,
        selected: &Role,
        original_day: i64,
        wallet: &WalletSnapshot,
        packets: TowerPackets<'_>,
    ) -> Result<Self, TowerError> {
        let selected = SelectedRole::from_selected(selected)?;
        let native_role = fact(codec, packets.role, 10301)?;
        if native_role.data["rid"].as_u64() != Some(u64::from(selected.rid))
            || native_role.data["srv_id"].as_str() != Some(selected.server.as_str())
            || native_role.data["name"].as_str() != Some(selected.name.as_str())
        {
            return Err(TowerError::Identity);
        }
        let quota = Quota::from_packet(codec, packets.quota)?;
        let daily = DailyProgress::from_packet(codec, packets.daily)?;
        let combat = CombatState::from_packet(codec, packets.combat)?;
        let full_wallet = fact(codec, packets.wallet, 10302)?;
        if !crate::login::gateway::valid_assets(&full_wallet.data) {
            return Err(TowerError::Wallet);
        }
        let amount = |key: &str| {
            full_wallet.data[key]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or(TowerError::Wallet)
        };
        let gold = amount("gold")?;
        let red_gold = amount("red_gold")?;
        let wallet_values = wallet.values().ok_or(TowerError::Wallet)?;
        if wallet_values.full_baseline().sequence() != full_wallet.sequence
            || wallet_values.gold().observation().sequence() != full_wallet.sequence
            || wallet_values.red_gold().observation().sequence() != full_wallet.sequence
            || wallet_values.gold().value() != gold
            || wallet_values.red_gold().value() != red_gold
            || wallet
                .last_invalidation()
                .is_some_and(|invalid| invalid.observation().sequence() >= full_wallet.sequence)
        {
            return Err(TowerError::Wallet);
        }
        let clock = fact(codec, packets.clock, 1199)?;
        let server_time = clock.data["time"]
            .as_u64()
            .and_then(|time| i64::try_from(time).ok())
            .ok_or(TowerError::Day)?;
        if crate::spending::server_day(server_time).map_err(|_| TowerError::Day)? != original_day {
            return Err(TowerError::Day);
        }
        let cursors = [
            native_role.sequence,
            quota.full.sequence,
            daily.full.sequence,
            combat.full.sequence,
            full_wallet.sequence,
            clock.sequence,
        ];
        if cursors.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(TowerError::Window);
        }
        Ok(Self {
            nonce: wallet.session_nonce(),
            selected,
            native_role,
            quota,
            daily,
            combat,
            full_wallet,
            gold,
            red_gold,
            clock,
            server_time,
            original_day,
        })
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.clock.sequence
    }

    // Old daily receipts keep their original progress marker 0..2. Manual
    // sweeps use a disjoint native quota/buy-count marker, so a completed
    // daily objective neither limits the run nor collides across its sweeps.
    pub(crate) fn sweep_cycle(&self, options: &TowerOptions) -> Result<u8, TowerError> {
        if options.daily_only {
            self.daily.pending_value().ok_or(TowerError::Prefix)
        } else {
            8u8.checked_add(self.quota.buy_count.checked_mul(6).ok_or(TowerError::Prefix)?)
                .and_then(|value| value.checked_add(self.quota.count))
                .filter(|value| *value <= 31).ok_or(TowerError::Prefix)
        }
    }


    fn same_origin(&self, other: &Self) -> bool {
        self.nonce == other.nonce
            && self.selected == other.selected
            && self.original_day == other.original_day
            && self.server_time <= other.server_time
            && self.native_role.sequence <= other.native_role.sequence
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "sessionSha256": digest(format!("{:?}", self.nonce).as_bytes()),
            "serviceDay": self.original_day,
            "role10301": self.native_role.evidence(),
            "quota11320": self.quota.full.evidence(),
            "daily10400": self.daily.full.evidence(),
            "combat20030": self.combat.full.evidence(),
            "wallet10302": self.full_wallet.evidence(),
            "clock1199": self.clock.evidence(),
            "actorCoherenceEstablished": false,
            "grossWalletHistoryEstablished": false
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MissingAuthority {
    OriginalSettingsRevision,
    ActorOwnedContiguousHistory,
    FreshNativeRunScope,
    LegacyTowerReceiptAdmission,
    GrossDiamondEventWindow,
    TowerJournalTerminalProof,
    OriginalActorHandoff,
    CoupledTwentyDiamondFunding,
}

const SWEEP_GAPS: &[MissingAuthority] = &[
    MissingAuthority::OriginalSettingsRevision,
    MissingAuthority::ActorOwnedContiguousHistory,
    MissingAuthority::FreshNativeRunScope,
    MissingAuthority::LegacyTowerReceiptAdmission,
    MissingAuthority::GrossDiamondEventWindow,
    MissingAuthority::TowerJournalTerminalProof,
    MissingAuthority::OriginalActorHandoff,
];
const BUY_GAPS: &[MissingAuthority] = &[
    MissingAuthority::OriginalSettingsRevision,
    MissingAuthority::ActorOwnedContiguousHistory,
    MissingAuthority::FreshNativeRunScope,
    MissingAuthority::LegacyTowerReceiptAdmission,
    MissingAuthority::GrossDiamondEventWindow,
    MissingAuthority::TowerJournalTerminalProof,
    MissingAuthority::OriginalActorHandoff,
    MissingAuthority::CoupledTwentyDiamondFunding,
];

#[derive(Clone, Debug)]
struct PrefixAnchor {
    original: TowerInspection,
    options: TowerOptions,
    floor: u32,
}

/// Positive advancement is private to the engine consuming durable commit tokens.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConfirmedPrefix {
    done: u8,
    bought: u8,
    anchor: Option<PrefixAnchor>,
}

impl ConfirmedPrefix {
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    pub(crate) fn done(&self) -> u8 {
        self.done
    }

    pub(crate) fn bought(&self) -> u8 {
        self.bought
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IdleReason {
    ZeroRequested,
    DailyReadyOrClaimed,
    RequestedPrefixComplete,
    NoClearedFloor,
    NoFreeQuotaAndBuyingDisabled,
    FirstDailyPurchaseAlreadyUsed,
    InsufficientGold { required: u32, available: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlockReason {
    MissingInspection,
    InCombat,
    UnclearedTarget,
    RedCurrencyOrderUnestablished,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum PossibleStep {
    Sweep { floor: u32 },
    BuyFirst { gold: u32 },
    Idle,
    Blocked,
}

#[derive(Clone, Debug)]
pub(crate) struct TowerPreview {
    saved_options: TowerOptions,
    next: PossibleStep,
    reason: String,
    missing_authority: &'static [MissingAuthority],
}

impl TowerPreview {
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "savedOptions": self.saved_options.saved_values(),
            "possibleNext": self.next, "reason": self.reason,
            "missingAuthority": self.missing_authority,
            "mutationAuthorized": false, "taskCompleted": false
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Next {
    Idle(IdleReason),
    Preview(TowerPreview),
    Sweep(Box<PlannedSweep>),
    BuyFirst(Box<PlannedBuy>),
    Blocked(BlockReason),
}

pub(crate) struct TowerPlanner {
    rules: TowerRules,
    options: TowerOptions,
}

impl TowerPlanner {
    pub(crate) fn new(rules: TowerRules, options: TowerOptions) -> Self {
        Self { rules, options }
    }

    pub(crate) fn start(
        &self,
        inspection: &TowerInspection,
    ) -> Result<ConfirmedPrefix, TowerError> {
        let floor = self.target(inspection)?;
        Ok(ConfirmedPrefix {
            done: 0,
            bought: 0,
            anchor: Some(PrefixAnchor {
                original: inspection.clone(),
                options: self.options.clone(),
                floor,
            }),
        })
    }

    fn target(&self, inspection: &TowerInspection) -> Result<u32, TowerError> {
        let floor = if self.options.sweep_to == 0 {
            inspection.quota.max_tower
        } else {
            self.options.sweep_to
        };
        if floor > inspection.quota.max_tower {
            return Err(TowerError::Prefix);
        }
        Ok(floor)
    }

    fn validate_prefix(
        &self,
        inspection: &TowerInspection,
        prefix: &ConfirmedPrefix,
    ) -> Result<u32, TowerError> {
        if prefix.done > self.options.times
            || prefix.done > MAX_SWEEPS
            || prefix.bought > self.options.max_buy
            || prefix.bought > 1
        {
            return Err(TowerError::Prefix);
        }
        let Some(anchor) = &prefix.anchor else {
            if prefix.done != 0 || prefix.bought != 0 {
                return Err(TowerError::Prefix);
            }
            return self.target(inspection);
        };
        let original = &anchor.original;
        if anchor.options != self.options
            || !original.same_origin(inspection)
            || inspection.cursor() < original.cursor()
            || !original.quota.same_protected(&inspection.quota)
            || original.quota.buy_count.checked_add(prefix.bought)
                != Some(inspection.quota.buy_count)
            || original
                .quota
                .count
                .checked_add(prefix.bought)
                .and_then(|count| count.checked_sub(prefix.done))
                != Some(inspection.quota.count)
            || self.target(inspection)? != anchor.floor
        {
            return Err(TowerError::Prefix);
        }
        if !self.options.daily_only { return Ok(anchor.floor); }
        if prefix.done == 0 {
            if !original.daily.same_state(&inspection.daily) {
                return Err(TowerError::Prefix);
            }
        } else {
            let before = original.daily.objective.progress.first();
            let after = inspection.daily.objective.progress.first();
            let (Some(before), Some(after)) = (before, after) else {
                return Err(TowerError::Prefix);
            };
            if original.daily.objective.finish != 0
                || original.daily.objective.progress.len() != 1
                || inspection.daily.objective.progress.len() != 1
                || original.daily.objective.accept_time != inspection.daily.objective.accept_time
                || before.id != after.id
                || before.target != after.target
                || before.target_val != after.target_val
                || before.ext_data != after.ext_data
                || before.value.checked_add(u32::from(prefix.done)) != Some(after.value)
                || after.value > DAILY_GOAL
                || after.value < DAILY_GOAL
                    && (inspection.daily.objective.finish != 0 || after.finish != 0)
                || after.value == DAILY_GOAL && ![1, 2].contains(&inspection.daily.objective.finish)
            {
                return Err(TowerError::Prefix);
            }
        }
        Ok(anchor.floor)
    }

    fn next_observed(
        &self,
        inspection: &TowerInspection,
        prefix: &ConfirmedPrefix,
    ) -> Result<Next, TowerError> {
        if self.options.sweep_to > inspection.quota.max_tower {
            return Ok(Next::Blocked(BlockReason::UnclearedTarget));
        }
        let floor = self.validate_prefix(inspection, prefix)?;
        if prefix.done >= self.options.times {
            return Ok(Next::Idle(IdleReason::RequestedPrefixComplete));
        }
        if self.options.daily_only && inspection.daily.remaining() == 0 {
            return Ok(Next::Idle(IdleReason::DailyReadyOrClaimed));
        }
        if floor == 0 {
            return Ok(Next::Idle(IdleReason::NoClearedFloor));
        }
        if !inspection.combat.idle {
            return Ok(Next::Blocked(BlockReason::InCombat));
        }
        let action = PlannedAction {
            before: inspection.clone(),
            options: self.options.clone(),
            revision: self.rules.revision.clone(),
            floor,
        };
        if inspection.quota.count > 0 {
            return Ok(Next::Sweep(Box::new(PlannedSweep { action })));
        }
        if self.options.max_buy == 0 {
            return Ok(Next::Idle(IdleReason::NoFreeQuotaAndBuyingDisabled));
        }
        if inspection.quota.buy_count != 0 || prefix.bought != 0 {
            return Ok(Next::Idle(IdleReason::FirstDailyPurchaseAlreadyUsed));
        }
        if false && inspection.red_gold != 0 {
            return Ok(Next::Blocked(BlockReason::RedCurrencyOrderUnestablished));
        }
        let total_diamonds = u64::from(inspection.red_gold) + u64::from(inspection.gold);
        if total_diamonds < u64::from(self.rules.first_buy_cost) {
            return Ok(Next::Idle(IdleReason::InsufficientGold {
                required: self.rules.first_buy_cost,
                available: u32::try_from(total_diamonds).unwrap_or(u32::MAX),
            }));
        }
        Ok(Next::BuyFirst(Box::new(PlannedBuy { action })))
    }

    pub(crate) fn next(
        &self,
        inspection: Option<&TowerInspection>,
        prefix: &ConfirmedPrefix,
    ) -> Result<Next, TowerError> {
        if self.options.times == 0 {
            return Ok(Next::Idle(IdleReason::ZeroRequested));
        }
        let next = match inspection {
            Some(inspection) => self.next_observed(inspection, prefix)?,
            None => Next::Blocked(BlockReason::MissingInspection),
        };
        if !self.options.dry_run {
            return Ok(next);
        }
        let (possible, reason, gaps) = match &next {
            Next::Sweep(step) => (
                PossibleStep::Sweep {
                    floor: step.action.floor,
                },
                "positive native quota and pending daily".into(),
                SWEEP_GAPS,
            ),
            Next::BuyFirst(_) => (
                PossibleStep::BuyFirst {
                    gold: self.rules.first_buy_cost,
                },
                "only the first native purchase row is eligible".into(),
                BUY_GAPS,
            ),
            Next::Idle(reason) => (PossibleStep::Idle, format!("{reason:?}"), SWEEP_GAPS),
            Next::Blocked(reason) => (PossibleStep::Blocked, format!("{reason:?}"), SWEEP_GAPS),
            Next::Preview(_) => unreachable!(),
        };
        Ok(Next::Preview(TowerPreview {
            saved_options: self.options.clone(),
            next: possible,
            reason,
            missing_authority: gaps,
        }))
    }
}

#[derive(Clone, Debug)]
struct PlannedAction {
    before: TowerInspection,
    options: TowerOptions,
    revision: String,
    floor: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct PlannedSweep {
    action: PlannedAction,
}

#[derive(Clone, Debug)]
pub(crate) struct PlannedBuy {
    action: PlannedAction,
}

#[derive(Clone, Debug)]
pub(crate) struct RequestPreview {
    command: u16,
    values: Value,
    body: Vec<u8>,
}

impl RequestPreview {
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "command": self.command, "values": self.values,
            "bodySha256": digest(&self.body), "mutationAuthorized": false
        })
    }
}

fn request(codec: &Codec, command: u16, values: Value) -> Result<RequestPreview, TowerError> {
    let body = codec
        .encode(command, &values)
        .map_err(|_| TowerError::Packet)?;
    Ok(RequestPreview {
        command,
        values,
        body,
    })
}

#[expect(
    clippy::enum_variant_names,
    reason = "Retain the frozen serialized diagnostic outcome names."
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProposedOutcome {
    SweepObserved,
    FirstPurchaseObserved,
    RejectionObserved,
}

#[derive(Clone, Debug)]
pub(crate) struct ProposedPostState {
    outcome: ProposedOutcome,
    request: RequestPreview,
    wire_cursor: u64,
    ack: Fact,
    before: TowerInspection,
    after: TowerInspection,
    revision: String,
    options: TowerOptions,
    expected_gold_debit: u32,
    missing_authority: &'static [MissingAuthority],
}

impl ProposedPostState {
    pub(crate) fn missing_authority(&self) -> &'static [MissingAuthority] {
        self.missing_authority
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "proposedOutcome": self.outcome,
            "request": self.request.evidence(), "wireCursor": self.wire_cursor,
            "ack": self.ack.evidence(), "before": self.before.evidence(),
            "after": self.after.evidence(), "contractRevision": self.revision,
            "originalOptions": self.options.saved_values(),
            "expectedGrossGoldDebit": self.expected_gold_debit,
            "walletEndpointsMatch": true, "grossWalletHistoryEstablished": false,
            "exactItemLootEstablished": false, "settlementAuthorized": false,
            "missingAuthority": self.missing_authority()
        })
    }
}

impl PlannedAction {
    fn post_window(
        &self,
        expected: &RequestPreview,
        handed_off: &RequestPreview,
        wire_cursor: u64,
        ack: &TowerAck,
        after: &TowerInspection,
    ) -> Result<(), TowerError> {
        if expected.command != handed_off.command
            || expected.values != handed_off.values
            || expected.body != handed_off.body
            || ack.full.command != expected.command
            || !self.before.same_origin(after)
            || self.before.cursor() > wire_cursor
            || wire_cursor >= ack.full.sequence
            || after.quota.full.sequence <= ack.full.sequence
            || after.daily.full.sequence <= ack.full.sequence
            || after.combat.full.sequence <= ack.full.sequence
            || after.full_wallet.sequence <= ack.full.sequence
            || after.clock.sequence <= ack.full.sequence
            || !after.combat.idle
            || !self.before.quota.same_protected(&after.quota)
        {
            return Err(TowerError::PostState);
        }
        Ok(())
    }

    fn proposal(
        &self,
        outcome: ProposedOutcome,
        request: RequestPreview,
        wire_cursor: u64,
        ack: &TowerAck,
        after: &TowerInspection,
        settlement: (u32, &'static [MissingAuthority]),
    ) -> ProposedPostState {
        let (expected_gold_debit, missing_authority) = settlement;
        ProposedPostState {
            outcome,
            request,
            wire_cursor,
            ack: ack.full.clone(),
            before: self.before.clone(),
            after: after.clone(),
            revision: self.revision.clone(),
            options: self.options.clone(),
            expected_gold_debit,
            missing_authority,
        }
    }

    fn rejected_unchanged(
        &self,
        ack: &TowerAck,
        after: &TowerInspection,
    ) -> Result<(), TowerError> {
        if ack.count != self.before.quota.count
            || ack.buy_count != self.before.quota.buy_count
            || !self.before.quota.same_state(&after.quota)
            || !self.before.daily.same_state(&after.daily)
            || self.before.gold != after.gold
            || self.before.red_gold != after.red_gold
        {
            return Err(TowerError::PostState);
        }
        Ok(())
    }
}

impl PlannedSweep {
    pub(crate) fn missing_authority(&self) -> &'static [MissingAuthority] {
        SWEEP_GAPS
    }

    pub(crate) fn request_preview(&self, codec: &Codec) -> Result<RequestPreview, TowerError> {
        request(codec, 11324, json!({"tower": self.action.floor}))
    }

    pub(crate) fn check_post(
        &self,
        codec: &Codec,
        handed_off: &RequestPreview,
        wire_cursor: u64,
        ack: &TowerAck,
        after: &TowerInspection,
    ) -> Result<ProposedPostState, TowerError> {
        let expected = self.request_preview(codec)?;
        self.action
            .post_window(&expected, handed_off, wire_cursor, ack, after)?;
        let before = &self.action.before;
        let outcome = match ack.result {
            0 => {
                self.action.rejected_unchanged(ack, after)?;
                ProposedOutcome::RejectionObserved
            }
            1 => {
                if before.quota.count == 0
                    || before.quota.count.checked_sub(1) != Some(ack.count)
                    || ack.buy_count != before.quota.buy_count
                    || after.quota.count != ack.count
                    || after.quota.buy_count != ack.buy_count
                    || self.action.options.daily_only && !before.daily.advanced_once(&after.daily)
                    || before.gold != after.gold
                    || before.red_gold != after.red_gold
                {
                    return Err(TowerError::PostState);
                }
                ProposedOutcome::SweepObserved
            }
            _ => return Err(TowerError::UnknownResult),
        };
        Ok(self
            .action
            .proposal(outcome, expected, wire_cursor, ack, after, (0, SWEEP_GAPS)))
    }
}

impl PlannedBuy {
    pub(crate) fn missing_authority(&self) -> &'static [MissingAuthority] {
        BUY_GAPS
    }

    pub(crate) fn request_preview(&self, codec: &Codec) -> Result<RequestPreview, TowerError> {
        request(codec, 11321, json!({}))
    }

    pub(crate) fn check_post(
        &self,
        codec: &Codec,
        handed_off: &RequestPreview,
        wire_cursor: u64,
        ack: &TowerAck,
        after: &TowerInspection,
    ) -> Result<ProposedPostState, TowerError> {
        let expected = self.request_preview(codec)?;
        self.action
            .post_window(&expected, handed_off, wire_cursor, ack, after)?;
        let before = &self.action.before;
        let (outcome, expected_debit) = match ack.result {
            0 => {
                self.action.rejected_unchanged(ack, after)?;
                (ProposedOutcome::RejectionObserved, 0)
            }
            1 => {
                let before_total = u64::from(before.red_gold) + u64::from(before.gold);
                let after_total = u64::from(after.red_gold) + u64::from(after.gold);
                if before.quota.count != 0
                    || before.quota.buy_count != 0
                    || after.red_gold > before.red_gold
                    || self.action.options.daily_only && before.daily.pending_value().is_none()
                    || self.action.options.max_buy != 1
                    || ack.count != 1
                    || ack.buy_count != 1
                    || after.quota.count != 1
                    || after.quota.buy_count != 1
                    || !before.daily.same_state(&after.daily)
                    || before_total.checked_sub(u64::from(FIRST_BUY_COST)) != Some(after_total)
                    || after.gold > before.gold
                {
                    return Err(TowerError::PostState);
                }
                (ProposedOutcome::FirstPurchaseObserved, FIRST_BUY_COST)
            }
            _ => return Err(TowerError::UnknownResult),
        };
        Ok(self.action.proposal(
            outcome,
            expected,
            wire_cursor,
            ack,
            after,
            (expected_debit, BUY_GAPS),
        ))
    }
}

#[cfg(test)]
#[path = "tower_tests.rs"]
mod tests;

#[path = "tower_native.rs"]
pub(crate) mod native;

#[path = "tower_engine.rs"]
pub(crate) mod engine;
