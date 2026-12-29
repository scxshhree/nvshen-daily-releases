//! Typed observations only. Place this module under inventory to reuse its native merge.
use super::{item, merge};
use crate::{
    assets::SessionNonce, codec::Codec, economic_resources::complete_native_packet,
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;
use uuid::Uuid;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum ResourceObservationError {
    #[error("resource observation window or packet count is invalid")]
    Window,
    #[error("resource collection contains partial receive bytes")]
    PartialCollection,
    #[error("resource packet body, decoded fields or tail is invalid")]
    Packet,
    #[error("resource packet belongs to a foreign command")]
    ForeignFrame,
    #[error("resource collection exceeded its packet or byte bound")]
    CollectionLimit,
    #[error("all four native bag pages are required, once and in native order")]
    Pages,
    #[error("native bag page or instance merge is invalid: {0}")]
    Bag(String),
    #[error("a complete typed 10302 asset observation is required")]
    Assets,
    #[error("holiday assets require a complete 10350 baseline before 10351 updates")]
    HolidayBaseline,
    #[error("holiday asset identities are invalid or duplicated")]
    HolidayIdentity,
    #[error("resource observations changed session, history or chronology")]
    ForeignObservation,
    #[error("new full assets were not observed after the indicated wire boundary")]
    FreshAssets,
    #[error("configured total diamond debit was not observed")]
    Debit,
    #[error("resource quantity arithmetic overflowed")]
    Overflow,
    #[error("asset-field reward mapping is invalid")]
    AssetMapping,
    #[error("reward asset field is not present in native 10302: {0}")]
    UnknownAsset(String),
    #[error("reward tier or owned/missing track selection is invalid")]
    #[cfg(test)]
    Tracks,
    #[error("an unrelated bag or holiday balance decreased")]
    UnrelatedReduction,
    #[error("expected earned resources were not observed: {0}")]
    MissingDelivery(u32),
}

type Result<T> = std::result::Result<T, ResourceObservationError>;

/// A filtered resource batch, not proof of native socket custody.
///
/// Endpoints and count bind exactly the supplied packets. Interior sequence gaps
/// are allowed because the original Actor filters unrelated received packets.
pub(crate) struct PacketBatch<'a> {
    pub(crate) first_sequence: u64,
    pub(crate) last_sequence: u64,
    pub(crate) expected_packets: usize,
    pub(crate) buffered_bytes: usize,
    pub(crate) packets: &'a [Packet],
}

pub(crate) struct BagPageInput<'a> {
    pub(crate) command: u16,
    pub(crate) batch: PacketBatch<'a>,
}

pub(crate) struct ResourceInput<'a> {
    pub(crate) session_nonce: SessionNonce,
    /// Last supplied resource-packet sequence, not a claim that all Actor I/O is here.
    pub(crate) resource_cursor: u64,
    pub(crate) inventory_epoch_before: u64,
    pub(crate) inventory_epoch_after: u64,
    pub(crate) pages: &'a [BagPageInput<'a>],
    /// Latest full native 10302; may be retained for item-only owned claims.
    pub(crate) assets: &'a Packet,
    /// Entire retained 10350/10351 history from this same native session.
    pub(crate) holiday_history: PacketBatch<'a>,
}

fn validate_batch(
    batch: &PacketBatch<'_>,
    max_packets: usize,
    seen_sequences: &mut BTreeSet<u64>,
) -> Result<()> {
    if batch.buffered_bytes != 0 {
        return Err(ResourceObservationError::PartialCollection);
    }
    if batch.packets.is_empty()
        || batch.expected_packets != batch.packets.len()
        || batch.first_sequence == 0
        || batch.packets.first().map(|p| p.sequence) != Some(batch.first_sequence)
        || batch.packets.last().map(|p| p.sequence) != Some(batch.last_sequence)
    {
        return Err(ResourceObservationError::Window);
    }
    if batch.packets.len() > max_packets {
        return Err(ResourceObservationError::CollectionLimit);
    }
    let mut previous = 0;
    let mut bytes = 0_usize;
    for packet in batch.packets {
        if packet.sequence <= previous || !seen_sequences.insert(packet.sequence) {
            return Err(ResourceObservationError::Window);
        }
        previous = packet.sequence;
        bytes = bytes
            .checked_add(packet.body.len())
            .ok_or(ResourceObservationError::CollectionLimit)?;
        if bytes > 8 * 1024 * 1024 {
            return Err(ResourceObservationError::CollectionLimit);
        }
    }
    Ok(())
}

