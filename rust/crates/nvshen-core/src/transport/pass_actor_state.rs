//! Private receive-time observations. No requests, mutation authority or receipts.
use super::Packet;
use crate::{
    assets::{SessionNonce, Snapshot as AssetProjection},
    battlepass::{Rules, State},
    codec::Codec,
    economic_resources::complete_native_packet,
    inventory::battlepass::{
        BagPageInput, FullAssets, PacketBatch, ResourceInput, ResourceObservationError,
        ResourceSnapshot,
    },
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::{Duration, Instant},
};
use thiserror::Error;
use uuid::Uuid;

const HISTORY_PACKETS: usize = 4096;
const PAGE_PACKETS: usize = 1024;
const BATCH_BYTES: usize = 8 * 1024 * 1024;
const BAG_QUIET: Duration = Duration::from_millis(250);
const QUERIES: [u16; 4] = [24952, 29331, 29620, 25219];

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(super) enum ObservationError {
    #[error("foreign session, tracker or collection owner")]
    Foreign,
    #[error("receive history is missing a prefix, reordered or duplicated")]
    History,
    #[error("observation time regressed")]
    Time,
    #[error("native packet is incomplete or inconsistent")]
    Packet,
    #[error("holiday history has no valid initial baseline")]
    HolidayBaseline,
    #[error("holiday identities are zero or duplicated")]
    HolidayIdentity,
    #[error("retained packet or byte bound was exceeded")]
    Limit,
    #[error("no unchanged complete native asset observation is available")]
    Assets,
    #[error("required native state observation is unavailable")]
    State,
    #[error("role, activity, inventory or observed resources changed")]
    Changed,
    #[error("native receive buffer is partial")]
    Partial,
    #[error("native bag collection ownership or page order is ambiguous")]
    Ownership,
    #[error("native bag base/supplement order is invalid")]
    Bag,
    #[error("native quiet window has not completed")]
    Quiet,
    #[error("qualified resource validation refused: {0}")]
    Resource(ResourceObservationError),
}

type Result<T> = std::result::Result<T, ObservationError>;

/// Supplied only by the sole Actor, after its existing receive-side epoch updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActorStamp {
    pub(super) nonce: SessionNonce,
    pub(super) cursor: u64,
    pub(super) role_sequence: u64,
    pub(super) inventory_epoch: u64,
    pub(super) activity_epoch: u64,
    pub(super) buffered_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(test)]
pub(super) enum PassDeadline {
    Absolute(u32),
    Remaining { seconds: u32, observed_at: Instant },
    NotApplicable,
}

#[derive(Clone, Debug)]
pub(super) struct StateObservation {
    tracker: Uuid,
    nonce: SessionNonce,
    packet: Packet,
    state: State,
    at: Instant,
    role_sequence: u64,
    activity_epoch: u64,
}

impl StateObservation {
    pub(super) fn packet(&self) -> &Packet {
        &self.packet
    }

    pub(super) fn state(&self) -> &State {
        &self.state
    }

    pub(super) fn sequence(&self) -> u64 {
        self.packet.sequence
    }

    pub(super) fn observed_at(&self) -> Instant {
        self.at
    }

    #[cfg(test)]
    pub(super) fn deadline(&self) -> PassDeadline {
        match self.state.query() {
            24952 => {
                PassDeadline::Absolute(self.state.value()["end_time"].as_u64().unwrap() as u32)
            }
            29331 | 29620 => PassDeadline::Remaining {
                seconds: self.state.value()["end_time"].as_u64().unwrap() as u32,
                observed_at: self.at,
            },
            _ => PassDeadline::NotApplicable,
        }
    }

    pub(super) fn elapsed_to(&self, later: &Self) -> Result<Duration> {
        if self.tracker != later.tracker
            || self.nonce != later.nonce
            || self.state.query() != later.state.query()
            || self.packet.sequence >= later.packet.sequence
        {
            return Err(ObservationError::Foreign);
        }
        if self.role_sequence != later.role_sequence || self.activity_epoch != later.activity_epoch
        {
            return Err(ObservationError::Changed);
        }
        later
            .at
            .checked_duration_since(self.at)
            .ok_or(ObservationError::Time)
    }
}

#[derive(Debug)]
pub(super) struct CollectionOwner {
    tracker: Uuid,
    nonce: SessionNonce,
    number: u64,
}

