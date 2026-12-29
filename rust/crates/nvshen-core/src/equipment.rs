//! Pure one-root equipment proposals, not consuming or settlement authority.
use crate::{
    assets::{CoinSnapshot, SessionNonce},
    codec::{Codec, Field},
    economic_options::{EquipmentOptions, EquipmentSelection, ValidatedEquipmentRoots},
    economic_resources::{
        complete_native_packet, observe_equipment_delta, observe_exact_coin_decrease,
    },
    equipment_planner::{EquipmentContract, NativeDaily, NativeLevel, NativePreview},
    inventory::EquipmentInspection,
    login::gateway::Role,
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use thiserror::Error;

const CONTRACT: &str = include_str!("../../../data/equipment-contract.json");
const ECONOMIC_RULES: &str = include_str!("../../../data/economic-rules.json");
const CONTRACT_SHA256: &str = "29F15A58081893F33FB967BCD62544DC32864B08CCC377FBFA480A2977D19F2B";
const ECONOMIC_RULES_SHA256: &str =
    "E34ECE9491F87FDC83186669ED868B67453C9B9D70D572F7114A6041F9F81AC7";
const PROTOCOL_SHA256: &str = "B52C146051A71223A7D6C0E1AF17D9C2FF4C09019838ED4D88FE4F9D09A0EE36";
const QUEST_ID: u32 = 90024;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum EquipmentError {
    #[error("the pinned native equipment contract is invalid")]
    Contract,
    #[error("invalid original saved equipment options: {0}")]
    Options(String),
    #[error("the native equipment packet is incomplete or inconsistent")]
    Packet,
    #[error("the selected role or original session changed")]
    Identity,
    #[error("the native clock or original service day changed")]
    Day,
    #[error("the native observation window is incomplete or out of order")]
    Window,
    #[error("the current full native wallet is missing or inconsistent")]
    Wallet,
    #[error("the native equipment daily objective is invalid")]
    Daily,
    #[error("the native level does not unlock the forge and daily objective")]
    Level,
    #[error("the native inventory or material eligibility is invalid")]
    Inventory,
    #[error("the original ordered native preview prefix does not match")]
    Preview,
    #[error("the original request, ACK or independent post-state does not match")]
    PostState,
    #[error("the acknowledgement has an unsupported result")]
    UnknownResult,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}

fn exact_keys(value: &Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    })
}

