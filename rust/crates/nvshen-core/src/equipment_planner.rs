//! Shared read-only forge configuration and preview parsing. The diagnostic planner is test-only.
use crate::economic_options::ValidatedEquipmentRoots;
#[cfg(test)]
use crate::{
    assets::CoinSnapshot,
    codec::Codec,
    economic_options::{EquipmentOptions, EquipmentSelection},
    economic_resources::{complete_native_packet, ResourceError},
    inventory::EquipmentInspection,
    login::gateway::Role,
    transport::Packet,
};
use serde::Deserialize;
#[cfg(test)]
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

const RULES: &str = include_str!("../../../data/economic-rules.json");
const RULES_SHA256: &str = "e34ece9491f87fdc83186669ed868b67453c9b9d70d572f7114a6041f9f81ac7";
const DAILY_QUEST: u32 = 90024;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("native equipment contract is invalid")]
    Contract,
    #[error("invalid original equipment options: {0}")]
    Options(String),
    #[error("native equipment observation is malformed")]
    Native,
    #[cfg(test)]
    #[error("native observation belongs to another selected role")]
    Role,
    #[cfg(test)]
    #[error("native equipment daily90024 is missing or repeated")]
    Daily,
    #[cfg(test)]
    #[error("current native level does not unlock the forge and daily90024")]
    Level,
    #[error("requested equipment product is not an original selected root")]
    Root,
    #[error("preview product/capacity or configured batch cost is invalid")]
    Preview,
    #[error("configured preview total overflowed")]
    Overflow,
    #[cfg(test)]
    #[error("native preview is unavailable for the selected root")]
    PreviewUnavailable,
    #[cfg(test)]
    #[error("native coin observation is missing or invalid")]
    Coin,
    #[cfg(test)]
    #[error("original root materials or coin are not available")]
    ResourcesUnavailable,
    #[cfg(test)]
    #[error("native preview predates its protected resource/business facts")]
    StalePreview,
    #[cfg(test)]
    #[error("native material eligibility and sole-actor admission are unestablished")]
    ActorContractUnestablished,
    #[cfg(test)]
    #[error(transparent)]
    Resource(#[from] ResourceError),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recipe {
    pub(crate) id: u32,
    pub(crate) group: u8,
    #[serde(rename = "type")]
    pub(crate) kind: u8,
    pub(crate) material: u32,
    pub(crate) quantity: u32,
    pub(crate) coin: u32,
    next: u32,
    pub(crate) name: String,
    #[serde(rename = "materialName")]
    pub(crate) material_name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: u8,
    #[serde(rename = "type")]
    kind: u8,
    root: u32,
    products: Vec<u32>,
}

pub(crate) struct EquipmentContract {
    roots: ValidatedEquipmentRoots,
    recipes: BTreeMap<u32, Recipe>,
    #[cfg(test)]
    forge_level: u16,
    #[cfg(test)]
    quest_level: u16,
}

fn number(value: &Value, name: &str) -> Result<u32, Error> {
    value[name]
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or(Error::Contract)
}

impl EquipmentContract {
    pub(crate) fn bundled() -> Result<Self, Error> {
        Self::from_pinned(RULES)
    }

    fn from_pinned(source: &str) -> Result<Self, Error> {
        if format!("{:x}", Sha256::digest(source.as_bytes())) != RULES_SHA256 {
            return Err(Error::Contract);
        }
        let value: Value = serde_json::from_str(source).map_err(|_| Error::Contract)?;
        Self::from_export(&value)
    }