struct PageWindow {
    command: u16,
    wire_cursor: u64,
    opened_at: Instant,
    last_related_at: Option<Instant>,
    bytes: usize,
    packets: Vec<Packet>,
}

struct CollectedPage {
    command: u16,
    packets: Vec<Packet>,
}

struct Collection {
    number: u64,
    before: ActorStamp,
    failed: Option<ObservationError>,
    pages: Vec<CollectedPage>,
    active: Option<PageWindow>,
}

#[derive(Debug)]
pub(super) struct ResourceObservation {
    tracker: Uuid,
    nonce: SessionNonce,
    revision: u64,
    stamp: ActorStamp,
    states: BTreeMap<u16, StateObservation>,
    resources: ResourceSnapshot,
}

impl ResourceObservation {
    pub(super) fn resources(&self) -> &ResourceSnapshot {
        &self.resources
    }

    pub(super) fn actor_cursor(&self) -> u64 {
        self.stamp.cursor
    }

    pub(super) fn state(&self, query: u16) -> Result<&StateObservation> {
        self.states.get(&query).ok_or(ObservationError::State)
    }
}

pub(super) struct PassActorState {
    identity: Uuid,
    nonce: SessionNonce,
    rules: Rules,
    cursor: u64,
    at: Option<Instant>,
    role_sequence: u64,
    inventory_epoch: u64,
    activity_epoch: u64,
    revision: u64,
    poisoned: Option<ObservationError>,
    holiday: Vec<Packet>,
    holiday_bytes: usize,
    holiday_baseline: bool,
    assets: Option<Packet>,
    assets_dirty: bool,
    states: BTreeMap<u16, StateObservation>,
    next_collection: u64,
    collection: Option<Collection>,
}

impl PassActorState {
    /// Must run at Actor construction, before the first native packet is received.
    pub(super) fn new(nonce: SessionNonce, rules: Rules) -> Self {
        Self {
            identity: Uuid::new_v4(),
            nonce,
            rules,
            cursor: 0,
            at: None,
            role_sequence: 0,
            inventory_epoch: 0,
            activity_epoch: 0,
            revision: 0,
            poisoned: None,
            holiday: Vec::new(),
            holiday_bytes: 0,
            holiday_baseline: false,
            assets: None,
            assets_dirty: true,
            states: BTreeMap::new(),
            next_collection: 0,
            collection: None,
        }
    }

    pub(super) fn pyramid_holiday(&self,nonce:SessionNonce,cursor:u64)->Result<Vec<Packet>> {
        self.healthy()?;if nonce!=self.nonce||cursor!=self.cursor||!self.holiday_baseline||self.holiday.is_empty(){return Err(ObservationError::HolidayBaseline);}Ok(self.holiday.clone())
    }

    fn healthy(&self) -> Result<()> {
        self.poisoned.clone().map_or(Ok(()), Err)
    }

    fn fail_collection(&mut self, error: ObservationError) {
        if let Some(collection) = &mut self.collection {
            collection.failed.get_or_insert(error);
        }
    }

    fn poison<T>(&mut self, error: ObservationError) -> Result<T> {
        self.poisoned.get_or_insert(error.clone());
        self.fail_collection(error.clone());
        Err(error)
    }

    fn advance_revision(&mut self) -> Result<()> {
        let Some(next) = self.revision.checked_add(1) else {
            return self.poison(ObservationError::Limit);
        };
        self.revision = next;
        Ok(())
    }

    fn changed(&mut self) -> Result<()> {
        self.advance_revision()?;
        self.fail_collection(ObservationError::Changed);
        Ok(())
    }

    fn sync_epochs(&mut self, stamp: ActorStamp) -> Result<()> {
        if stamp.inventory_epoch < self.inventory_epoch
            || stamp.activity_epoch < self.activity_epoch
            || stamp.role_sequence < self.role_sequence
            || stamp.role_sequence > stamp.cursor
        {
            return self.poison(ObservationError::History);
        }
        if stamp.inventory_epoch != self.inventory_epoch
            || stamp.activity_epoch != self.activity_epoch
            || stamp.role_sequence != self.role_sequence
        {
            self.changed()?;
            self.inventory_epoch = stamp.inventory_epoch;
            self.activity_epoch = stamp.activity_epoch;
            self.role_sequence = stamp.role_sequence;
        }
        Ok(())
    }