fn fields_equal(fields: &[Field], exported: &Value) -> bool {
    exported.as_array().is_some_and(|rows| {
        fields.len() == rows.len()
            && fields.iter().zip(rows).all(|(field, row)| {
                exact_keys(
                    row,
                    if field.kind == "array" {
                        &["name", "type", "fields"]
                    } else {
                        &["name", "type"]
                    },
                ) && row["name"].as_str() == Some(field.name.as_str())
                    && row["type"].as_str() == Some(field.kind.as_str())
                    && if field.kind == "array" {
                        fields_equal(&field.fields, &row["fields"])
                    } else {
                        field.fields.is_empty()
                    }
            })
    })
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct RootRecipe {
    id: u32,
    group: u8,
    #[serde(rename = "type")]
    kind: u8,
    material: u32,
    quantity: u32,
    coin: u32,
    next: u32,
    name: String,
    #[serde(rename = "materialName")]
    material_name: String,
}

pub(crate) struct EquipmentRules {
    original: EquipmentContract,
    roots: BTreeMap<u32, RootRecipe>,
    revision: String,
}

impl EquipmentRules {
    pub(crate) fn bundled() -> Result<Self, EquipmentError> {
        let codec = Codec::new(crate::PROTOCOL).map_err(|_| EquipmentError::Contract)?;
        Self::from_export(CONTRACT, &codec)
    }

    fn from_export(source: &str, codec: &Codec) -> Result<Self, EquipmentError> {
        if digest(source.as_bytes()) != CONTRACT_SHA256 {
            return Err(EquipmentError::Contract);
        }
        let value = serde_json::from_str(source).map_err(|_| EquipmentError::Contract)?;
        Self::from_document(&value, codec)
    }

    fn from_document(value: &Value, codec: &Codec) -> Result<Self, EquipmentError> {
        if digest(ECONOMIC_RULES.as_bytes()) != ECONOMIC_RULES_SHA256
            || digest(crate::PROTOCOL.as_bytes()) != PROTOCOL_SHA256
            || !exact_keys(
                value,
                &[
                    "schema",
                    "kind",
                    "revision",
                    "sourceEconomicRulesSha256",
                    "sourceProtocolSha256",
                    "equipment",
                    "daily",
                    "protocols",
                    "sources",
                    "proposal",
                ],
            )
            || value["schema"].as_u64() != Some(1)
            || value["kind"] != "equipment-single-root-pure-proposal"
            || value["sourceEconomicRulesSha256"] != ECONOMIC_RULES_SHA256
            || value["sourceProtocolSha256"] != PROTOCOL_SHA256
        {
            return Err(EquipmentError::Contract);
        }
        let original = EquipmentContract::bundled().map_err(|_| EquipmentError::Contract)?;
        let exported: Value =
            serde_json::from_str(ECONOMIC_RULES).map_err(|_| EquipmentError::Contract)?;
        let equipment = &value["equipment"];
        if value["revision"].as_str() != Some(original.revision())
            || !exact_keys(
                equipment,
                &[
                    "recipeCount",
                    "rootSelection",
                    "higherTierFallback",
                    "maximumItems",
                    "composeCommand",
                    "previewCommand",
                    "prohibitedCommands",
                    "previewCost",
                    "coinAssetId",
                    "coinLabel",
                    "forgeLevel",
                    "roots",
                ],
            )
            || equipment["recipeCount"].as_u64() != Some(64)
            || original.recipe_count() != 64
            || equipment["rootSelection"] != "chain-roots-only-ordered-by-configured-coin-then-id"
            || equipment["higherTierFallback"] != false
            || equipment["maximumItems"].as_u64() != Some(1)
            || equipment["composeCommand"].as_u64() != Some(11080)
            || equipment["previewCommand"].as_u64() != Some(11079)
            || equipment["prohibitedCommands"] != json!([11081, 10406])
            || equipment["previewCost"] != "available-batch-total-not-single-item-price"
            || equipment["coinAssetId"].as_u64() != Some(1)
            || equipment["coinLabel"] != "coin"
            || equipment["forgeLevel"].as_u64() != Some(u64::from(original.forge_level()))
            || value["daily"]
                != json!({
                    "id":QUEST_ID, "level":original.quest_level(),
                    "name":exported["quests"]["90024"]["name"],
                    "event":"evt_equipment_compound", "rawTarget":0, "targetVal":1,
                    "submitQuest":false
                })
        {
            return Err(EquipmentError::Contract);
        }
        let rows: Vec<RootRecipe> = serde_json::from_value(equipment["roots"].clone())
            .map_err(|_| EquipmentError::Contract)?;
        let original_rows = exported["equipment"]["recipes"]
            .as_array()
            .ok_or(EquipmentError::Contract)?;
        if rows.len() != 4
            || rows.iter().map(|row| row.id).collect::<Vec<_>>() != original.roots()
            || rows.iter().any(|row| {
                row.coin != 1056
                    || row.quantity != 3
                    || !original_rows.iter().any(|original_row| {
                        serde_json::to_value(row).ok().as_ref() == Some(original_row)
                    })
            })
        {
            return Err(EquipmentError::Contract);
        }
        if !exact_keys(&value["protocols"], &["send", "recv"])
            || !exact_keys(&value["protocols"]["send"], &["11079", "11080", "11081"])
            || !exact_keys(
                &value["protocols"]["recv"],
                &["1199", "11079", "11080", "11081"],
            )
        {
            return Err(EquipmentError::Contract);
        }
        for (direction, commands) in [
            ("send", &[11079_u16, 11080, 11081][..]),
            ("recv", &[1199_u16, 11079, 11080, 11081][..]),
        ] {
            for command in commands {
                let key = command.to_string();
                let schema = if direction == "send" {
                    &codec.schema.send
                } else {
                    &codec.schema.recv
                };
                let fields = schema.get(&key).ok_or(EquipmentError::Contract)?;
                if !fields_equal(fields, &value["protocols"][direction][&key]) {
                    return Err(EquipmentError::Contract);
                }
            }
        }
        let source_pins = [
            (
                "bot/equipment_runtime.py",
                10496,
                "24071DE1CC694F1F9187BE8F8382C1628E471B2EF9E15803A712B3230969A184",
            ),
            (
                "bot/daily_fixes.py",
                58192,
                "AC872A0B41DA8D7830EA208D1E3B7F4ABB34F2455D5F9089EF800A2D3599B4A7",
            ),
            (
                "bot/fast_runner.py",
                25541,
                "7FAE6024FEE5ACC34CD087EB8D2413379FF512CAA27A067ECEEBA9359594B152",
            ),
            (
                "bot/task_config.py",
                90139,
                "4B1F3CC0F06D3B0AC51FA041D7F8F5712B04B7A3445FCC007802678868E271B5",
            ),
            (
                "src_lua/config/partner_eqm_data.lua",
                51411,
                "928E531373F4312D724D128E5AFDF49984194B5D10EA3EBBACC21FACB317D585",
            ),
            (
                "src_lua/config/item_data2.lua",
                16916,
                "5A503120C0FBFC4CC56B2D02E30C60AAD4674AF46EC6DF8755E604E0684E82DD",
            ),
            (
                "src_lua/game/forgehouse/forgehouse_controller.lua",
                3811,
                "58E12D4CF564026C9629456C36300817C62305160B40846B5BA60457009C9590",
            ),
            ("tauri-client/data/protos.json", 542985, PROTOCOL_SHA256),
        ];
        if value["sources"].as_object().map(Map::len) != Some(source_pins.len())
            || source_pins.iter().any(|(path, bytes, hash)| {
                value["sources"][*path] != json!({"bytes":bytes, "sha256":hash})
            })
            || value["proposal"]
                != json!({
                    "mutationAuthorized":false, "settlementAuthorized":false,
                    "inventoryCompleteness":"quiet-window-only",
                    "actualPythonCoinPostcheck":false,
                    "independentCoinPostcheckRequired":true,
                    "missingAuthority":MISSING_AUTHORITY
                })
        {
            return Err(EquipmentError::Contract);
        }
        Ok(Self {
            revision: original.revision().into(),
            original,
            roots: rows.into_iter().map(|row| (row.id, row)).collect(),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EquipmentSaved {
    options: EquipmentOptions,
    original: Value,
}

impl EquipmentSaved {
    pub(crate) fn parse(row: Option<&Value>) -> Result<Self, EquipmentError> {
        let roots = ValidatedEquipmentRoots::bundled().map_err(EquipmentError::Options)?;
        Ok(Self {
            options: EquipmentOptions::parse(row, &roots).map_err(EquipmentError::Options)?,
            original: row.cloned().unwrap_or_else(|| json!({})),
        })
    }

    pub(crate) fn canonical(rows: &Value) -> Result<Self, EquipmentError> {
        let rows = rows
            .as_object()
            .ok_or_else(|| EquipmentError::Options("rows".into()))?;
        Self::parse(rows.get("equipmake"))
    }

    pub(crate) fn fast_alias(rows: &Value) -> Result<Self, EquipmentError> {
        let rows = rows
            .as_object()
            .ok_or_else(|| EquipmentError::Options("rows".into()))?;
        let mut merged = Map::new();
        for key in ["fx_equip", "equipmake"] {
            if let Some(value) = rows.get(key) {
                let row = value
                    .as_object()
                    .ok_or_else(|| EquipmentError::Options(key.into()))?;
                merged.extend(row.clone());
            }
        }
        Self::parse(Some(&Value::Object(merged)))
    }

    fn evidence(&self) -> Value {
        json!({
            "originalRow":self.original,
            "effective":{
                "base_id":self.options.requested_base_id(),
                "num":self.options.num(), "times":self.options.times(),
                "dry_run":self.options.dry_run(), "one_key":self.options.one_key()
            },
            "settingsRevisionEstablished":false
        })
    }
}

#[derive(Clone, Debug)]
struct Fact {
    command: u16,
    sequence: u64,
    body_sha256: String,
    data: Value,
}

fn fact(codec: &Codec, packet: &Packet, command: u16) -> Result<Fact, EquipmentError> {
    if packet.command != command {
        return Err(EquipmentError::Packet);
    }
    let data = complete_native_packet(codec, packet).map_err(|_| EquipmentError::Packet)?;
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
            "command":self.command, "sequence":self.sequence,
            "bodySha256":self.body_sha256, "data":self.data
        })
    }
}

fn daily_objective(daily: &NativeDaily) -> Result<Value, EquipmentError> {
    let row = daily.fact().data()["quest_list"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["id"].as_u64() == Some(u64::from(QUEST_ID)))
        })
        .ok_or(EquipmentError::Daily)?;
    let progress = row["progress"].as_array().ok_or(EquipmentError::Daily)?;
    if progress.len() > 1
        || progress.first().is_some_and(|item| {
            item["target"].as_u64() != Some(0)
                || item["target_val"].as_u64() != Some(1)
                || item["value"].as_u64().is_none_or(|value| value > 1)
        })
        || if daily.finish() == 0 {
            progress.len() != 1
                || progress[0]["finish"].as_u64() != Some(0)
                || progress[0]["value"].as_u64() != Some(0)
        } else {
            progress
                .first()
                .is_some_and(|item| item["value"].as_u64() != Some(1))
        }
    {
        return Err(EquipmentError::Daily);
    }
    Ok(row.clone())
}