    fn from_export(value: &Value) -> Result<Self, Error> {
        let roots = ValidatedEquipmentRoots::bundled().map_err(Error::Options)?;
        let equipment = &value["equipment"];
        if value["schema"].as_u64() != Some(1)
            || value["revision"].as_str() != Some(roots.revision())
            || equipment["composeCommand"].as_u64() != Some(11080)
            || equipment["maximumItems"].as_u64() != Some(1)
            || equipment["questId"].as_u64() != Some(u64::from(DAILY_QUEST))
            || equipment["submitQuest"] != false
            || equipment["prohibitedCommands"] != json!([11081, 10406])
            || equipment["bag"] != json!({"base":10501,"supplement":10505,"filtered":false})
            || equipment["previewCost"] != "available-batch-total-not-single-item-price"
            || equipment["affordability"] != "coin-greater-than-or-equal-to-configured-single-cost"
            || value["assetLabels"]["1"] != "coin"
            || value["forge"]["allSynthesisVipGateAppliesToSingle"] != false
        {
            return Err(Error::Contract);
        }
        let forge_level = u16::try_from(number(&value["forge"]["activation"], "level")?)
            .map_err(|_| Error::Contract)?;
        let quest = &value["quests"][DAILY_QUEST.to_string()];
        let quest_level = u16::try_from(number(quest, "lev")?).map_err(|_| Error::Contract)?;
        if forge_level != 5
            || quest_level != 30
            || number(quest, "id")? != DAILY_QUEST
            || quest["progress"]
                != json!([{
                    "cli_label":"evt_equipment_compound","param":[],"target":0,"target_val":1
                }])
        {
            return Err(Error::Contract);
        }
        let rows: Vec<Recipe> =
            serde_json::from_value(equipment["recipes"].clone()).map_err(|_| Error::Contract)?;
        if rows.len() != 64 {
            return Err(Error::Contract);
        }
        let mut recipes = BTreeMap::new();
        for recipe in rows {
            if recipe.id == 0
                || !(1..=4).contains(&recipe.group)
                || !(1..=4).contains(&recipe.kind)
                || recipe.material == 0
                || recipe.quantity != 3
                || recipe.coin == 0
                || recipe.name.is_empty()
                || recipe.material_name.is_empty()
                || recipes.insert(recipe.id, recipe).is_some()
            {
                return Err(Error::Contract);
            }
        }
        let groups: Vec<Group> =
            serde_json::from_value(equipment["groups"].clone()).map_err(|_| Error::Contract)?;
        if groups.len() != 4 {
            return Err(Error::Contract);
        }
        let mut group_ids = BTreeSet::new();
        let mut kinds = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut derived = Vec::new();
        for group in groups {
            if !(1..=4).contains(&group.id)
                || !(1..=4).contains(&group.kind)
                || !group_ids.insert(group.id)
                || !kinds.insert(group.kind)
                || group.products.len() != 16
                || group.products.first() != Some(&group.root)
            {
                return Err(Error::Contract);
            }
            for (index, id) in group.products.iter().enumerate() {
                let recipe = recipes.get(id).ok_or(Error::Contract)?;
                if !seen.insert(*id)
                    || recipe.group != group.id
                    || recipe.kind != group.kind
                    || recipe.next != group.products.get(index + 1).copied().unwrap_or(0)
                    || if index == 0 {
                        recipes.contains_key(&recipe.material)
                            || recipe.material.checked_add(1) != Some(*id)
                            || recipe.quantity != 3
                            || recipe.coin != 1056
                    } else {
                        recipe.material != group.products[index - 1]
                    }
                {
                    return Err(Error::Contract);
                }
            }
            derived.push(group.root);
        }
        if seen.len() != recipes.len() {
            return Err(Error::Contract);
        }
        derived.sort_by_key(|id| (recipes[id].coin, *id));
        let expected: Vec<_> = roots.ordered().iter().map(|root| root.id()).collect();
        if derived != expected
            || derived != [40102, 40202, 40302, 40402]
            || equipment["roots"] != json!(derived)
        {
            return Err(Error::Contract);
        }
        Ok(Self {
            roots,
            recipes,
            #[cfg(test)]
            forge_level,
            #[cfg(test)]
            quest_level,
        })
    }

    #[cfg(test)]
    pub(crate) fn revision(&self) -> &str {
        self.roots.revision()
    }

    pub(crate) fn roots(&self) -> Vec<u32> {
        self.roots.ordered().iter().map(|root| root.id()).collect()
    }

    #[cfg(test)]
    pub(crate) fn recipe_count(&self) -> usize {
        self.recipes.len()
    }