    fn boundary(&mut self, stamp: ActorStamp) -> Result<()> {
        self.healthy()?;
        let error = if stamp.nonce != self.nonce {
            Some(ObservationError::Foreign)
        } else if stamp.cursor != self.cursor || stamp.role_sequence != self.role_sequence {
            Some(ObservationError::History)
        } else if stamp.buffered_bytes != 0 {
            Some(ObservationError::Partial)
        } else {
            None
        };
        if let Some(error) = error {
            self.fail_collection(error.clone());
            return Err(error);
        }
        self.sync_epochs(stamp)
    }

    fn owner(&mut self, owner: &CollectionOwner) -> Result<()> {
        if owner.tracker != self.identity
            || owner.nonce != self.nonce
            || self.collection.as_ref().map(|value| value.number) != Some(owner.number)
        {
            self.fail_collection(ObservationError::Foreign);
            return Err(ObservationError::Foreign);
        }
        self.healthy()?;
        if let Some(error) = self
            .collection
            .as_ref()
            .and_then(|value| value.failed.clone())
        {
            return Err(error);
        }
        Ok(())
    }

    /// Feed every actual receive, including unrelated commands, once and in order.
    pub(super) fn remember(
        &mut self,
        codec: &Codec,
        packet: &Packet,
        at: Instant,
        stamp: ActorStamp,
    ) -> Result<()> {
        self.healthy()?;
        if stamp.nonce != self.nonce {
            return self.poison(ObservationError::Foreign);
        }
        if self.cursor.checked_add(1) != Some(packet.sequence)
            || stamp.cursor != packet.sequence
            || stamp.role_sequence
                != if packet.command == 10301 {
                    packet.sequence
                } else {
                    self.role_sequence
                }
        {
            return self.poison(ObservationError::History);
        }
        if self.at.is_some_and(|previous| at < previous) {
            return self.poison(ObservationError::Time);
        }
        let activity_type = if packet.command == 16607 {
            match complete_native_packet(codec, packet)
                .ok()
                .and_then(|raw| raw.get("type"))
                .and_then(Value::as_u64)
                .filter(|value| *value <= u64::from(u8::MAX))
            {
                Some(value) => Some(value),
                None => return self.poison(ObservationError::Packet),
            }
        } else {
            None
        };
        if ([10510, 10511, 10512].contains(&packet.command)
            && self
                .inventory_epoch
                .checked_add(1)
                .is_none_or(|next| stamp.inventory_epoch < next))
            || (activity_type == Some(0)
                && self
                    .activity_epoch
                    .checked_add(1)
                    .is_none_or(|next| stamp.activity_epoch < next))
        {
            return self.poison(ObservationError::History);
        }
        self.cursor = packet.sequence;
        self.at = Some(at);
        self.sync_epochs(stamp)?;
        match packet.command {
            10310 => self.poison(ObservationError::Changed),
            10301 => {
                self.assets_dirty = true;
                if complete_native_packet(codec, packet).is_err() {
                    return self.poison(ObservationError::Packet);
                }
                Ok(())
            }
            10350 | 10351 => self.remember_holiday(codec, packet),
            10302 => self.remember_assets(codec, packet),
            10305 => self.remember_asset_update(codec, packet),
            query if QUERIES.contains(&query) => {
                self.changed()?;
                let parsed = complete_native_packet(codec, packet)
                    .map_err(|_| ObservationError::Packet)
                    .and_then(|raw| {
                        State::parse(query, raw.clone(), &self.rules)
                            .map_err(|_| ObservationError::State)
                    });
                self.states.remove(&query);
                let state = parsed?;
                self.states.insert(
                    query,
                    StateObservation {
                        tracker: self.identity,
                        nonce: self.nonce,
                        packet: packet.clone(),
                        state,
                        at,
                        role_sequence: self.role_sequence,
                        activity_epoch: self.activity_epoch,
                    },
                );
                Ok(())
            }
            10500..=10505 => self.remember_bag(codec, packet, at),
            _ => Ok(()),
        }
    }

