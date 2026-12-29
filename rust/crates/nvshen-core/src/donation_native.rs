//! Retained native observations and original-action predicates, not send permits.
use super::{
    coin_unchanged, coin_value, digest, DonationState, Error, Fact, GuildReply, Inspection,
    PlannedAction, SelectedRole, SharedActivity,
};
use crate::{
    assets::{CoinSnapshot, SessionNonce},
    codec::Codec,
    economic::{Action, Guild},
    economic_resources::complete_native_packet,
    login::gateway::Role,
    transport::Packet,
};
use std::{collections::VecDeque, time::Instant};
use thiserror::Error as NativeErrorDerive;

const HISTORY_LIMIT: usize = 128;
const HISTORY_BYTES: usize = 1024 * 1024;
const FACT_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, NativeErrorDerive, PartialEq, Eq)]
pub(crate) enum NativeError {
    #[error("retained native donation facts are missing or invalid")]
    Facts,
    #[error("donation observation belongs to another session")]
    Session,
    #[error("retained native donation history is incomplete or evicted")]
    History,
    #[error("original donation facts were not current in one retained observation")]
    Coherence,
    #[error("a later native invalidation contaminated the original donation action")]
    Invalidated,
    #[error("original own donation, box or day counters changed")]
    ProtectedChanged,
    #[error("original role or guild changed")]
    Identity,
    #[error("shared guild activity regressed")]
    Activity,
    #[error("coin and donation cursors do not describe one actor observation")]
    Cursor,
    #[error("the planned action did not pass exact fresh donation preflight")]
    Preflight(#[from] Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvalidationKind {
    Sequence,
    RetentionLimit,
    Role,
    RoleContext,
    Guild,
    GuildContext,
    Own,
    Shared,
    SharedRegression,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DonationInvalidation {
    sequence: u64,
    kind: InvalidationKind,
}

impl DonationInvalidation {
    #[cfg(test)]
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RetainedPacket {
    packet: Packet,
    #[cfg(test)]
    observed_at: Instant,
}

impl RetainedPacket {
    pub(crate) fn packet(&self) -> &Packet {
        &self.packet
    }
    #[cfg(test)]
    pub(crate) fn observed_at(&self) -> Instant {
        self.observed_at
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DonationPackets {
    role: Option<RetainedPacket>,
    guild: Option<RetainedPacket>,
    own: Option<RetainedPacket>,
    shared: Option<RetainedPacket>,
}

#[cfg(test)]
impl DonationPackets {
    pub(crate) fn role(&self) -> Option<&RetainedPacket> {
        self.role.as_ref()
    }
    pub(crate) fn guild(&self) -> Option<&RetainedPacket> {
        self.guild.as_ref()
    }
    pub(crate) fn own(&self) -> Option<&RetainedPacket> {
        self.own.as_ref()
    }
    pub(crate) fn shared(&self) -> Option<&RetainedPacket> {
        self.shared.as_ref()
    }
}

#[derive(Clone, Debug)]
struct NativeObservation {
    role: Option<u64>,
    guild: Option<u64>,
    own: Option<u64>,
    shared: Option<u64>,
    business_after: u64,
    eligibility_invalid_at: Option<u64>,
}

impl NativeObservation {
    fn capture(snapshot: &DonationSnapshot) -> Self {
        Self {
            role: snapshot
                .packets
                .role
                .as_ref()
                .map(|fact| fact.packet.sequence),
            guild: snapshot
                .packets
                .guild
                .as_ref()
                .map(|fact| fact.packet.sequence),
            own: snapshot
                .packets
                .own
                .as_ref()
                .map(|fact| fact.packet.sequence),
            shared: snapshot
                .packets
                .shared
                .as_ref()
                .map(|fact| fact.packet.sequence),
            business_after: snapshot.business_after,
            eligibility_invalid_at: snapshot.eligibility_invalid_at,
        }
    }

    fn matches(&self, original: &Inspection) -> Result<(), NativeError> {
        let state = original.state.as_ref().ok_or(NativeError::Facts)?;
        let shared = self
            .shared
            .filter(|sequence| *sequence > state.full.sequence);
        if self.role != Some(original.native_role.sequence)
            || self.guild != Some(original.overview.sequence)
            || self.own != Some(state.full.sequence)
            || shared != state.shared.as_ref().map(|fact| fact.fact.sequence)
            || original.overview.sequence <= self.business_after
            || self
                .eligibility_invalid_at
                .is_some_and(|at| state.full.sequence <= at)
        {
            return Err(NativeError::Coherence);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct NativeEvent {
    sequence: u64,
    retained: Option<RetainedPacket>,
    invalidation: Option<InvalidationKind>,
    observation: NativeObservation,
}

#[derive(Clone, Debug)]
pub(crate) struct DonationSnapshot {
    nonce: SessionNonce,
    cursor: u64,
    packets: DonationPackets,
    last_invalidation: Option<DonationInvalidation>,
    business_after: u64,
    eligibility_invalid_at: Option<u64>,
    history_floor: u64,
    history_bytes: usize,
    history: VecDeque<NativeEvent>,
}

impl DonationSnapshot {
    pub(crate) fn session_nonce(&self) -> SessionNonce {
        self.nonce
    }
    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }
    #[cfg(test)]
    pub(crate) fn packets(&self) -> &DonationPackets {
        &self.packets
    }
    pub(crate) fn last_invalidation(&self) -> Option<&DonationInvalidation> {
        self.last_invalidation.as_ref()
    }

    fn history_after(&self, cursor: u64) -> Result<Vec<&NativeEvent>, NativeError> {
        if cursor < self.history_floor || cursor > self.cursor {
            return Err(NativeError::History);
        }
        let events: Vec<_> = self
            .history
            .iter()
            .filter(|event| event.sequence > cursor)
            .collect();
        let mut next = cursor;
        for event in &events {
            if next.checked_add(1) != Some(event.sequence) {
                return Err(NativeError::History);
            }
            next = event.sequence;
        }
        if next != self.cursor {
            return Err(NativeError::History);
        }
        Ok(events)
    }

    fn retained_at(&self, sequence: u64) -> Option<&RetainedPacket> {
        self.history
            .iter()
            .find(|event| event.sequence == sequence)
            .and_then(|event| event.retained.as_ref())
            .or_else(|| {
                [
                    self.packets.role.as_ref(),
                    self.packets.guild.as_ref(),
                    self.packets.own.as_ref(),
                    self.packets.shared.as_ref(),
                ]
                .into_iter()
                .flatten()
                .find(|retained| retained.packet.sequence == sequence)
            })
    }

    fn own_state(&self, codec: &Codec) -> Result<DonationState, NativeError> {
        let own = self.packets.own.as_ref().ok_or(NativeError::Facts)?;
        if self
            .eligibility_invalid_at
            .is_some_and(|at| own.packet.sequence <= at)
        {
            return Err(NativeError::Facts);
        }
        let mut state =
            DonationState::from_packet(codec, &own.packet).map_err(|_| NativeError::Facts)?;
        if let Some(shared) = &self.packets.shared {
            if shared.packet.sequence > own.packet.sequence {
                state = SharedActivity::from_packet(codec, &shared.packet)
                    .and_then(|shared| shared.apply_to(&state))
                    .map_err(|_| NativeError::Facts)?;
            }
        }
        Ok(state)
    }

    pub(crate) fn inspection(&self, codec: &Codec) -> Result<Inspection, NativeError> {
        let role = self
            .packets
            .role
            .as_ref()
            .ok_or(NativeError::Facts)?
            .packet();
        let selected = native_role(codec, role).map_err(|_| NativeError::Facts)?;
        let guild = self
            .packets
            .guild
            .as_ref()
            .ok_or(NativeError::Facts)?
            .packet();
        if guild.sequence <= self.business_after {
            return Err(NativeError::Facts);
        }
        let member = guild_context(codec, guild)
            .map_err(|_| NativeError::Facts)?
            .0
            > 0;
        let own = if member {
            Some(
                self.packets
                    .own
                    .as_ref()
                    .ok_or(NativeError::Facts)?
                    .packet(),
            )
        } else {
            if self
                .packets
                .own
                .as_ref()
                .is_some_and(|own| own.packet.sequence > guild.sequence)
            {
                return Err(NativeError::Facts);
            }
            None
        };
        let mut inspection = Inspection::from_packets(codec, &selected, role, guild, own)
            .map_err(|_| NativeError::Facts)?;
        if inspection.guild().is_some() {
            inspection.state = Some(self.own_state(codec)?);
        }
        Ok(inspection)
    }
}

pub(crate) struct DonationTracker {
    snapshot: DonationSnapshot,
}

impl DonationTracker {
    pub(crate) fn new(nonce: SessionNonce) -> Self {
        Self {
            snapshot: DonationSnapshot {
                nonce,
                cursor: 0,
                packets: DonationPackets::default(),
                last_invalidation: None,
                business_after: 0,
                eligibility_invalid_at: None,
                history_floor: 0,
                history_bytes: 0,
                history: VecDeque::new(),
            },
        }
    }

    pub(crate) fn snapshot(&self) -> DonationSnapshot {
        self.snapshot.clone()
    }

    fn invalidate(&mut self, sequence: u64, kind: InvalidationKind) {
        self.snapshot.last_invalidation = Some(DonationInvalidation { sequence, kind });
    }

    fn record(
        &mut self,
        sequence: u64,
        retained: Option<RetainedPacket>,
        invalidation: Option<InvalidationKind>,
    ) {
        // Capture the actual post-packet slots before later input can replace them.
        let event = NativeEvent {
            sequence,
            retained,
            invalidation,
            observation: NativeObservation::capture(&self.snapshot),
        };
        self.snapshot.history_bytes += event
            .retained
            .as_ref()
            .map_or(0, |retained| retained.packet.body.len());
        self.snapshot.history.push_back(event);
        while self.snapshot.history.len() > HISTORY_LIMIT
            || self.snapshot.history_bytes > HISTORY_BYTES
        {
            if let Some(old) = self.snapshot.history.pop_front() {
                self.snapshot.history_bytes -= old
                    .retained
                    .as_ref()
                    .map_or(0, |retained| retained.packet.body.len());
                self.snapshot.history_floor = self.snapshot.history_floor.max(old.sequence);
            }
        }
    }

    /// The sole actor must offer every accepted packet, not only donation frames.
    pub(crate) fn remember(&mut self, codec: &Codec, packet: &Packet, _observed_at: Instant) {
        let ordered = self.snapshot.cursor.checked_add(1) == Some(packet.sequence);
        self.snapshot.cursor = self.snapshot.cursor.max(packet.sequence);
        if !ordered {
            self.snapshot.packets = DonationPackets::default();
            self.snapshot.business_after = self.snapshot.cursor;
            self.snapshot.eligibility_invalid_at = Some(self.snapshot.cursor);
            self.snapshot.history.clear();
            self.snapshot.history_bytes = 0;
            self.snapshot.history_floor = self.snapshot.cursor;
            self.invalidate(self.snapshot.cursor, InvalidationKind::Sequence);
            return;
        }
        let relevant = [10301, 13518, 13523, 13575].contains(&packet.command);
        if relevant && packet.body.len() > FACT_BYTES {
            self.snapshot.packets = DonationPackets::default();
            self.snapshot.business_after = packet.sequence;
            self.snapshot.eligibility_invalid_at = Some(packet.sequence);
            self.invalidate(packet.sequence, InvalidationKind::RetentionLimit);
            self.record(
                packet.sequence,
                None,
                Some(InvalidationKind::RetentionLimit),
            );
            return;
        }
        let retained = relevant.then(|| RetainedPacket {
            packet: packet.clone(),
            #[cfg(test)]
            observed_at: _observed_at,
        });
        let previous_activity = [13523, 13575]
            .contains(&packet.command)
            .then(|| {
                self.snapshot
                    .inspection(codec)
                    .ok()
                    .and_then(|inspection| inspection.state().map(DonationState::activity))
            })
            .flatten();
        let invalidation = match packet.command {
            10301 => {
                let old = self
                    .snapshot
                    .packets
                    .role
                    .as_ref()
                    .and_then(|old| role_context(codec, &old.packet).ok());
                let current = role_context(codec, packet);
                let failure = match current {
                    Err(_) => Some(InvalidationKind::Role),
                    Ok(current) if old.as_ref().is_some_and(|old| old != &current) => {
                        Some(InvalidationKind::RoleContext)
                    }
                    _ => None,
                };
                if failure.is_some() {
                    self.snapshot.business_after = packet.sequence;
                }
                self.snapshot.packets.role = retained.clone();
                failure
            }
            13518 => {
                let old = self
                    .snapshot
                    .packets
                    .guild
                    .as_ref()
                    .and_then(|old| guild_context(codec, &old.packet).ok());
                let current = guild_context(codec, packet);
                let failure = match current {
                    Err(_) => Some(InvalidationKind::Guild),
                    Ok(current) if old.as_ref().is_some_and(|old| old != &current) => {
                        Some(InvalidationKind::GuildContext)
                    }
                    _ => None,
                };
                self.snapshot.packets.guild = retained.clone();
                failure
            }
            13523 => {
                let current = DonationState::from_packet(codec, packet);
                let failure = match &current {
                    Err(_) => Some(InvalidationKind::Own),
                    Ok(current)
                        if previous_activity.is_some_and(|old| current.activity() < old) =>
                    {
                        Some(InvalidationKind::SharedRegression)
                    }
                    _ => None,
                };
                self.snapshot.packets.own = retained.clone();
                if current.is_ok() {
                    self.snapshot.eligibility_invalid_at = None;
                }
                if failure.is_some() {
                    self.snapshot.eligibility_invalid_at = Some(packet.sequence);
                }
                failure
            }
            13575 => {
                let current = SharedActivity::from_packet(codec, packet);
                let failure = match &current {
                    Err(_) => Some(InvalidationKind::Shared),
                    Ok(shared) if previous_activity.is_some_and(|old| shared.activity < old) => {
                        Some(InvalidationKind::SharedRegression)
                    }
                    _ => None,
                };
                self.snapshot.packets.shared = retained.clone();
                if failure.is_some() {
                    self.snapshot.eligibility_invalid_at = Some(packet.sequence);
                }
                failure
            }
            _ => None,
        };
        if let Some(kind) = invalidation {
            self.invalidate(packet.sequence, kind);
        }
        self.record(packet.sequence, retained, invalidation);
    }
}

fn native_role(codec: &Codec, packet: &Packet) -> Result<Role, Error> {
    if packet.command != 10301 {
        return Err(Error::Packet);
    }
    let data = complete_native_packet(codec, packet).map_err(|_| Error::Packet)?;
    let role = Role {
        rid: data["rid"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .ok_or(Error::Identity)?,
        server_id: data["srv_id"].as_str().ok_or(Error::Identity)?.into(),
        name: data["name"].as_str().ok_or(Error::Identity)?.into(),
        level: data["lev"]
            .as_u64()
            .and_then(|level| u16::try_from(level).ok())
            .ok_or(Error::Identity)?,
    };
    SelectedRole::selected(&role)?;
    Ok(role)
}

fn role_context(codec: &Codec, packet: &Packet) -> Result<(SelectedRole, u32, String), Error> {
    let role = native_role(codec, packet)?;
    let data = complete_native_packet(codec, packet).map_err(|_| Error::Packet)?;
    let gid = data["gid"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .ok_or(Error::Identity)?;
    let server = data["gsrv_id"].as_str().ok_or(Error::Identity)?;
    if gid > 0 {
        Guild::new(gid, server).map_err(|_| Error::Identity)?;
    }
    Ok((SelectedRole::selected(&role)?, gid, server.into()))
}

fn guild_context(codec: &Codec, packet: &Packet) -> Result<(u32, String), Error> {
    if packet.command != 13518 {
        return Err(Error::Packet);
    }
    let data = complete_native_packet(codec, packet).map_err(|_| Error::Packet)?;
    let reply: GuildReply = serde_json::from_value(data.clone()).map_err(|_| Error::Packet)?;
    if reply.gid > 0 {
        Guild::new(reply.gid, &reply.gsrv_id).map_err(|_| Error::Identity)?;
    }
    Ok((reply.gid, reply.gsrv_id))
}

fn matches_fact(codec: &Codec, snapshot: &DonationSnapshot, fact: &Fact) -> bool {
    snapshot.retained_at(fact.sequence).is_some_and(|retained| {
        let packet = retained.packet();
        packet.command == fact.command
            && digest(&packet.body) == fact.body_sha256
            && complete_native_packet(codec, packet).ok() == Some(&fact.data)
    })
}

fn original_facts_retained(
    codec: &Codec,
    snapshot: &DonationSnapshot,
    inspection: &Inspection,
) -> Result<(), NativeError> {
    let state = inspection.state.as_ref().ok_or(NativeError::Facts)?;
    if !matches_fact(codec, snapshot, &inspection.native_role)
        || !matches_fact(codec, snapshot, &inspection.overview)
        || !matches_fact(codec, snapshot, &state.full)
        || state
            .shared
            .as_ref()
            .is_some_and(|shared| !matches_fact(codec, snapshot, &shared.fact))
    {
        return Err(NativeError::History);
    }
    let original = snapshot
        .history
        .iter()
        .find(|event| event.sequence == inspection.cursor())
        .ok_or(NativeError::History)?;
    original.observation.matches(inspection)?;
    window_unchanged(codec, snapshot, inspection.cursor(), inspection)?;
    Ok(())
}

fn check_identity(
    codec: &Codec,
    packet: &Packet,
    original: &Inspection,
) -> Result<(), NativeError> {
    let guild = original.guild.as_ref().ok_or(NativeError::Facts)?;
    match packet.command {
        10301 => {
            let (selected, gid, server) =
                role_context(codec, packet).map_err(|_| NativeError::Identity)?;
            if selected != original.selected || gid != guild.id() || server != guild.server() {
                return Err(NativeError::Identity);
            }
        }
        13518 => {
            if guild_context(codec, packet).map_err(|_| NativeError::Identity)?
                != (guild.id(), guild.server().into())
            {
                return Err(NativeError::Identity);
            }
        }
        _ => return Err(NativeError::Facts),
    }
    Ok(())
}

fn window_unchanged(
    codec: &Codec,
    snapshot: &DonationSnapshot,
    since: u64,
    original: &Inspection,
) -> Result<(), NativeError> {
    let state = original.state.as_ref().ok_or(NativeError::Facts)?;
    let mut activity = state.activity();
    for event in snapshot.history_after(since)? {
        if event.invalidation.is_some() {
            return Err(NativeError::Invalidated);
        }
        let Some(retained) = &event.retained else {
            continue;
        };
        let packet = &retained.packet;
        match packet.command {
            10301 | 13518 => check_identity(codec, packet, original)?,
            13523 => {
                let next =
                    DonationState::from_packet(codec, packet).map_err(|_| NativeError::Facts)?;
                if !state.same_own(&next) {
                    return Err(NativeError::ProtectedChanged);
                }
                if next.activity() < activity {
                    return Err(NativeError::Activity);
                }
                activity = next.activity();
            }
            13575 => {
                let next =
                    SharedActivity::from_packet(codec, packet).map_err(|_| NativeError::Facts)?;
                if next.activity < activity {
                    return Err(NativeError::Activity);
                }
                activity = next.activity;
            }
            _ => return Err(NativeError::Facts),
        }
    }
    Ok(())
}

/// Only the parent PlannedAction helper can produce this private-field predicate.
pub(crate) struct OriginalActionPredicate {
    original: PlannedAction,
    #[cfg(test)]
    selected_packets: DonationPackets,
    prepared: DonationSnapshot,
    coin: CoinSnapshot,
}

impl OriginalActionPredicate {
    pub(super) fn from_planned(
        codec: &Codec,
        action: &PlannedAction,
        facts: &DonationSnapshot,
        coin: &CoinSnapshot,
    ) -> Result<Self, NativeError> {
        if !matches!(
            action.action(),
            Action::DonateCoin { .. } | Action::DonationBox { .. }
        ) {
            return Err(NativeError::Facts);
        }
        let inspection = facts.inspection(codec)?;
        action.check_preflight(&inspection, Some(coin))?;
        let original_coin = action
            .coin
            .as_ref()
            .ok_or(NativeError::Preflight(Error::Resources))?;
        if original_coin.session_nonce() != facts.nonce {
            return Err(NativeError::Session);
        }
        if coin.session_nonce() != facts.nonce {
            return Err(NativeError::Session);
        }
        if facts.cursor == 0 || coin.cursor() != facts.cursor {
            return Err(NativeError::Cursor);
        }
        coin_value(coin)?;
        original_facts_retained(codec, facts, &action.before)?;
        let _selected_packets = DonationPackets {
            role: Some(
                facts
                    .retained_at(action.before.native_role.sequence)
                    .ok_or(NativeError::History)?
                    .clone(),
            ),
            guild: Some(
                facts
                    .retained_at(action.before.overview.sequence)
                    .ok_or(NativeError::History)?
                    .clone(),
            ),
            own: Some(
                facts
                    .retained_at(
                        action
                            .before
                            .state
                            .as_ref()
                            .ok_or(NativeError::Facts)?
                            .full
                            .sequence,
                    )
                    .ok_or(NativeError::History)?
                    .clone(),
            ),
            shared: match &action
                .before
                .state
                .as_ref()
                .ok_or(NativeError::Facts)?
                .shared
            {
                Some(shared) => Some(
                    facts
                        .retained_at(shared.fact.sequence)
                        .ok_or(NativeError::History)?
                        .clone(),
                ),
                None => None,
            },
        };
        Ok(Self {
            #[cfg(test)]
            selected_packets: _selected_packets,
            original: PlannedAction {
                action: action.action.clone(),
                rules: action.rules.clone(),
                before: action.before.clone(),
                coin: action.coin.clone(),
                streamed_coin: action.streamed_coin,
                rewards: action.rewards.clone(),
            },
            prepared: facts.clone(),
            coin: coin.clone(),
        })
    }

    pub(crate) fn check(
        &self,
        codec: &Codec,
        facts: &DonationSnapshot,
        coin: &CoinSnapshot,
    ) -> Result<(), NativeError> {
        if facts.nonce != self.prepared.nonce || coin.session_nonce() != facts.nonce {
            return Err(NativeError::Session);
        }
        if coin.cursor() != facts.cursor || facts.cursor < self.prepared.cursor {
            return Err(NativeError::Cursor);
        }
        if facts.last_invalidation != self.prepared.last_invalidation {
            return Err(NativeError::Invalidated);
        }
        window_unchanged(
            codec,
            facts,
            self.prepared.cursor,
            &self.prepared.inspection(codec)?,
        )?;
        let inspection = facts.inspection(codec)?;
        self.original.check_preflight(&inspection, Some(coin))?;
        coin_unchanged(&self.coin, coin)?;
        Ok(())
    }

    pub(crate) fn action(&self) -> &Action {
        self.original.action()
    }
    #[cfg(test)]
    pub(crate) fn original_packets(&self) -> &DonationPackets {
        &self.selected_packets
    }
    #[cfg(test)]
    pub(crate) fn prepared_packets(&self) -> &DonationPackets {
        &self.prepared.packets
    }
    pub(crate) fn planned_coin(&self) -> &CoinSnapshot {
        &self.coin
    }
    pub(crate) fn captured_cursor(&self) -> u64 {
        self.prepared.cursor
    }
}

#[cfg(test)]
#[path = "donation_native_tests.rs"]
mod tests;

// Append inside the repaired donation::native module, not the parent donation module.

impl DonationSnapshot {
    pub(crate) fn retained_inspection(&self, codec: &Codec) -> Result<Inspection, NativeError> {
        let inspection = self.inspection(codec)?;
        if inspection.guild().is_some() {
            original_facts_retained(codec, self, &inspection)?;
        } else {
            if !matches_fact(codec, self, &inspection.native_role)
                || !matches_fact(codec, self, &inspection.overview)
            {
                return Err(NativeError::History);
            }
            let event = self
                .history
                .iter()
                .find(|event| event.sequence == inspection.cursor())
                .ok_or(NativeError::History)?;
            if event.observation.role != Some(inspection.native_role.sequence)
                || event.observation.guild != Some(inspection.overview.sequence)
                || inspection.overview.sequence <= event.observation.business_after
            {
                return Err(NativeError::Coherence);
            }
            if self
                .history_after(inspection.cursor())?
                .iter()
                .any(|event| event.invalidation.is_some())
            {
                return Err(NativeError::Invalidated);
            }
        }
        Ok(inspection)
    }
}

// Append inside donation::native after the paired retained-inspection helper.

impl OriginalActionPredicate {
    pub(super) fn check_planned(&self, planned: &PlannedAction) -> Result<(), NativeError> {
        let original = &self.original;
        let same_rules = original.rules.revision == planned.rules.revision
            && original.rules.coin_cost == planned.rules.coin_cost
            && original.rules.donation_rewards == planned.rules.donation_rewards
            && original.rules.protocols == planned.rules.protocols
            && original.rules.boxes.len() == planned.rules.boxes.len()
            && original.rules.boxes.iter().all(|(id, rule)| {
                planned.rules.boxes.get(id).is_some_and(|other| {
                    rule.threshold == other.threshold && rule.rewards == other.rewards
                })
            });
        if original.action != planned.action
            || original.before.selected != planned.before.selected
            || original.before.guild != planned.before.guild
            || original.before.evidence() != planned.before.evidence()
            || original.coin != planned.coin
            || original.rewards != planned.rewards
            || !same_rules
        {
            return Err(NativeError::Preflight(Error::Proof));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum PostOutcome {
    Success,
    Rejection,
}

pub(super) struct PostWindow {
    inspection: Inspection,
    evidence: serde_json::Value,
}

impl PostWindow {
    pub(super) fn success(
        codec: &Codec,
        planned: &PlannedAction,
        ack: &Packet,
        wire: &super::send::DonationWireObservation,
        after: &crate::transport::DonationObservation,
    ) -> Result<Self, NativeError> {
        Self::verify(codec, planned, ack, wire, after, PostOutcome::Success)
    }

    pub(super) fn rejection(
        codec: &Codec,
        planned: &PlannedAction,
        ack: &Packet,
        wire: &super::send::DonationWireObservation,
        after: &crate::transport::DonationObservation,
    ) -> Result<Self, NativeError> {
        Self::verify(codec, planned, ack, wire, after, PostOutcome::Rejection)
    }

    pub(super) fn inspection(&self) -> &Inspection {
        &self.inspection
    }

    pub(super) fn evidence(&self) -> &serde_json::Value {
        &self.evidence
    }

    fn verify(
        codec: &Codec,
        planned: &PlannedAction,
        ack: &Packet,
        wire: &super::send::DonationWireObservation,
        after: &crate::transport::DonationObservation,
        outcome: PostOutcome,
    ) -> Result<Self, NativeError> {
        wire.check_planned(planned)
            .map_err(|_| NativeError::Preflight(Error::Proof))?;
        let before = wire.observation();
        let original_coin = planned.coin.as_ref().ok_or(NativeError::Facts)?;
        let native_wire = wire
            .native_guard()
            .wire_assets()
            .ok_or(NativeError::Cursor)?;
        if before.coin().session_nonce() != original_coin.session_nonce()
            || before.donation().session_nonce() != before.coin().session_nonce()
            || after.coin().session_nonce() != before.coin().session_nonce()
            || after.donation().session_nonce() != before.coin().session_nonce()
        {
            return Err(NativeError::Session);
        }
        if wire.cursor() == 0
            || native_wire.sequence() != wire.cursor()
            || before.donation().cursor() != wire.cursor()
            || before.coin().cursor() != wire.cursor()
            || after.donation().cursor() != after.cursor()
            || after.coin().cursor() != after.cursor()
            || ack.sequence <= wire.cursor()
            || after.cursor() <= ack.sequence
        {
            return Err(NativeError::Cursor);
        }
        if after.donation().last_invalidation() != before.donation().last_invalidation() {
            return Err(NativeError::Invalidated);
        }

        let original = before.donation().retained_inspection(codec)?;
        planned.check_preflight(&original, Some(before.coin()))?;
        let old = original.state.as_ref().ok_or(NativeError::Facts)?;
        let expected = exact_post_state(planned, old)?;
        let events = after.donation().history_after(wire.cursor())?;
        if !events.iter().any(|event| event.sequence == ack.sequence) {
            return Err(NativeError::History);
        }

        let mut transitioned = false;
        let mut activity = old.activity();
        let mut transition_sequence = None;
        let mut evidence = Vec::with_capacity(events.len());
        for event in events {
            if event.invalidation.is_some() {
                return Err(NativeError::Invalidated);
            }
            let native = if let Some(retained) = &event.retained {
                let packet = retained.packet();
                match packet.command {
                    10301 | 13518 => check_identity(codec, packet, &original)?,
                    13523 => {
                        let next = DonationState::from_packet(codec, packet)
                            .map_err(|_| NativeError::Facts)?;
                        if next.activity() < activity {
                            return Err(NativeError::Activity);
                        }
                        activity = next.activity();
                        match outcome {
                            PostOutcome::Rejection => {
                                if !old.same_own(&next) {
                                    return Err(NativeError::ProtectedChanged);
                                }
                            }
                            PostOutcome::Success => {
                                if old.same_own(&next) {
                                    if transitioned {
                                        return Err(NativeError::ProtectedChanged);
                                    }
                                } else if expected.same_own(&next) {
                                    if !transitioned {
                                        transition_sequence = Some(event.sequence);
                                    }
                                    transitioned = true;
                                } else {
                                    return Err(NativeError::ProtectedChanged);
                                }
                            }
                        }
                    }
                    13575 => {
                        let next = SharedActivity::from_packet(codec, packet)
                            .map_err(|_| NativeError::Facts)?;
                        if next.activity < activity {
                            return Err(NativeError::Activity);
                        }
                        activity = next.activity;
                    }
                    _ => return Err(NativeError::Facts),
                }
                let data = complete_native_packet(codec, packet).map_err(|_| NativeError::Facts)?;
                Some(serde_json::json!({
                    "command":packet.command,
                    "sequence":packet.sequence,
                    "bodySha256":digest(&packet.body),
                    "data":data,
                }))
            } else {
                None
            };
            evidence.push(serde_json::json!({
                "sequence":event.sequence,
                "native":native,
                "current":{
                    "role":event.observation.role,
                    "guild":event.observation.guild,
                    "own":event.observation.own,
                    "shared":event.observation.shared,
                    "businessAfter":event.observation.business_after,
                    "eligibilityInvalidAt":event.observation.eligibility_invalid_at,
                },
            }));
        }

        let inspection = after.donation().retained_inspection(codec)?;
        let current = inspection.state.as_ref().ok_or(NativeError::Facts)?;
        if !original.same_identity(&inspection) {
            return Err(NativeError::Identity);
        }
        if current.activity() != activity {
            return Err(NativeError::Activity);
        }
        match outcome {
            PostOutcome::Success if !transitioned || !expected.same_own(current) => {
                return Err(NativeError::ProtectedChanged);
            }
            PostOutcome::Rejection if !old.same_own(current) => {
                return Err(NativeError::ProtectedChanged);
            }
            _ => {}
        }
        Ok(Self {
            evidence: serde_json::json!({
                "kind":"continuous-native-donation-window",
                "outcome":match outcome {
                    PostOutcome::Success => "success",
                    PostOutcome::Rejection => "rejection",
                },
                "sessionSha256":digest(format!("{:?}", before.coin().session_nonce()).as_bytes()),
                "wireCursor":wire.cursor(),
                "ackCursor":ack.sequence,
                "postCursor":after.cursor(),
                "postHistoryFloor":after.donation().history_floor,
                "transitionSequence":transition_sequence,
                "wire":original.evidence(),
                "after":inspection.evidence(),
                "events":evidence,
            }),
            inspection,
        })
    }
}

fn exact_post_state(
    planned: &PlannedAction,
    original: &DonationState,
) -> Result<DonationState, NativeError> {
    let mut expected = original.clone();
    match &planned.action {
        Action::DonateCoin { .. } if original.own == [0, 0, 0] => {
            expected.own = [1, 0, 0];
        }
        Action::DonationBox { box_id, .. }
            if planned.rules.ready_boxes(original).first() == Some(box_id) =>
        {
            if !expected.claimed.insert(*box_id) {
                return Err(NativeError::ProtectedChanged);
            }
        }
        _ => return Err(NativeError::Facts),
    }
    Ok(expected)
}