macro_rules! full_assets {
    ($($field:ident : $kind:ty),+ $(,)?) => {
        #[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
        #[serde(deny_unknown_fields)]
        pub(crate) struct FullAssets { $($field: $kind),+ }

        impl FullAssets {
            fn amount(&self, field: &str) -> Result<u64> {
                match field {
                    $(stringify!($field) => Ok(u64::from(self.$field)),)+
                    _ => Err(ResourceObservationError::UnknownAsset(field.into())),
                }
            }
        }
    };
}

full_assets! {
    lev:u16, exp:u32, gold:u32, gold_acc:u32, coin:u32, red_gold:u32,
    energy:u32, energy_max:u32, arena_cent:u32, activity:u16, guild:u32,
    hero_soul:u32, friend_point:u32, boss_point:u32, silver_coin:u32,
    star_hun:u32, star_point:u32, arena_guesscent:u32, sky_coin:u32,
    hero_exp:u32, recruit_hero:u32, recruithigh_hero:u32, expedition_medal:u32,
    elite_coin:u32, holy_eqm_coin:u32, skin_debris:u32, cluster_coin:u32,
    home_coin:u32, hallow_refine:u32, cluster_guess_cent:u32,
    feather_exchange:u32, brave_symbol:u32, peak_guess_cent:u32,
    acc_recruit_hero:u32, predict_point:u32, favor_tool:u32,
    favor_times_tool:u32, play_video_tool:u32, play_point:u32,
    max_play_point:u32, fj_activity:u16, secret_coin:u32, fish_coin:u32,
    sea_coin:u32,
}