    fn remember_holiday(&mut self, codec: &Codec, packet: &Packet) -> Result<()> {
        self.changed()?;
        let Ok(value) = complete_native_packet(codec, packet) else {
            return self.poison(ObservationError::Packet);
        };
        let Some(rows) = value.get("holiday_assets").and_then(Value::as_array) else {
            return self.poison(ObservationError::Packet);
        };
        let mut seen = BTreeSet::new();
        for row in rows {
            let Some(id) = row.get("id").and_then(Value::as_u64).filter(|id| *id > 0) else {
                return self.poison(ObservationError::HolidayIdentity);
            };
            if !seen.insert(id) {
                return self.poison(ObservationError::HolidayIdentity);
            }
        }
        if packet.command == 10351 && !self.holiday_baseline {
            return self.poison(ObservationError::HolidayBaseline);
        }
        let Some(bytes) = self.holiday_bytes.checked_add(packet.body.len()) else {
            return self.poison(ObservationError::Limit);
        };
        if self.holiday.len() >= HISTORY_PACKETS || bytes > BATCH_BYTES {
            return self.poison(ObservationError::Limit);
        }
        self.holiday_bytes = bytes;
        self.holiday_baseline = true;
        self.holiday.push(packet.clone());
        Ok(())
    }

    fn remember_assets(&mut self, codec: &Codec, packet: &Packet) -> Result<()> {
        self.changed()?;
        self.assets_dirty = true;
        self.assets = None;
        let value = complete_native_packet(codec, packet).map_err(|_| ObservationError::Packet)?;
        serde_json::from_value::<FullAssets>(value.clone())
            .map_err(|_| ObservationError::Assets)?;
        self.assets = Some(packet.clone());
        self.assets_dirty = false;
        Ok(())
    }

    fn remember_asset_update(&mut self, codec: &Codec, packet: &Packet) -> Result<()> {
        let value = match complete_native_packet(codec, packet) {
            Ok(value) => value,
            Err(_) => {
                self.assets_dirty = true;
                self.changed()?;
                return Err(ObservationError::Packet);
            }
        };
        let unchanged = self.assets.as_ref().is_some_and(|full| {
            let mut projection = AssetProjection::full(full.sequence, full.data.clone());
            projection.apply(packet.sequence, Some(value));
            let labels = asset_labels();
            let known = value["assets"].as_array().is_some_and(|rows| {
                rows.iter().all(|row| {
                    row["label"]
                        .as_u64()
                        .and_then(|label| u8::try_from(label).ok())
                        .and_then(|label| labels.get(&label))
                        .is_some_and(|field| {
                            full.data.as_ref().and_then(|raw| raw.get(field)).is_some()
                        })
                })
            });
            known && projection.data.is_some() && projection.data == full.data
        });
        if !unchanged {
            self.assets_dirty = true;
            self.changed()?;
        }
        Ok(())
    }

    fn remember_bag(&mut self, codec: &Codec, packet: &Packet, at: Instant) -> Result<()> {
        self.advance_revision()?;
        if complete_native_packet(codec, packet).is_err() {
            self.fail_collection(ObservationError::Packet);
            return Err(ObservationError::Packet);
        }
        let Some(collection) = &mut self.collection else {
            return Ok(());
        };
        if let Some(error) = &collection.failed {
            return Err(error.clone());
        }
        let Some(window) = &mut collection.active else {
            collection.failed = Some(ObservationError::Ownership);
            return Err(ObservationError::Ownership);
        };
        let supplement = supplement(window.command);
        let error = if at < window.opened_at {
            Some(ObservationError::Time)
        } else if packet.sequence <= window.wire_cursor
            || packet.command != window.command && Some(packet.command) != supplement
        {
            Some(ObservationError::Ownership)
        } else if packet.command == window.command && !window.packets.is_empty()
            || packet.command != window.command && window.packets.is_empty()
        {
            Some(ObservationError::Bag)
        } else if window.packets.len() >= PAGE_PACKETS
            || window
                .bytes
                .checked_add(packet.body.len())
                .is_none_or(|bytes| bytes > BATCH_BYTES)
        {
            Some(ObservationError::Limit)
        } else {
            None
        };
        if let Some(error) = error {
            collection.failed = Some(error.clone());
            return Err(error);
        }
        window.bytes += packet.body.len();
        window.last_related_at = Some(at);
        window.packets.push(packet.clone());
        Ok(())
    }