pub(crate) struct EquipmentPackets<'a> {
    pub(crate) role: &'a Packet,
    pub(crate) daily: &'a Packet,
    pub(crate) wallet: &'a Packet,
    pub(crate) clock: &'a Packet,
    pub(crate) after_bag: &'a [Packet],
}

#[derive(Debug)]
pub(crate) struct EquipmentInspectionView {
    nonce: SessionNonce,
    selected: Role,
    original_day: i64,
    native_role: Fact,
    native_daily: Fact,
    level: NativeLevel,
    daily: NativeDaily,
    objective: Value,
    bag: EquipmentInspection,
    coin: CoinSnapshot,
    full_wallet: Fact,
    clock: Fact,
    after_bag: Vec<Fact>,
    server_time: i64,
}

impl EquipmentInspectionView {
    pub(crate) fn from_packets(
        codec: &Codec,
        selected: &Role,
        original_day: i64,
        bag: EquipmentInspection,
        coin: &CoinSnapshot,
        packets: EquipmentPackets<'_>,
    ) -> Result<Self, EquipmentError> {
        if selected.rid == 0
            || selected.name.trim().is_empty()
            || selected.name.len() > 512
            || !crate::login::directory::valid_server_id(&selected.server_id)
        {
            return Err(EquipmentError::Identity);
        }
        let native_role = fact(codec, packets.role, 10301)?;
        let level = NativeLevel::parse(codec, packets.role, selected)
            .map_err(|_| EquipmentError::Identity)?;
        let native_daily = fact(codec, packets.daily, 10400)?;
        let daily = NativeDaily::parse(codec, packets.daily).map_err(|_| EquipmentError::Daily)?;
        let objective = daily_objective(&daily)?;
        let full_wallet = fact(codec, packets.wallet, 10302)?;
        let clock = fact(codec, packets.clock, 1199)?;
        let server_time = clock.data["time"]
            .as_u64()
            .and_then(|time| i64::try_from(time).ok())
            .ok_or(EquipmentError::Day)?;
        if crate::spending::server_day(server_time).map_err(|_| EquipmentError::Day)?
            != original_day
        {
            return Err(EquipmentError::Day);
        }
        if bag.nonce() != coin.session_nonce() {
            return Err(EquipmentError::Identity);
        }
        if native_role.sequence >= native_daily.sequence
            || native_daily.sequence > bag.request_cursor()
            || bag.end_cursor() >= full_wallet.sequence
            || full_wallet.sequence.checked_add(1) != Some(clock.sequence)
            || coin.cursor() != clock.sequence
        {
            return Err(EquipmentError::Window);
        }
        let after_bag = packets
            .after_bag
            .iter()
            .map(|packet| fact(codec, packet, packet.command))
            .collect::<Result<Vec<_>, _>>()?;
        bag.check_current(bag.nonce(), clock.sequence, bag.epoch(), packets.after_bag)
            .map_err(|_| EquipmentError::Window)?;
        if packets.after_bag.last().is_none_or(|last| {
            last.sequence != packets.clock.sequence
                || last.body != packets.clock.body
                || last.command != 1199
        }) || !packets.after_bag.iter().any(|packet| {
            packet.sequence == full_wallet.sequence
                && packet.command == 10302
                && packet.body == packets.wallet.body
        }) {
            return Err(EquipmentError::Window);
        }
        let values = coin.values().ok_or(EquipmentError::Wallet)?;
        let wallet_coin = full_wallet.data["coin"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or(EquipmentError::Wallet)?;
        let fields = codec
            .schema
            .recv
            .get("10302")
            .ok_or(EquipmentError::Wallet)?;
        if !crate::login::gateway::valid_assets(&full_wallet.data)
            || full_wallet.data.as_object().map(Map::len) != Some(fields.len())
            || fields
                .iter()
                .any(|field| full_wallet.data.get(&field.name).is_none())
            || full_wallet.data["lev"].as_u64() != Some(u64::from(level.level()))
            || values.full_baseline().sequence() != full_wallet.sequence
            || values.coin().observation().sequence() != full_wallet.sequence
            || values.coin().value() != wallet_coin
            || coin
                .last_invalidation()
                .is_some_and(|invalid| invalid.observation().sequence() >= full_wallet.sequence)
        {
            return Err(EquipmentError::Wallet);
        }
        Ok(Self {
            nonce: bag.nonce(),
            selected: selected.clone(),
            original_day,
            native_role,
            native_daily,
            level,
            daily,
            objective,
            bag,
            coin: coin.clone(),
            full_wallet,
            clock,
            after_bag,
            server_time,
        })
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.clock.sequence
    }

    fn coin_amount(&self) -> u32 {
        self.coin
            .values()
            .expect("validated full native coin")
            .coin()
            .value()
    }

    fn same_origin(&self, other: &Self) -> bool {
        self.nonce == other.nonce
            && self.selected.rid == other.selected.rid
            && self.selected.server_id == other.selected.server_id
            && self.selected.name == other.selected.name
            && self.level.level() == other.level.level()
            && self.original_day == other.original_day
            && self.server_time <= other.server_time
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "sessionSha256":digest(format!("{:?}", self.nonce).as_bytes()),
            "serviceDay":self.original_day,
            "role10301":self.native_role.evidence(),
            "daily10400":self.native_daily.evidence(),
            "bag":{
                "requestCursor":self.bag.request_cursor(), "endCursor":self.bag.end_cursor(),
                "epoch":self.bag.epoch(), "volume":self.bag.header().volume(),
                "openTimes":self.bag.header().open_times(),
                "packets":self.bag.packets().iter().map(|packet| json!({
                    "command":packet.command(), "sequence":packet.cursor(),
                    "bodySha256":packet.body_sha256()
                })).collect::<Vec<_>>(),
                "instances":self.bag.instances(), "completeness":"quiet-window-only"
            },
            "wallet10302":self.full_wallet.evidence(),
            "clock1199":self.clock.evidence(),
            "afterBagFrames":self.after_bag.iter().map(Fact::evidence).collect::<Vec<_>>(),
            "actorCoherenceEstablished":false
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EquipmentPreview {
    full: Fact,
    root: u32,
    ready: bool,
    batch_coin: u32,
    capacity: u16,
}

impl EquipmentPreview {
    pub(crate) fn from_packet(
        codec: &Codec,
        packet: &Packet,
        requested_root: u32,
        rules: &EquipmentRules,
    ) -> Result<Self, EquipmentError> {
        let full = fact(codec, packet, 11079)?;
        let native = NativePreview::parse(codec, packet, requested_root, &rules.original)
            .map_err(|_| EquipmentError::Preview)?;
        Ok(Self {
            full,
            root: requested_root,
            ready: native.ready(),
            batch_coin: native.batch_coin(),
            capacity: native.selected_capacity(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MissingAuthority {
    OriginalSettingsRevision,
    ActorOwnedContiguousHistory,
    FreshNativeRunScope,
    CompleteEquipmentInventory,
    NativeInstanceEligibility,
    OriginalActorHandoff,
    GrossCoinLedgerWindow,
    EquipmentJournalTerminalProof,
}

const MISSING_AUTHORITY: &[MissingAuthority] = &[
    MissingAuthority::OriginalSettingsRevision,
    MissingAuthority::ActorOwnedContiguousHistory,
    MissingAuthority::FreshNativeRunScope,
    MissingAuthority::CompleteEquipmentInventory,
    MissingAuthority::NativeInstanceEligibility,
    MissingAuthority::OriginalActorHandoff,
    MissingAuthority::GrossCoinLedgerWindow,
    MissingAuthority::EquipmentJournalTerminalProof,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdleReason {
    Disabled,
    DailyReady,
    InsufficientResources,
    PreviewUnavailable,
}

#[derive(Clone, Debug)]
pub(crate) struct EquipmentPreviewPlan {
    recipe: RootRecipe,
    revision: String,
    saved: EquipmentSaved,
    previews: Vec<Fact>,
    batch_coin: u32,
    capacity: u16,
}

impl EquipmentPreviewPlan {
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "recipe":self.recipe, "contractRevision":self.revision,
            "originalOptions":self.saved.evidence(),
            "orderedPreviews":self.previews.iter().map(Fact::evidence).collect::<Vec<_>>(),
            "previewBatchCoin":self.batch_coin, "previewCapacity":self.capacity,
            "plannedItems":1, "configuredSingleCoin":self.recipe.coin,
            "mutationAuthorized":false, "missingAuthority":MISSING_AUTHORITY
        })
    }
}

#[derive(Debug)]
pub(crate) enum Next<'a> {
    Idle(IdleReason),
    AwaitPreview(u32),
    ReadOnly(EquipmentPreviewPlan),
    Compose(PlannedCompose<'a>),
}

pub(crate) struct EquipmentPlanner {
    rules: EquipmentRules,
    saved: EquipmentSaved,
}

impl EquipmentPlanner {
    pub(crate) fn new(rules: EquipmentRules, saved: EquipmentSaved) -> Self {
        Self { rules, saved }
    }

    pub(crate) fn initial_read_required(&self) -> bool {
        !self.saved.options.is_idle_before_reads()
    }

    pub(crate) fn plan<'a>(
        &self,
        before: Option<&'a EquipmentInspectionView>,
        previews: &[EquipmentPreview],
    ) -> Result<Next<'a>, EquipmentError> {
        if !self.initial_read_required() {
            return Ok(Next::Idle(IdleReason::Disabled));
        }
        let before = before.ok_or(EquipmentError::Window)?;
        if self.saved.options.contract_revision() != self.rules.revision {
            return Err(EquipmentError::Contract);
        }
        if before.level.level() < self.rules.original.forge_level()
            || before.level.level() < self.rules.original.quest_level()
        {
            return Err(EquipmentError::Level);
        }
        if before.daily.ready() && !self.saved.options.dry_run() {
            return Ok(Next::Idle(IdleReason::DailyReady));
        }
        let roots = match self.saved.options.selection() {
            EquipmentSelection::Disabled => Vec::new(),
            EquipmentSelection::Automatic => self.rules.original.roots(),
            EquipmentSelection::Root(root) => vec![root.id()],
        };
        let mut candidates = Vec::new();
        for root in roots {
            let recipe = &self.rules.roots[&root];
            let material_count = before
                .bag
                .instances()
                .values()
                .filter(|item| item.base_id() == recipe.material)
                .try_fold(0_u64, |total, item| {
                    total.checked_add(u64::from(item.quantity()))
                })
                .ok_or(EquipmentError::Inventory)?;
            if material_count >= u64::from(recipe.quantity) && before.coin_amount() >= recipe.coin {
                if before.bag.instances().values().any(|item| {
                    item.base_id() == recipe.material
                        && item.quantity() > 0
                        && item.has_expiration_metadata()
                }) {
                    return Err(EquipmentError::Inventory);
                }
                candidates.push(root);
            }
        }
        if candidates.is_empty() {
            return if previews.is_empty() {
                Ok(Next::Idle(IdleReason::InsufficientResources))
            } else {
                Err(EquipmentError::Preview)
            };
        }
        if previews.len() > candidates.len() {
            return Err(EquipmentError::Preview);
        }
        let mut cursor = before.cursor();
        for (index, preview) in previews.iter().enumerate() {
            if preview.root != candidates[index] || preview.full.sequence <= cursor {
                return Err(EquipmentError::Preview);
            }
            cursor = preview.full.sequence;
            if preview.ready {
                if index + 1 != previews.len() {
                    return Err(EquipmentError::Preview);
                }
                let plan = EquipmentPreviewPlan {
                    recipe: self.rules.roots[&preview.root].clone(),
                    revision: self.rules.revision.clone(),
                    saved: self.saved.clone(),
                    previews: previews
                        .iter()
                        .map(|preview| preview.full.clone())
                        .collect(),
                    batch_coin: preview.batch_coin,
                    capacity: preview.capacity,
                };
                return if self.saved.options.dry_run() {
                    Ok(Next::ReadOnly(plan))
                } else {
                    Ok(Next::Compose(PlannedCompose { before, plan }))
                };
            }
        }
        Ok(if let Some(root) = candidates.get(previews.len()) {
            Next::AwaitPreview(*root)
        } else {
            Next::Idle(IdleReason::PreviewUnavailable)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RequestPreview {
    command: u16,
    values: Value,
    body: Vec<u8>,
}

impl RequestPreview {
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "command":self.command, "values":self.values,
            "bodySha256":digest(&self.body), "mutationAuthorized":false
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AckReply {
    result: u8,
    msg: String,
}

#[derive(Clone, Debug)]
pub(crate) struct EquipmentAck {
    full: Fact,
    result: u8,
}

impl EquipmentAck {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, EquipmentError> {
        let full = fact(codec, packet, 11080)?;
        let reply: AckReply =
            serde_json::from_value(full.data.clone()).map_err(|_| EquipmentError::Packet)?;
        let _ = reply.msg;
        Ok(Self {
            full,
            result: reply.result,
        })
    }
}

#[derive(Debug)]
pub(crate) struct PlannedCompose<'a> {
    before: &'a EquipmentInspectionView,
    plan: EquipmentPreviewPlan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProposedOutcome {
    OneItemAndCoinObservedDailyReady,
    OneItemAndCoinObservedDailyPending,
    RejectionObserved,
}

#[derive(Debug)]
pub(crate) struct ProposedPostState {
    outcome: ProposedOutcome,
    evidence: Value,
}

impl ProposedPostState {
    pub(crate) fn missing_authority(&self) -> &'static [MissingAuthority] {
        MISSING_AUTHORITY
    }

    pub(crate) fn evidence(&self) -> Value {
        self.evidence.clone()
    }
}

fn protected_wallet_equal(before: &Fact, after: &Fact, ignore_coin: bool) -> bool {
    let mut old = before.data.clone();
    let mut new = after.data.clone();
    if ignore_coin {
        old.as_object_mut()
            .expect("validated full wallet")
            .remove("coin");
        new.as_object_mut()
            .expect("validated full wallet")
            .remove("coin");
    }
    old == new
}

fn daily_after_one(before: &Value, after: &Value) -> Option<bool> {
    if before == after {
        return Some(false);
    }
    if before["finish"].as_u64() != Some(0) || !matches!(after["finish"].as_u64(), Some(1 | 2)) {
        return None;
    }
    let old_progress = before["progress"].as_array()?;
    let new_progress = after["progress"].as_array()?;
    if old_progress.len() != 1
        || new_progress.len() != 1
        || old_progress[0]["value"].as_u64() != Some(0)
        || new_progress[0]["value"].as_u64() != Some(1)
    {
        return None;
    }
    let mut expected = before.clone();
    expected["finish"] = after["finish"].clone();
    expected["progress"][0]["value"] = json!(1);
    expected["progress"][0]["finish"] = after["progress"][0]["finish"].clone();
    (expected == *after).then_some(true)
}

impl PlannedCompose<'_> {
    pub(crate) fn missing_authority(&self) -> &'static [MissingAuthority] {
        MISSING_AUTHORITY
    }

    pub(crate) fn request_preview(&self, codec: &Codec) -> Result<RequestPreview, EquipmentError> {
        let command = 11080;
        let values = json!({"base_id":self.plan.recipe.id, "num":1});
        let body = codec
            .encode(command, &values)
            .map_err(|_| EquipmentError::Packet)?;
        Ok(RequestPreview {
            command,
            values,
            body,
        })
    }

    pub(crate) fn check_post(
        &self,
        codec: &Codec,
        handed_off: &RequestPreview,
        wire_cursor: u64,
        ack: &EquipmentAck,
        after: &EquipmentInspectionView,
    ) -> Result<ProposedPostState, EquipmentError> {
        let expected = self.request_preview(codec)?;
        let last_preview = self.plan.previews.last().ok_or(EquipmentError::PostState)?;
        if *handed_off != expected
            || !self.before.same_origin(after)
            || last_preview.sequence > wire_cursor
            || wire_cursor >= ack.full.sequence
            || after.native_role.sequence <= ack.full.sequence
            || after.bag.request_cursor() <= ack.full.sequence
            || after.bag.epoch() < self.before.bag.epoch()
            || after.bag.observed_at() < self.before.bag.observed_at()
            || !protected_wallet_equal(
                &self.before.full_wallet,
                &after.full_wallet,
                ack.result == 1,
            )
        {
            return Err(EquipmentError::PostState);
        }
        let (outcome, observed_items, observed_coin) = match ack.result {
            0 => {
                if self.before.bag.header() != after.bag.header()
                    || self.before.bag.instances() != after.bag.instances()
                    || self.before.objective != after.objective
                    || self.before.coin_amount() != after.coin_amount()
                    || self.before.coin.last_invalidation() != after.coin.last_invalidation()
                {
                    return Err(EquipmentError::PostState);
                }
                let events = after
                    .coin
                    .history_after(self.before.coin.cursor())
                    .map_err(|_| EquipmentError::PostState)?;
                if events.iter().any(|event| {
                    event.invalidation().is_some()
                        || event.value() != Some(self.before.coin_amount())
                }) {
                    return Err(EquipmentError::PostState);
                }
                (ProposedOutcome::RejectionObserved, json!(null), json!(null))
            }
            1 => {
                let delta = observe_equipment_delta(
                    &self.before.bag,
                    &after.bag,
                    self.plan.recipe.material,
                    self.plan.recipe.id,
                    self.plan.recipe.quantity,
                    1,
                )
                .map_err(|_| EquipmentError::PostState)?;
                let coin = observe_exact_coin_decrease(
                    &self.before.coin,
                    &after.coin,
                    wire_cursor,
                    ack.full.sequence,
                    self.plan.recipe.coin,
                )
                .map_err(|_| EquipmentError::PostState)?;
                let ready = daily_after_one(&self.before.objective, &after.objective)
                    .ok_or(EquipmentError::PostState)?;
                (
                    if ready {
                        ProposedOutcome::OneItemAndCoinObservedDailyReady
                    } else {
                        ProposedOutcome::OneItemAndCoinObservedDailyPending
                    },
                    json!({
                        "materialBefore":delta.material_before(),
                        "materialAfter":delta.material_after(),
                        "productBefore":delta.product_before(),
                        "productAfter":delta.product_after(),
                        "changedInstances":delta.changed_instances(),
                        "completeInventoryEstablished":false
                    }),
                    json!({
                        "amount":coin.amount(), "before":coin.before(), "after":coin.after(),
                        "grossCoinLedgerEstablished":false
                    }),
                )
            }
            _ => return Err(EquipmentError::UnknownResult),
        };
        Ok(ProposedPostState {
            outcome,
            evidence: json!({
                "proposedOutcome":outcome, "plan":self.plan.evidence(),
                "request":expected.evidence(), "wireCursor":wire_cursor,
                "ack":ack.full.evidence(), "before":self.before.evidence(),
                "after":after.evidence(), "observedItems":observed_items,
                "observedCoin":observed_coin, "confirmedItems":0,
                "mutationAuthorized":false, "settlementAuthorized":false,
                "anotherAttemptAuthorized":false, "missingAuthority":MISSING_AUTHORITY
            }),
        })
    }
}

#[cfg(test)]
#[path = "equipment_tests.rs"]
mod tests;