impl FullAssets {
    pub(crate) fn total_diamonds(&self) -> Result<u64> {
        u64::from(self.gold)
            .checked_add(u64::from(self.red_gold))
            .ok_or(ResourceObservationError::Overflow)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BagPageObservation {
    command: u16,
    first_sequence: u64,
    last_sequence: u64,
    capacity: u32,
    open_times: u8,
    packets: usize,
    instances: BTreeMap<u32, Value>,
}

#[cfg(test)]
impl BagPageObservation {
    pub(crate) fn command(&self) -> u16 {
        self.command
    }
    pub(crate) fn instances(&self) -> &BTreeMap<u32, Value> {
        &self.instances
    }
    pub(crate) fn capacity(&self) -> u32 {
        self.capacity
    }
    pub(crate) fn open_times(&self) -> u8 {
        self.open_times
    }
    pub(crate) fn packet_count(&self) -> usize {
        self.packets
    }
    pub(crate) fn last_sequence(&self) -> u64 {
        self.last_sequence
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HolidayPacket {
    holiday_assets: Vec<HolidayRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HolidayRow {
    id: u32,
    val: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HolidayFrame {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) struct ResourceSnapshot {
    observation_id: Uuid,
    session_nonce: SessionNonce,
    resource_cursor: u64,
    inventory_epoch: u64,
    pages: Vec<BagPageObservation>,
    bag_totals: BTreeMap<u32, u64>,
    assets_cursor: u64,
    assets: FullAssets,
    holiday: BTreeMap<u32, u64>,
    holiday_history: Vec<HolidayFrame>,
}

impl ResourceSnapshot {
    pub(crate) fn parse(codec: &Codec, input: ResourceInput<'_>) -> Result<Self> {
        if input.resource_cursor == 0 || input.inventory_epoch_before != input.inventory_epoch_after
        {
            return Err(ResourceObservationError::Window);
        }
        if input.pages.len() != 4 {
            return Err(ResourceObservationError::Pages);
        }
        let mut seen = BTreeSet::new();
        let mut pages = Vec::with_capacity(4);
        let mut bag_totals = BTreeMap::new();
        let mut prior_page_end = 0;
        for (index, page) in input.pages.iter().enumerate() {
            let command = 10500 + index as u16;
            if page.command != command {
                return Err(ResourceObservationError::Pages);
            }
            validate_batch(&page.batch, 1024, &mut seen)?;
            if page.batch.first_sequence <= prior_page_end {
                return Err(ResourceObservationError::Window);
            }
            prior_page_end = page.batch.last_sequence;
            let supplement = match command {
                10500 => Some(10504),
                10501 => Some(10505),
                _ => None,
            };
            let mut frames = Vec::with_capacity(page.batch.packets.len());
            for packet in page.batch.packets {
                if packet.command != command && Some(packet.command) != supplement {
                    return Err(ResourceObservationError::ForeignFrame);
                }
                let value = complete_native_packet(codec, packet)
                    .map_err(|_| ResourceObservationError::Packet)?;
                let allowed: &[&str] = if packet.command == command {
                    &["volume", "open_times", "item_list"]
                } else {
                    &["item_list"]
                };
                if value.as_object().is_none_or(|row| {
                    row.len() != allowed.len()
                        || row.keys().any(|key| !allowed.contains(&key.as_str()))
                }) {
                    return Err(ResourceObservationError::Packet);
                }
                frames.push((packet.command, value.clone()));
            }
            let merged = merge(command, &frames).map_err(ResourceObservationError::Bag)?;
            for value in merged.items.values() {
                let (_, bid, quantity) = item(value).map_err(ResourceObservationError::Bag)?;
                add_amount(&mut bag_totals, bid, u64::from(quantity))?;
            }
            pages.push(BagPageObservation {
                command,
                first_sequence: page.batch.first_sequence,
                last_sequence: page.batch.last_sequence,
                capacity: merged.volume,
                open_times: merged.open_times,
                packets: merged.packets,
                instances: merged.items,
            });
        }
        if input.assets.command != 10302 || !seen.insert(input.assets.sequence) {
            return Err(ResourceObservationError::Assets);
        }
        let assets = complete_native_packet(codec, input.assets)
            .map_err(|_| ResourceObservationError::Assets)?;
        let assets: FullAssets =
            serde_json::from_value(assets.clone()).map_err(|_| ResourceObservationError::Assets)?;
        validate_batch(&input.holiday_history, 4096, &mut seen)?;
        let mut holiday = None::<BTreeMap<u32, u64>>;
        let mut holiday_history = Vec::with_capacity(input.holiday_history.packets.len());
        for packet in input.holiday_history.packets {
            if ![10350, 10351].contains(&packet.command) {
                return Err(ResourceObservationError::ForeignFrame);
            }
            let value = complete_native_packet(codec, packet)
                .map_err(|_| ResourceObservationError::Packet)?;
            let parsed: HolidayPacket = serde_json::from_value(value.clone())
                .map_err(|_| ResourceObservationError::Packet)?;
            let mut ids = BTreeSet::new();
            if parsed
                .holiday_assets
                .iter()
                .any(|row| row.id == 0 || !ids.insert(row.id))
            {
                return Err(ResourceObservationError::HolidayIdentity);
            }
            if packet.command == 10350 {
                holiday = Some(BTreeMap::new());
            }
            let balances = holiday
                .as_mut()
                .ok_or(ResourceObservationError::HolidayBaseline)?;
            for row in parsed.holiday_assets {
                balances.insert(row.id, u64::from(row.val));
            }
            holiday_history.push(HolidayFrame {
                sequence: packet.sequence,
                command: packet.command,
                body: packet.body.to_vec(),
            });
        }
        if seen.last().copied() != Some(input.resource_cursor) {
            return Err(ResourceObservationError::Window);
        }
        Ok(Self {
            observation_id: Uuid::new_v4(),
            session_nonce: input.session_nonce,
            resource_cursor: input.resource_cursor,
            inventory_epoch: input.inventory_epoch_after,
            pages,
            bag_totals,
            assets_cursor: input.assets.sequence,
            assets,
            holiday: holiday.ok_or(ResourceObservationError::HolidayBaseline)?,
            holiday_history,
        })
    }

    #[cfg(test)]
    pub(crate) fn resource_cursor(&self) -> u64 {
        self.resource_cursor
    }
    #[cfg(test)]
    pub(crate) fn assets_cursor(&self) -> u64 {
        self.assets_cursor
    }
    pub(crate) fn assets(&self) -> &FullAssets {
        &self.assets
    }
    #[cfg(test)]
    pub(crate) fn pages(&self) -> &[BagPageObservation] {
        &self.pages
    }
    #[cfg(test)]
    pub(crate) fn bag_totals(&self) -> &BTreeMap<u32, u64> {
        &self.bag_totals
    }
    #[cfg(test)]
    pub(crate) fn holiday_balances(&self) -> &BTreeMap<u32, u64> {
        &self.holiday
    }
}

fn add_amount(totals: &mut BTreeMap<u32, u64>, bid: u32, quantity: u64) -> Result<()> {
    let prior = totals.get(&bid).copied().unwrap_or(0);
    let next = prior
        .checked_add(quantity)
        .ok_or(ResourceObservationError::Overflow)?;
    totals.insert(bid, next);
    Ok(())
}

fn compare_window(
    before: &ResourceSnapshot,
    after: &ResourceSnapshot,
    wire_cursor: u64,
) -> Result<()> {
    if before.session_nonce != after.session_nonce
        || before.resource_cursor > wire_cursor
        || wire_cursor >= after.resource_cursor
        || before.inventory_epoch > after.inventory_epoch
        || after
            .pages
            .iter()
            .any(|page| page.first_sequence <= wire_cursor)
        || after.assets_cursor < before.assets_cursor
        || after.assets_cursor == before.assets_cursor && after.assets != before.assets
        || !after.holiday_history.starts_with(&before.holiday_history)
    {
        return Err(ResourceObservationError::ForeignObservation);
    }
    Ok(())
}

/// A comparison of observed totals, not a confirmed activation or spending permit.
#[derive(Clone, Debug)]
pub(crate) struct ObservedActivationDebit {
    baseline_id: Uuid,
    session_nonce: SessionNonce,
    after_cursor: u64,
    wire_cursor: u64,
    assets_cursor: u64,
    cost: u64,
    before_total: u64,
    after_total: u64,
    debit_snapshot: ResourceSnapshot,
}

// Keep scalar equality; the retained snapshot is checked at final delivery.
impl PartialEq for ObservedActivationDebit {
    fn eq(&self, other: &Self) -> bool {
        self.baseline_id == other.baseline_id
            && self.session_nonce == other.session_nonce
            && self.after_cursor == other.after_cursor
            && self.wire_cursor == other.wire_cursor
            && self.assets_cursor == other.assets_cursor
            && self.cost == other.cost
            && self.before_total == other.before_total
            && self.after_total == other.after_total
    }
}

impl Eq for ObservedActivationDebit {}

#[cfg(test)]
impl ObservedActivationDebit {
    pub(crate) fn cost(&self) -> u64 {
        self.cost
    }
    pub(crate) fn before_total(&self) -> u64 {
        self.before_total
    }
    pub(crate) fn after_total(&self) -> u64 {
        self.after_total
    }
    pub(crate) fn assets_cursor(&self) -> u64 {
        self.assets_cursor
    }
}

pub(crate) fn observe_activation_debit(
    before: &ResourceSnapshot,
    after: &ResourceSnapshot,
    wire_cursor: u64,
    configured_cost: u64,
) -> Result<ObservedActivationDebit> {
    compare_window(before, after, wire_cursor)?;
    if after.assets_cursor <= wire_cursor {
        return Err(ResourceObservationError::FreshAssets);
    }
    let before_total = before.assets.total_diamonds()?;
    let after_total = after.assets.total_diamonds()?;
    if configured_cost == 0 || before_total.checked_sub(configured_cost) != Some(after_total) {
        return Err(ResourceObservationError::Debit);
    }
    Ok(ObservedActivationDebit {
        baseline_id: before.observation_id,
        session_nonce: before.session_nonce,
        after_cursor: after.resource_cursor,
        wire_cursor,
        assets_cursor: after.assets_cursor,
        cost: configured_cost,
        before_total,
        after_total,
        debit_snapshot: after.clone(),
    })
}

/// Input must be the original diamondUnlocks.assetFields projection, not display names.
#[derive(Clone, Debug)]
pub(crate) struct AssetFields(BTreeMap<u32, String>);

impl AssetFields {
    pub(crate) fn from_config(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or(ResourceObservationError::AssetMapping)?;
        let mut fields = BTreeMap::new();
        for (bid, name) in object {
            let parsed = bid
                .parse::<u32>()
                .ok()
                .filter(|parsed| *parsed != 0 && parsed.to_string() == *bid)
                .ok_or(ResourceObservationError::AssetMapping)?;
            let name = name
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or(ResourceObservationError::AssetMapping)?;
            fields.insert(parsed, name.to_owned());
        }
        if fields.get(&3).map(String::as_str) != Some("gold") {
            return Err(ResourceObservationError::AssetMapping);
        }
        let native: BTreeMap<u32, String> =
            serde_json::from_str(include_str!("../../../data/asset-labels.json"))
                .map_err(|_| ResourceObservationError::AssetMapping)?;
        if fields != native {
            return Err(ResourceObservationError::AssetMapping);
        }
        Ok(Self(fields))
    }
}

#[cfg(test)]
pub(crate) struct TierExpectation<'a> {
    pub(crate) reward_id: u32,
    pub(crate) junior_owned: bool,
    pub(crate) senior_owned: bool,
    pub(crate) junior_claimed: bool,
    pub(crate) senior_claimed: bool,
    pub(crate) junior_items: &'a [(u32, u64)],
    pub(crate) senior_items: &'a [(u32, u64)],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MissingTracks {
    junior: bool,
    senior: bool,
}

#[cfg(test)]
impl MissingTracks {
    pub(crate) fn junior(&self) -> bool {
        self.junior
    }
    pub(crate) fn senior(&self) -> bool {
        self.senior
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ExpectedDelivery {
    asset_fields: AssetFields,
    items: BTreeMap<u32, u64>,
    tracks: BTreeMap<u32, MissingTracks>,
}

impl ExpectedDelivery {
    #[cfg(test)]
    pub(crate) fn from_tiers(
        asset_fields: AssetFields,
        tiers: &[TierExpectation<'_>],
    ) -> Result<Self> {
        let mut items = BTreeMap::new();
        let mut tracks = BTreeMap::new();
        for tier in tiers {
            if tier.reward_id == 0
                || tracks.contains_key(&tier.reward_id)
                || tier.junior_claimed && !tier.junior_owned
                || tier.senior_claimed && !tier.senior_owned
            {
                return Err(ResourceObservationError::Tracks);
            }
            let missing = MissingTracks {
                junior: tier.junior_owned && !tier.junior_claimed,
                senior: tier.senior_owned && !tier.senior_claimed,
            };
            if !missing.junior && !missing.senior {
                return Err(ResourceObservationError::Tracks);
            }
            for (selected, resources) in [
                (missing.junior, tier.junior_items),
                (missing.senior, tier.senior_items),
            ] {
                for &(bid, count) in resources {
                    if bid == 0 || count == 0 {
                        return Err(ResourceObservationError::Tracks);
                    }
                    if selected {
                        add_amount(&mut items, bid, count)?;
                    }
                }
            }
            tracks.insert(tier.reward_id, missing);
        }
        if tracks.is_empty() {
            return Err(ResourceObservationError::Tracks);
        }
        Ok(Self {
            asset_fields,
            items,
            tracks,
        })
    }

    #[cfg(test)]
    pub(crate) fn expected_items(&self) -> &BTreeMap<u32, u64> {
        &self.items
    }
    pub(crate) fn diamond_return(&self) -> u64 {
        self.items.get(&3).copied().unwrap_or(0)
    }
    #[cfg(test)]
    pub(crate) fn missing_tracks(&self) -> &BTreeMap<u32, MissingTracks> {
        &self.tracks
    }
}

/// Does not count state-confirmed claims, clear pending, or prove ACK/state identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ObservedResourceDelivery {
    before_id: Uuid,
    after_id: Uuid,
    minimum_total_diamonds: u64,
    expected_items: BTreeMap<u32, u64>,
    tracks: BTreeMap<u32, MissingTracks>,
}

#[cfg(test)]
impl ObservedResourceDelivery {
    pub(crate) fn minimum_total_diamonds(&self) -> u64 {
        self.minimum_total_diamonds
    }
    pub(crate) fn expected_items(&self) -> &BTreeMap<u32, u64> {
        &self.expected_items
    }
    pub(crate) fn missing_tracks(&self) -> &BTreeMap<u32, MissingTracks> {
        &self.tracks
    }
}

fn nondecreasing(before: &BTreeMap<u32, u64>, after: &BTreeMap<u32, u64>) -> bool {
    before
        .iter()
        .all(|(bid, count)| after.get(bid).copied().unwrap_or(0) >= *count)
}

fn resource_amount(
    snapshot: &ResourceSnapshot,
    other: &ResourceSnapshot,
    asset_fields: &AssetFields,
    bid: u32,
) -> Result<u64> {
    if let Some(field) = asset_fields.0.get(&bid) {
        return snapshot.assets.amount(field);
    }
    let pool = if snapshot.holiday.contains_key(&bid) || other.holiday.contains_key(&bid) {
        &snapshot.holiday
    } else {
        &snapshot.bag_totals
    };
    Ok(pool.get(&bid).copied().unwrap_or(0))
}

pub(crate) fn observe_final_delivery(
    before: &ResourceSnapshot,
    after: &ResourceSnapshot,
    last_claim_wire_cursor: u64,
    activation: Option<&ObservedActivationDebit>,
    expected: &ExpectedDelivery,
) -> Result<ObservedResourceDelivery> {
    compare_window(before, after, last_claim_wire_cursor)?;
    let cost = match activation {
        Some(debit)
            if debit.baseline_id == before.observation_id
                && debit.session_nonce == before.session_nonce
                && debit.wire_cursor < last_claim_wire_cursor
                && debit.after_cursor <= last_claim_wire_cursor
                && debit.assets_cursor <= after.assets_cursor =>
        {
            compare_window(&debit.debit_snapshot, after, last_claim_wire_cursor)?;
            debit.cost
        }
        Some(_) => return Err(ResourceObservationError::ForeignObservation),
        None => 0,
    };
    let minimum_total_diamonds = before
        .assets
        .total_diamonds()?
        .checked_sub(cost)
        .ok_or(ResourceObservationError::Debit)?
        .checked_add(expected.diamond_return())
        .ok_or(ResourceObservationError::Overflow)?;
    if after.assets.total_diamonds()? < minimum_total_diamonds {
        return Err(ResourceObservationError::MissingDelivery(3));
    }
    if !nondecreasing(&before.bag_totals, &after.bag_totals)
        || !nondecreasing(&before.holiday, &after.holiday)
    {
        return Err(ResourceObservationError::UnrelatedReduction);
    }
    if expected.diamond_return() != 0 && after.assets_cursor <= last_claim_wire_cursor {
        return Err(ResourceObservationError::FreshAssets);
    }
    for (&bid, &count) in &expected.items {
        if bid == 3 {
            continue;
        }
        let old = resource_amount(before, after, &expected.asset_fields, bid)?;
        let new = resource_amount(after, before, &expected.asset_fields, bid)?;
        if new
            < old
                .checked_add(count)
                .ok_or(ResourceObservationError::Overflow)?
        {
            return Err(ResourceObservationError::MissingDelivery(bid));
        }
        if expected.asset_fields.0.contains_key(&bid)
            && after.assets_cursor <= last_claim_wire_cursor
        {
            return Err(ResourceObservationError::FreshAssets);
        }
    }
    Ok(ObservedResourceDelivery {
        before_id: before.observation_id,
        after_id: after.observation_id,
        minimum_total_diamonds,
        expected_items: expected.items.clone(),
        tracks: expected.tracks.clone(),
    })
}

#[cfg(test)]
#[path = "pass_resources_tests.rs"]
mod tests;

#[path = "pass_resource_record.rs"]
pub(crate) mod receipt_record;