    pub(super) fn state(&mut self, stamp: ActorStamp, query: u16) -> Result<&StateObservation> {
        self.boundary(stamp)?;
        self.states
            .get(&query)
            .filter(|state| {
                state.role_sequence == self.role_sequence
                    && state.activity_epoch == self.activity_epoch
            })
            .ok_or(ObservationError::State)
    }

    pub(super) fn begin_resources(&mut self, stamp: ActorStamp) -> Result<CollectionOwner> {
        self.boundary(stamp)?;
        if self.collection.is_some() {
            self.fail_collection(ObservationError::Ownership);
            return Err(ObservationError::Ownership);
        }
        if self.role_sequence == 0 {
            return Err(ObservationError::State);
        }
        if self.assets_dirty || self.assets.is_none() {
            return Err(ObservationError::Assets);
        }
        if !self.holiday_baseline {
            return Err(ObservationError::HolidayBaseline);
        }
        let Some(number) = self.next_collection.checked_add(1) else {
            return self.poison(ObservationError::Limit);
        };
        self.next_collection = number;
        self.collection = Some(Collection {
            number,
            before: stamp,
            failed: None,
            pages: Vec::with_capacity(4),
            active: None,
        });
        Ok(CollectionOwner {
            tracker: self.identity,
            nonce: self.nonce,
            number,
        })
    }

    /// Called after drain, immediately before the owned collect_bag send.
    pub(super) fn begin_page(
        &mut self,
        owner: &CollectionOwner,
        stamp: ActorStamp,
        command: u16,
        at: Instant,
    ) -> Result<()> {
        self.boundary(stamp)?;
        self.owner(owner)?;
        if self.at.is_some_and(|received| at < received) {
            self.fail_collection(ObservationError::Time);
            return Err(ObservationError::Time);
        }
        let collection = self.collection.as_mut().unwrap();
        if collection.active.is_some() || command != 10500 + collection.pages.len() as u16 {
            collection.failed = Some(ObservationError::Ownership);
            return Err(ObservationError::Ownership);
        }
        collection.active = Some(PageWindow {
            command,
            wire_cursor: self.cursor,
            opened_at: at,
            last_related_at: None,
            bytes: 0,
            packets: Vec::new(),
        });
        self.at = Some(at);
        Ok(())
    }

    /// Called only on the original collect_bag success, never on a perform/cache reply.
    pub(super) fn finish_page(
        &mut self,
        owner: &CollectionOwner,
        stamp: ActorStamp,
        command: u16,
        returned: &[Packet],
        at: Instant,
    ) -> Result<()> {
        self.boundary(stamp)?;
        self.owner(owner)?;
        let collection = self.collection.as_mut().unwrap();
        let Some(window) = &collection.active else {
            collection.failed = Some(ObservationError::Ownership);
            return Err(ObservationError::Ownership);
        };
        let error = if window.command != command
            || window.packets.is_empty()
            || returned.len() != window.packets.len()
            || !returned
                .iter()
                .zip(&window.packets)
                .all(|(left, right)| same_packet(left, right))
        {
            Some(ObservationError::Ownership)
        } else if at < window.opened_at || self.at.is_some_and(|received| at < received) {
            Some(ObservationError::Time)
        } else if window
            .last_related_at
            .and_then(|last| at.checked_duration_since(last))
            .is_none_or(|elapsed| elapsed < BAG_QUIET)
        {
            Some(ObservationError::Quiet)
        } else {
            None
        };
        if let Some(error) = error {
            collection.failed = Some(error.clone());
            return Err(error);
        }
        let window = collection.active.take().unwrap();
        collection.pages.push(CollectedPage {
            command,
            packets: window.packets,
        });
        self.at = Some(at);
        Ok(())
    }