    #[cfg(test)]
    pub(crate) fn forge_level(&self) -> u16 {
        self.forge_level
    }

    #[cfg(test)]
    pub(crate) fn quest_level(&self) -> u16 {
        self.quest_level
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeFact {
    command: u16,
    sequence: u64,
    body_sha256: String,
    data: Value,
}

#[cfg(test)]
impl NativeFact {
    fn parse(codec: &Codec, packet: &Packet, expected: u16) -> Result<Self, Error> {
        if packet.command != expected {
            return Err(Error::Native);
        }
        let data = complete_native_packet(codec, packet)?;
        Ok(Self {
            command: expected,
            sequence: packet.sequence,
            body_sha256: format!("{:x}", Sha256::digest(&packet.body)),
            data: data.clone(),
        })
    }

    pub(crate) fn data(&self) -> &Value {
        &self.data
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeLevel {
    role: Role,
    fact: NativeFact,
}

#[cfg(test)]
impl NativeLevel {
    pub(crate) fn parse(codec: &Codec, packet: &Packet, selected: &Role) -> Result<Self, Error> {
        let fact = NativeFact::parse(codec, packet, 10301)?;
        let role: Role = serde_json::from_value(fact.data.clone()).map_err(|_| Error::Native)?;
        if selected.rid == 0
            || role.rid != selected.rid
            || role.server_id != selected.server_id
            || role.name != selected.name
            || role.name.trim().is_empty()
            || !crate::login::directory::valid_server_id(&role.server_id)
        {
            return Err(Error::Role);
        }
        Ok(Self { role, fact })
    }

    pub(crate) fn level(&self) -> u16 {
        self.role.level
    }

    pub(crate) fn fact(&self) -> &NativeFact {
        &self.fact
    }
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct QuestExtra {
    key: u8,
    value: u32,
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct QuestProgress {
    id: i16,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
    ext_data: Vec<QuestExtra>,
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct QuestRow {
    id: u32,
    finish: u8,
    accept_time: u32,
    progress: Vec<QuestProgress>,
}

#[cfg(test)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestList {
    quest_list: Vec<QuestRow>,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeDaily {
    row: QuestRow,
    fact: NativeFact,
}

#[cfg(test)]
impl NativeDaily {
    pub(crate) fn parse(codec: &Codec, packet: &Packet) -> Result<Self, Error> {
        let fact = NativeFact::parse(codec, packet, 10400)?;
        let rows: QuestList =
            serde_json::from_value(fact.data.clone()).map_err(|_| Error::Native)?;
        let mut seen = BTreeSet::new();
        let mut selected = None;
        for row in rows.quest_list {
            if row.id == 0 || !seen.insert(row.id) || row.finish > 3 {
                return Err(Error::Daily);
            }
            let mut progress_ids = BTreeSet::new();
            for progress in &row.progress {
                let mut extra_keys = BTreeSet::new();
                if !progress_ids.insert(progress.id)
                    || progress.finish > 1
                    || progress
                        .ext_data
                        .iter()
                        .any(|extra| !extra_keys.insert(extra.key))
                {
                    return Err(Error::Daily);
                }
            }
            if row.id == DAILY_QUEST && (row.finish > 2 || selected.replace(row).is_some()) {
                return Err(Error::Daily);
            }
        }
        Ok(Self {
            row: selected.ok_or(Error::Daily)?,
            fact,
        })
    }

    pub(crate) fn finish(&self) -> u8 {
        self.row.finish
    }

    pub(crate) fn ready(&self) -> bool {
        matches!(self.row.finish, 1 | 2)
    }

    pub(crate) fn fact(&self) -> &NativeFact {
        &self.fact
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewStatus {
    Ready,
    Native1,
    Native2,
    Native3,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Capacity {
    bid: u32,
    num: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewReply {
    #[serde(rename = "type")]
    status: u8,
    coin: u32,
    list: Vec<Capacity>,
}

fn checked_batch_total(rows: impl IntoIterator<Item = (u64, u64)>) -> Result<u64, Error> {
    rows.into_iter()
        .try_fold(0_u64, |total, (price, quantity)| {
            total
                .checked_add(price.checked_mul(quantity).ok_or(Error::Overflow)?)
                .ok_or(Error::Overflow)
        })
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct NativePreview {
    root: u32,
    status: PreviewStatus,
    batch_coin: u32,
    configured_batch_maximum: u64,
    capacities: BTreeMap<u32, u16>,
    fact: NativeFact,
}

struct PreviewData {
    status: PreviewStatus,
    batch_coin: u32,
    #[cfg(test)]
    configured_batch_maximum: u64,
    capacities: BTreeMap<u32, u16>,
}

impl EquipmentContract {
    fn preview_data(&self, requested_root: u32, data: Value) -> Result<PreviewData, Error> {
        if !self.roots().contains(&requested_root) {
            return Err(Error::Root);
        }
        let reply: PreviewReply = serde_json::from_value(data).map_err(|_| Error::Native)?;
        let status = match reply.status {
            0 => PreviewStatus::Ready,
            1 => PreviewStatus::Native1,
            2 => PreviewStatus::Native2,
            3 => PreviewStatus::Native3,
            _ => return Err(Error::Preview),
        };
        let mut capacities = BTreeMap::new();
        for item in reply.list {
            if !self.recipes.contains_key(&item.bid)
                || capacities.insert(item.bid, item.num).is_some()
            {
                return Err(Error::Preview);
            }
        }
        let configured_batch_maximum =
            checked_batch_total(capacities.iter().map(|(bid, quantity)| {
                (u64::from(self.recipes[bid].coin), u64::from(*quantity))
            }))?;
        if status == PreviewStatus::Ready && u64::from(reply.coin) > configured_batch_maximum {
            return Err(Error::Preview);
        }
        if status == PreviewStatus::Ready
            && !capacities.is_empty()
            && !capacities.contains_key(&requested_root)
        {
            return Err(Error::Preview);
        }
        Ok(PreviewData {
            status,
            batch_coin: reply.coin,
            #[cfg(test)]
            configured_batch_maximum,
            capacities,
        })
    }
}

#[cfg(test)]
impl NativePreview {
    pub(crate) fn parse(
        codec: &Codec,
        packet: &Packet,
        requested_root: u32,
        contract: &EquipmentContract,
    ) -> Result<Self, Error> {
        if !contract.roots().contains(&requested_root) {
            return Err(Error::Root);
        }
        let fact = NativeFact::parse(codec, packet, 11079)?;
        let preview = contract.preview_data(requested_root, fact.data.clone())?;
        Ok(Self {
            root: requested_root,
            status: preview.status,
            batch_coin: preview.batch_coin,
            configured_batch_maximum: preview.configured_batch_maximum,
            capacities: preview.capacities,
            fact,
        })
    }

    pub(crate) fn ready(&self) -> bool {
        self.status == PreviewStatus::Ready
            && self
                .capacities
                .get(&self.root)
                .is_some_and(|quantity| *quantity > 0)
    }

    pub(crate) fn status(&self) -> PreviewStatus {
        self.status
    }

    pub(crate) fn batch_coin(&self) -> u32 {
        self.batch_coin
    }

    pub(crate) fn configured_batch_maximum(&self) -> u64 {
        self.configured_batch_maximum
    }

    pub(crate) fn selected_capacity(&self) -> u16 {
        self.capacities.get(&self.root).copied().unwrap_or(0)
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DailyDisposition {
    Disabled,
    ReadyWithoutConsumption,
    Inspect,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreviewRequest {
    root: u32,
}

#[cfg(test)]
impl PreviewRequest {
    pub(crate) fn root(&self) -> u32 {
        self.root
    }

    pub(crate) fn command(&self) -> u16 {
        11079
    }

    pub(crate) fn values(&self) -> Value {
        json!({"base_id":self.root,"num":1})
    }
}

#[cfg(test)]
pub(crate) struct Planner<'a> {
    contract: &'a EquipmentContract,
    options: EquipmentOptions,
}

#[cfg(test)]
fn quantity(bag: &EquipmentInspection, bid: u32) -> Result<u64, Error> {
    bag.instances()
        .values()
        .filter(|item| item.base_id() == bid)
        .try_fold(0_u64, |total, item| {
            total
                .checked_add(u64::from(item.quantity()))
                .ok_or(Error::Overflow)
        })
}

#[cfg(test)]
fn coin_value(coin: &CoinSnapshot) -> Result<u32, Error> {
    let values = coin.values().ok_or(Error::Coin)?;
    if values.full_baseline().sequence() == 0
        || values.full_baseline().sequence() > values.coin().observation().sequence()
        || values.coin().observation().sequence() > coin.cursor()
    {
        return Err(Error::Coin);
    }
    Ok(values.coin().value())
}

#[cfg(test)]
impl<'a> Planner<'a> {
    pub(crate) fn from_saved(
        saved: Option<&Value>,
        contract: &'a EquipmentContract,
    ) -> Result<Self, Error> {
        let options = EquipmentOptions::parse(saved, &contract.roots).map_err(Error::Options)?;
        if options.contract_revision() != contract.revision() {
            return Err(Error::Contract);
        }
        Ok(Self { contract, options })
    }

    pub(crate) fn initial_read_required(&self) -> bool {
        self.options.requires_inspection()
    }

    pub(crate) fn dry_run(&self) -> bool {
        self.options.dry_run()
    }

    pub(crate) fn candidate_roots(&self) -> Vec<u32> {
        match self.options.selection() {
            EquipmentSelection::Disabled => Vec::new(),
            EquipmentSelection::Automatic => self.contract.roots(),
            EquipmentSelection::Root(root) => vec![root.id()],
        }
    }

    pub(crate) fn after_daily(
        &self,
        level: &NativeLevel,
        daily: &NativeDaily,
    ) -> Result<DailyDisposition, Error> {
        if !self.initial_read_required() {
            return Ok(DailyDisposition::Disabled);
        }
        if level.level() < self.contract.forge_level()
            || level.level() < self.contract.quest_level()
        {
            return Err(Error::Level);
        }
        if daily.ready() && !self.dry_run() {
            return Ok(DailyDisposition::ReadyWithoutConsumption);
        }
        Ok(DailyDisposition::Inspect)
    }

    pub(crate) fn preview_requests(
        &self,
        bag: &EquipmentInspection,
        coin: &CoinSnapshot,
    ) -> Result<Vec<PreviewRequest>, Error> {
        if !self.initial_read_required() {
            return Ok(Vec::new());
        }
        if coin.session_nonce() != bag.nonce() {
            return Err(Error::Resource(ResourceError::InvalidWindow));
        }
        let available_coin = coin_value(coin)?;
        let mut candidates = Vec::new();
        for root in self.candidate_roots() {
            let recipe = &self.contract.recipes[&root];
            if available_coin >= recipe.coin
                && quantity(bag, recipe.material)? >= u64::from(recipe.quantity)
            {
                candidates.push(PreviewRequest { root });
            }
        }
        Ok(candidates)
    }

    pub(crate) fn observe_plan<'b>(
        &self,
        level: &'b NativeLevel,
        daily: &'b NativeDaily,
        bag: &'b EquipmentInspection,
        coin: &'b CoinSnapshot,
        preview: NativePreview,
    ) -> Result<ObservedPlan<'b>, Error> {
        if self.after_daily(level, daily)? != DailyDisposition::Inspect {
            return Err(Error::PreviewUnavailable);
        }
        if !self.candidate_roots().contains(&preview.root) {
            return Err(Error::Root);
        }
        if !preview.ready() {
            return Err(Error::PreviewUnavailable);
        }
        if !self
            .preview_requests(bag, coin)?
            .iter()
            .any(|row| row.root == preview.root)
        {
            return Err(Error::ResourcesUnavailable);
        }
        if preview.fact.sequence <= bag.end_cursor()
            || preview.fact.sequence <= coin.cursor()
            || preview.fact.sequence <= daily.fact.sequence
            || preview.fact.sequence <= level.fact.sequence
        {
            return Err(Error::StalePreview);
        }
        let recipe = &self.contract.recipes[&preview.root];
        if bag.instances().values().any(|item| {
            item.base_id() == recipe.material
                && item.quantity() > 0
                && item.has_expiration_metadata()
        }) {
            return Err(Error::Resource(ResourceError::EligibilityUnestablished));
        }
        Ok(ObservedPlan {
            root: preview.root,
            material: recipe.material,
            material_quantity: recipe.quantity,
            single_coin: recipe.coin,
            bag,
            coin,
            daily,
            level,
            preview,
        })
    }
}

#[cfg(test)]
pub(crate) struct ObservedPlan<'a> {
    root: u32,
    material: u32,
    material_quantity: u32,
    single_coin: u32,
    bag: &'a EquipmentInspection,
    coin: &'a CoinSnapshot,
    daily: &'a NativeDaily,
    level: &'a NativeLevel,
    preview: NativePreview,
}

#[cfg(test)]
impl<'a> ObservedPlan<'a> {
    pub(crate) fn root(&self) -> u32 {
        self.root
    }
    pub(crate) fn material(&self) -> u32 {
        self.material
    }
    pub(crate) fn material_quantity(&self) -> u32 {
        self.material_quantity
    }
    pub(crate) fn single_coin(&self) -> u32 {
        self.single_coin
    }
    pub(crate) fn preview_batch_coin(&self) -> u32 {
        self.preview.batch_coin()
    }
    pub(crate) fn preview_capacity(&self) -> u16 {
        self.preview.selected_capacity()
    }
    pub(crate) fn bag(&self) -> &EquipmentInspection {
        self.bag
    }
    pub(crate) fn coin(&self) -> &CoinSnapshot {
        self.coin
    }
    pub(crate) fn daily(&self) -> &NativeDaily {
        self.daily
    }
    pub(crate) fn level(&self) -> &NativeLevel {
        self.level
    }

    pub(crate) fn require_consumption_ready(&self) -> Result<(), Error> {
        self.bag.require_complete()?;
        Err(Error::ActorContractUnestablished)
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReportState {
    NotAttempted,
    Unknown,
    ItemSettledDailyReady,
    ItemSettledDailyFailed,
}

/// No production constructor exists until root integrates durable typed settlement.
#[cfg(test)]
pub(crate) struct SettledItemFact {
    root: u32,
    action_id: String,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EquipmentReport {
    state: ReportState,
    confirmed_items: u8,
    benefit_observed: bool,
    stop_business: bool,
    root: Option<u32>,
    action_id: Option<String>,
}

#[cfg(test)]
impl EquipmentReport {
    pub(crate) fn not_attempted() -> Self {
        Self {
            state: ReportState::NotAttempted,
            confirmed_items: 0,
            benefit_observed: false,
            stop_business: false,
            root: None,
            action_id: None,
        }
    }

    pub(crate) fn unknown(benefit_observed: bool) -> Self {
        Self {
            state: ReportState::Unknown,
            confirmed_items: 0,
            benefit_observed,
            stop_business: true,
            root: None,
            action_id: None,
        }
    }

    pub(crate) fn after_settled_item(
        settled: &SettledItemFact,
        daily: Result<&NativeDaily, Error>,
    ) -> Self {
        let ready = daily.is_ok_and(NativeDaily::ready);
        Self {
            state: if ready {
                ReportState::ItemSettledDailyReady
            } else {
                ReportState::ItemSettledDailyFailed
            },
            confirmed_items: 1,
            benefit_observed: true,
            stop_business: !ready,
            root: Some(settled.root),
            action_id: Some(settled.action_id.clone()),
        }
    }

    pub(crate) fn state(&self) -> ReportState {
        self.state
    }
    pub(crate) fn confirmed_items(&self) -> u8 {
        self.confirmed_items
    }
    pub(crate) fn benefit_observed(&self) -> bool {
        self.benefit_observed
    }
    pub(crate) fn stop_business(&self) -> bool {
        self.stop_business
    }
}

#[cfg(test)]
#[path = "equipment_planner_tests.rs"]
mod tests;