    /// Must follow a successful final native drain and the parent's scope checks.
    pub(super) fn finish_resources(
        &mut self,
        codec: &Codec,
        owner: &CollectionOwner,
        stamp: ActorStamp,
    ) -> Result<ResourceObservation> {
        self.boundary(stamp)?;
        self.owner(owner)?;
        let collection = self.collection.as_ref().unwrap();
        if collection.active.is_some() || collection.pages.len() != 4 {
            self.fail_collection(ObservationError::Ownership);
            return Err(ObservationError::Ownership);
        }
        if self.assets_dirty {
            self.fail_collection(ObservationError::Assets);
            return Err(ObservationError::Assets);
        }
        let assets = self.assets.as_ref().ok_or(ObservationError::Assets)?;
        let pages: Vec<_> = collection
            .pages
            .iter()
            .map(|page| BagPageInput {
                command: page.command,
                batch: batch(&page.packets),
            })
            .collect();
        let resource_cursor = collection
            .pages
            .iter()
            .flat_map(|page| &page.packets)
            .chain(std::iter::once(assets))
            .chain(self.holiday.iter())
            .map(|packet| packet.sequence)
            .max()
            .ok_or(ObservationError::History)?;
        let resources = ResourceSnapshot::parse(
            codec,
            ResourceInput {
                session_nonce: self.nonce,
                resource_cursor,
                inventory_epoch_before: collection.before.inventory_epoch,
                inventory_epoch_after: self.inventory_epoch,
                pages: &pages,
                assets,
                holiday_history: batch(&self.holiday),
            },
        )
        .map_err(ObservationError::Resource);
        let resources = match resources {
            Ok(resources) => resources,
            Err(error) => {
                self.fail_collection(error.clone());
                return Err(error);
            }
        };
        let states = self
            .states
            .iter()
            .filter(|(_, state)| {
                state.role_sequence == self.role_sequence
                    && state.activity_epoch == self.activity_epoch
            })
            .map(|(&query, state)| (query, state.clone()))
            .collect();
        self.collection = None;
        Ok(ResourceObservation {
            tracker: self.identity,
            nonce: self.nonce,
            revision: self.revision,
            stamp,
            states,
            resources,
        })
    }

    pub(super) fn check_observation(
        &mut self,
        stamp: ActorStamp,
        observation: &ResourceObservation,
    ) -> Result<()> {
        self.boundary(stamp)?;
        if observation.tracker != self.identity || observation.nonce != self.nonce {
            return Err(ObservationError::Foreign);
        }
        if observation.revision != self.revision
            || observation.stamp.inventory_epoch != self.inventory_epoch
            || observation.stamp.activity_epoch != self.activity_epoch
            || observation.stamp.role_sequence != self.role_sequence
        {
            return Err(ObservationError::Changed);
        }
        Ok(())
    }

    /// A send/read failure, cancellation or failed drain cannot close a page successfully.
    pub(super) fn invalidate_input(&mut self) -> Result<()> {
        self.changed()
    }

    pub(super) fn abort_resources(&mut self, owner: &CollectionOwner) -> Result<()> {
        if owner.tracker != self.identity
            || owner.nonce != self.nonce
            || self.collection.as_ref().map(|value| value.number) != Some(owner.number)
        {
            self.fail_collection(ObservationError::Foreign);
            return Err(ObservationError::Foreign);
        }
        self.collection = None;
        Ok(())
    }
}

fn supplement(command: u16) -> Option<u16> {
    match command {
        10500 => Some(10504),
        10501 => Some(10505),
        _ => None,
    }
}

fn same_packet(left: &Packet, right: &Packet) -> bool {
    left.sequence == right.sequence
        && left.command == right.command
        && left.body == right.body
        && left.data == right.data
        && left.tail == right.tail
}

fn batch(packets: &[Packet]) -> PacketBatch<'_> {
    PacketBatch {
        first_sequence: packets.first().map_or(0, |packet| packet.sequence),
        last_sequence: packets.last().map_or(0, |packet| packet.sequence),
        expected_packets: packets.len(),
        buffered_bytes: 0,
        packets,
    }
}

fn asset_labels() -> &'static BTreeMap<u8, String> {
    static LABELS: OnceLock<BTreeMap<u8, String>> = OnceLock::new();
    LABELS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../data/asset-labels.json"))
            .expect("existing native asset-label mapping")
    })
}

#[cfg(test)]
#[path = "pass_actor_state_tests.rs"]
mod tests;

impl PassActorState{
    pub(super) fn festivalclaim_holiday(&self,nonce:SessionNonce,cursor:u64)->Result<Vec<Packet>>{
        self.healthy()?;if nonce!=self.nonce||cursor!=self.cursor{return Err(ObservationError::Foreign);}
        if self.holiday.is_empty()&&!self.holiday_baseline{return Ok(Vec::new());}self.pyramid_holiday(nonce,cursor)
    }
}
