//! Actor-owned tower facts and continuous observations, never send authority.
use super::{
    digest, fact, BlockReason, CombatState, ConfirmedPrefix, DailyProgress, Fact, IdleReason, Next,
    PlannedBuy, PlannedSweep, ProposedPostState, Quota, RequestPreview, SelectedRole, TowerAck,
    TowerError, TowerInspection, TowerOptions, TowerPackets, TowerPlanner, TowerPreview,
    TowerRules,
};
use crate::{
    assets::{SessionNonce, WalletSnapshot, WalletTracker},
    codec::Codec,
    economic_resources::complete_native_packet,
    login::gateway::Role,
    transport::Packet,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
    time::Instant,
};
use thiserror::Error;
use uuid::Uuid;

const HISTORY_LIMIT: usize = 128;
const HISTORY_BYTES: usize = 1024 * 1024;
const FACT_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum NativeError {
    #[error("the retained tower facts are missing or invalid")]
    Facts,
    #[error("tower observations belong to different native trackers")]
    Foreign,
    #[error("retained tower history is incomplete or evicted")]
    History,
    #[error("the original facts were not current in one native observation")]
    Coherence,
    #[error("an intervening native invalidation contaminated this window")]
    Invalidated,
    #[error("the original protected tower facts changed")]
    ProtectedChanged,
    #[error("the original native role or service day changed")]
    Identity,
    #[error("the exact handoff or acknowledgement window does not match")]
    Window,
    #[error("the actor wallet does not match this native observation")]
    Wallet,
    #[error("the original tower predicate refused this observation: {0}")]
    Parent(#[from] TowerError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvalidationKind {
    Sequence,
    ObservationTime,
    RetentionLimit,
    RawPacket,
    Identity,
    Clock,
    Wallet,
    Disconnected,
    Exhausted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TowerInvalidation {
    ordinal: u64,
    sequence: u64,
    kind: InvalidationKind,
}

#[derive(Clone, Debug)]
pub(crate) struct RetainedPacket {
    packet: Packet,
    observed_at: Instant,
}

impl RetainedPacket {
    pub(crate) fn packet(&self) -> &Packet {
        &self.packet
    }

    pub(crate) fn observed_at(&self) -> Instant {
        self.observed_at
    }
}

#[derive(Clone, Debug, Default)]
struct Slots {
    role: Option<Arc<RetainedPacket>>,
    quota: Option<Arc<RetainedPacket>>,
    daily: Option<Arc<RetainedPacket>>,
    combat: Option<Arc<RetainedPacket>>,
    wallet: Option<Arc<RetainedPacket>>,
    clock: Option<Arc<RetainedPacket>>,
    buy_ack: Option<Arc<RetainedPacket>>,
    sweep_ack: Option<Arc<RetainedPacket>>,
}

impl Slots {
    fn all(&self) -> [Option<&Arc<RetainedPacket>>; 8] {
        [
            self.role.as_ref(),
            self.quota.as_ref(),
            self.daily.as_ref(),
            self.combat.as_ref(),
            self.wallet.as_ref(),
            self.clock.as_ref(),
            self.buy_ack.as_ref(),
            self.sweep_ack.as_ref(),
        ]
    }

    fn insert(&mut self, retained: Arc<RetainedPacket>) {
        let slot = match retained.packet.command {
            10301 => &mut self.role,
            11320 => &mut self.quota,
            10400 => &mut self.daily,
            20030 => &mut self.combat,
            10302 => &mut self.wallet,
            1199 => &mut self.clock,
            11321 => &mut self.buy_ack,
            11324 => &mut self.sweep_ack,
            _ => return,
        };
        *slot = Some(retained);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct SlotIdentities {
    role: Option<u64>,
    quota: Option<u64>,
    daily: Option<u64>,
    combat: Option<u64>,
    wallet: Option<u64>,
    clock: Option<u64>,
    buy_ack: Option<u64>,
    sweep_ack: Option<u64>,
}

impl SlotIdentities {
    fn capture(slots: &Slots) -> Self {
        let sequence = |slot: &Option<Arc<RetainedPacket>>| {
            slot.as_ref().map(|retained| retained.packet.sequence)
        };
        Self {
            role: sequence(&slots.role),
            quota: sequence(&slots.quota),
            daily: sequence(&slots.daily),
            combat: sequence(&slots.combat),
            wallet: sequence(&slots.wallet),
            clock: sequence(&slots.clock),
            buy_ack: sequence(&slots.buy_ack),
            sweep_ack: sequence(&slots.sweep_ack),
        }
    }

    fn matches(&self, original: &TowerInspection) -> bool {
        self.role == Some(original.native_role.sequence)
            && self.quota == Some(original.quota.full.sequence)
            && self.daily == Some(original.daily.full.sequence)
            && self.combat == Some(original.combat.full.sequence)
            && self.wallet == Some(original.full_wallet.sequence)
            && self.clock == Some(original.clock.sequence)
    }

    fn evidence(&self) -> Value {
        json!({
            "role":self.role, "quota":self.quota, "daily":self.daily,
            "combat":self.combat, "wallet":self.wallet, "clock":self.clock,
            "buyAck":self.buy_ack, "sweepAck":self.sweep_ack
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TowerEvent {
    ordinal: u64,
    sequence: u64,
    observed_at: Instant,
    retained: Option<Arc<RetainedPacket>>,
    invalidation: Option<InvalidationKind>,
    slots: SlotIdentities,
    wallet: WalletSnapshot,
}

impl TowerEvent {
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(crate) fn retained(&self) -> Option<&RetainedPacket> {
        self.retained.as_deref()
    }

    pub(crate) fn invalidation(&self) -> Option<InvalidationKind> {
        self.invalidation
    }

    fn evidence(&self) -> Value {
        json!({
            "ordinal":self.ordinal, "sequence":self.sequence,
            "invalidation":self.invalidation.map(|kind| format!("{kind:?}")),
            "currentSlots":self.slots.evidence(),
            "native":self.retained.as_ref().map(|retained| json!({
                "command":retained.packet.command, "sequence":retained.packet.sequence,
                "bodySha256":digest(&retained.packet.body), "data":retained.packet.data
            }))
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TowerSnapshot {
    nonce: SessionNonce,
    origin: Uuid,
    cursor: u64,
    observed_at: Option<Instant>,
    event_cursor: u64,
    history_floor: u64,
    history: VecDeque<TowerEvent>,
    slots: Slots,
    wallet: WalletSnapshot,
    last_invalidation: Option<TowerInvalidation>,
    exhausted: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct OriginalInspection {
    origin: Uuid,
    inspection: TowerInspection,
}

impl OriginalInspection {
    pub(crate) fn inspection(&self) -> &TowerInspection {
        &self.inspection
    }

    pub(crate) fn plan(
        &self,
        rules: TowerRules,
        options: TowerOptions,
    ) -> Result<NativeNext, NativeError> {
        let planner = TowerPlanner::new(rules, options);
        self.plan_prefix(&planner, &ConfirmedPrefix::empty())
    }

    pub(in crate::tower) fn plan_prefix(
        &self,
        planner: &TowerPlanner,
        prefix: &ConfirmedPrefix,
    ) -> Result<NativeNext, NativeError> {
        Ok(match planner.next(Some(&self.inspection), prefix)? {
            Next::Idle(reason) => NativeNext::Idle(reason),
            Next::Preview(preview) => NativeNext::Preview(preview),
            Next::Blocked(reason) => NativeNext::Blocked(reason),
            Next::Sweep(planned) => NativeNext::Sweep(OriginalSweep {
                original: self.clone(),
                planned: *planned,
            }),
            Next::BuyFirst(planned) => NativeNext::BuyFirst(OriginalBuy {
                original: self.clone(),
                planned: *planned,
            }),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum NativeNext {
    Idle(IdleReason),
    Preview(TowerPreview),
    Blocked(BlockReason),
    Sweep(OriginalSweep),
    BuyFirst(OriginalBuy),
}

#[derive(Clone, Debug)]
pub(crate) struct OriginalSweep {
    original: OriginalInspection,
    planned: PlannedSweep,
}

impl OriginalSweep {
    pub(crate) fn preview_evidence(&self, codec: &Codec) -> Result<Value, TowerError> {
        Ok(json!({
            "request":self.request_preview(codec)?.evidence(),
            "missingAuthority":self.planned.missing_authority(),
            "mutationAuthorized":false,
        }))
    }
    pub(crate) fn request_preview(&self, codec: &Codec) -> Result<RequestPreview, TowerError> {
        self.planned.request_preview(codec)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OriginalBuy {
    original: OriginalInspection,
    planned: PlannedBuy,
}

impl OriginalBuy {
    pub(crate) fn preview_evidence(&self, codec: &Codec) -> Result<Value, TowerError> {
        Ok(json!({
            "request":self.request_preview(codec)?.evidence(),
            "missingAuthority":self.planned.missing_authority(),
            "mutationAuthorized":false,
        }))
    }
    pub(crate) fn request_preview(&self, codec: &Codec) -> Result<RequestPreview, TowerError> {
        self.planned.request_preview(codec)
    }
}

impl TowerSnapshot {
    pub(crate) fn session_nonce(&self) -> SessionNonce {
        self.nonce
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn last_invalidation(&self) -> Option<&TowerInvalidation> {
        self.last_invalidation.as_ref()
    }

    fn retained_at(&self, sequence: u64) -> Option<&RetainedPacket> {
        self.history
            .iter()
            .find(|event| event.sequence == sequence)
            .and_then(TowerEvent::retained)
            .or_else(|| {
                self.slots
                    .all()
                    .into_iter()
                    .flatten()
                    .find(|retained| retained.packet.sequence == sequence)
                    .map(Arc::as_ref)
            })
    }

    fn events_after(&self, ordinal: u64) -> Result<Vec<&TowerEvent>, NativeError> {
        if self.exhausted || ordinal < self.history_floor || ordinal > self.event_cursor {
            return Err(NativeError::History);
        }
        let events: Vec<_> = self
            .history
            .iter()
            .filter(|event| event.ordinal > ordinal)
            .collect();
        let mut expected = ordinal;
        for event in &events {
            expected = expected.checked_add(1).ok_or(NativeError::History)?;
            if event.ordinal != expected {
                return Err(NativeError::History);
            }
        }
        if expected != self.event_cursor {
            return Err(NativeError::History);
        }
        Ok(events)
    }

    pub(crate) fn history_since(&self, before: &Self) -> Result<Vec<TowerEvent>, NativeError> {
        if self.nonce != before.nonce || self.origin != before.origin {
            return Err(NativeError::Foreign);
        }
        if before.exhausted || before.cursor > self.cursor || before.observed_at > self.observed_at
        {
            return Err(NativeError::History);
        }
        let events = self.events_after(before.event_cursor)?;
        let mut sequence = before.cursor;
        let mut at = before.observed_at;
        for event in &events {
            if event.invalidation.is_none()
                && (sequence.checked_add(1) != Some(event.sequence)
                    || at.is_some_and(|previous| event.observed_at < previous))
            {
                return Err(NativeError::History);
            }
            sequence = sequence.max(event.sequence);
            at = Some(at.map_or(event.observed_at, |previous| {
                previous.max(event.observed_at)
            }));
        }
        if sequence != self.cursor || at != self.observed_at {
            return Err(NativeError::History);
        }
        Ok(events.into_iter().cloned().collect())
    }

    fn inspection_event(&self, original: &TowerInspection) -> Result<&TowerEvent, NativeError> {
        self.history
            .iter()
            .find(|event| {
                event.sequence == original.cursor()
                    && event.invalidation.is_none()
                    && event.slots.matches(original)
            })
            .ok_or(NativeError::Coherence)
    }

    fn check_inspection_facts(
        &self,
        codec: &Codec,
        original: &TowerInspection,
    ) -> Result<(), NativeError> {
        if self.exhausted || self.nonce != original.nonce || original.cursor() > self.cursor {
            return Err(NativeError::Coherence);
        }
        if !SlotIdentities::capture(&self.slots).matches(original) {
            return Err(NativeError::Coherence);
        }
        for expected in inspection_facts(original) {
            let retained = self
                .retained_at(expected.sequence)
                .ok_or(NativeError::History)?;
            if retained.packet.command != expected.command
                || digest(&retained.packet.body) != expected.body_sha256
                || complete_native_packet(codec, &retained.packet).ok() != Some(&expected.data)
            {
                return Err(NativeError::Coherence);
            }
        }
        let event = self.inspection_event(original)?;
        let values = self.wallet.values().ok_or(NativeError::Wallet)?;
        let full = self.slots.wallet.as_ref().ok_or(NativeError::Facts)?;
        if self.wallet.session_nonce() != self.nonce
            || values.full_baseline().sequence() != original.full_wallet.sequence
            || values.full_baseline().observed_at() != full.observed_at
            || values.gold().observation() != values.full_baseline()
            || values.red_gold().observation() != values.full_baseline()
            || values.gold().value() != original.gold
            || values.red_gold().value() != original.red_gold
            || self.wallet.last_invalidation().is_some_and(|invalid| {
                invalid.observation().sequence() >= original.full_wallet.sequence
            })
        {
            return Err(NativeError::Wallet);
        }
        if self
            .events_after(event.ordinal)?
            .iter()
            .any(|event| event.invalidation.is_some())
        {
            return Err(NativeError::Invalidated);
        }
        Ok(())
    }

    pub(crate) fn check_coherence(
        &self,
        codec: &Codec,
        original: &OriginalInspection,
    ) -> Result<(), NativeError> {
        if self.origin != original.origin || self.nonce != original.inspection.nonce {
            return Err(NativeError::Foreign);
        }
        self.check_inspection_facts(codec, &original.inspection)
    }

    pub(crate) fn inspection(
        &self,
        codec: &Codec,
        selected: &Role,
        original_day: i64,
        actor_wallet: &WalletSnapshot,
    ) -> Result<OriginalInspection, NativeError> {
        if actor_wallet.values() != self.wallet.values()
            || actor_wallet.session_nonce() != self.nonce
        {
            return Err(NativeError::Wallet);
        }
        let original = TowerInspection::from_packets(
            codec,
            selected,
            original_day,
            actor_wallet,
            TowerPackets {
                role: slot_packet(&self.slots.role)?,
                quota: slot_packet(&self.slots.quota)?,
                daily: slot_packet(&self.slots.daily)?,
                combat: slot_packet(&self.slots.combat)?,
                wallet: slot_packet(&self.slots.wallet)?,
                clock: slot_packet(&self.slots.clock)?,
            },
        )?;
        self.check_inspection_facts(codec, &original)?;
        Ok(OriginalInspection {
            origin: self.origin,
            inspection: original,
        })
    }

    fn retained_bytes(&self) -> usize {
        let mut seen = BTreeSet::new();
        self.history
            .iter()
            .filter_map(|event| event.retained.as_ref())
            .chain(self.slots.all().into_iter().flatten())
            .filter(|retained| seen.insert(retained.packet.sequence))
            .map(|retained| retained.packet.body.len())
            .sum()
    }
}

pub(crate) struct TowerTracker {
    wallet: WalletTracker,
    snapshot: TowerSnapshot,
}

impl TowerTracker {
    pub(crate) fn new(nonce: SessionNonce) -> Self {
        let wallet = WalletTracker::new(nonce);
        Self {
            snapshot: TowerSnapshot {
                nonce,
                origin: Uuid::new_v4(),
                cursor: 0,
                observed_at: None,
                event_cursor: 0,
                history_floor: 0,
                history: VecDeque::new(),
                slots: Slots::default(),
                wallet: wallet.snapshot(),
                last_invalidation: None,
                exhausted: false,
            },
            wallet,
        }
    }

    pub(crate) fn snapshot(&self) -> TowerSnapshot {
        self.snapshot.clone()
    }

    // An acknowledgement changes the quota, not the observed balance. A
    // debit can arrive on either side of it, after the pre-purchase baseline.
    pub(crate) fn purchase_needs_wallet_read(&self) -> bool {
        let slots = &self.snapshot.slots;
        let Some(buy) = &slots.buy_ack else { return false };
        let Some(full) = &slots.wallet else { return true };
        let baseline = full.packet.sequence;
        if buy.packet.sequence <= baseline { return false; }
        // A full balance push can precede the ACK. Use it only if the
        // actual intervening wallet history already shows the fixed debit.
        if buy.packet.data.as_ref().is_some_and(|v|v["result"]==1)
            && self.snapshot.history.iter().rev().filter(|event|event.sequence<baseline)
                .find(|event|event.retained().is_some_and(|r|r.packet.command==10302))
                .is_some_and(|previous|{
                    match (previous.wallet.values(),self.snapshot.wallet.values()) {
                        (Some(old),Some(new))=>old.gold().value().checked_sub(20)==Some(new.gold().value())
                            && old.red_gold().value()==new.red_gold().value(),
                        _=>false,
                    }
                }) {return false;}
        self.snapshot.wallet.values().is_none_or(|wallet| {
            wallet.gold().observation().sequence() <= baseline
                && wallet.red_gold().observation().sequence() <= baseline
        })
    }

    fn clear_current(&mut self) {
        self.snapshot.slots = Slots::default();
    }

    fn record(
        &mut self,
        packet: &Packet,
        at: Instant,
        retained: Option<Arc<RetainedPacket>>,
        invalidation: Option<InvalidationKind>,
    ) {
        if let Some(kind) = invalidation {
            self.snapshot.last_invalidation = Some(TowerInvalidation {
                ordinal: self.snapshot.event_cursor,
                sequence: packet.sequence,
                kind,
            });
        }
        self.snapshot.history.push_back(TowerEvent {
            ordinal: self.snapshot.event_cursor,
            sequence: packet.sequence,
            observed_at: at,
            retained,
            invalidation,
            slots: SlotIdentities::capture(&self.snapshot.slots),
            wallet: self.snapshot.wallet.clone(),
        });
        while self.snapshot.history.len() > HISTORY_LIMIT
            || self.snapshot.retained_bytes() > HISTORY_BYTES
        {
            let Some(old) = self.snapshot.history.pop_front() else {
                break;
            };
            self.snapshot.history_floor = self.snapshot.history_floor.max(old.ordinal);
        }
    }

    /// Feed every actor-accepted packet with its genuine receive Instant.
    pub(crate) fn remember(&mut self, codec: &Codec, packet: &Packet, at: Instant) {
        let ordered = self.snapshot.cursor.checked_add(1) == Some(packet.sequence);
        let monotonic = self
            .snapshot
            .observed_at
            .is_none_or(|previous| at >= previous);
        self.snapshot.cursor = self.snapshot.cursor.max(packet.sequence);
        self.snapshot.observed_at = Some(self.snapshot.observed_at.map_or(at, |old| old.max(at)));
        let Some(ordinal) = self.snapshot.event_cursor.checked_add(1) else {
            self.snapshot.exhausted = true;
            self.clear_current();
            self.record(packet, at, None, Some(InvalidationKind::Exhausted));
            return;
        };
        self.snapshot.event_cursor = ordinal;
        if !ordered || !monotonic || self.snapshot.exhausted {
            self.clear_current();
            self.record(
                packet,
                at,
                None,
                Some(if !ordered {
                    InvalidationKind::Sequence
                } else if !monotonic {
                    InvalidationKind::ObservationTime
                } else {
                    InvalidationKind::Exhausted
                }),
            );
            return;
        }
        let relevant = [10301, 11320, 10400, 20030, 10302, 10305, 1199, 11321, 11324]
            .contains(&packet.command);
        if packet.command == 10310 {
            self.clear_current();
            self.record(packet, at, None, Some(InvalidationKind::Disconnected));
            return;
        }
        if !relevant {
            self.record(packet, at, None, None);
            return;
        }
        if packet.body.len() > FACT_BYTES {
            self.clear_current();
            self.record(packet, at, None, Some(InvalidationKind::RetentionLimit));
            return;
        }
        let retained = Arc::new(RetainedPacket {
            packet: packet.clone(),
            observed_at: at,
        });
        let mut invalidation = validate_packet(codec, packet).err();
        if invalidation.is_none() && packet.command == 10301 {
            let old = self
                .snapshot
                .slots
                .role
                .as_ref()
                .and_then(|retained| selected_role(codec, &retained.packet).ok());
            if old.is_some_and(|old| selected_role(codec, packet).ok() != Some(old)) {
                invalidation = Some(InvalidationKind::Identity);
            }
        }
        if invalidation.is_none() && packet.command == 1199 {
            if let Some(previous) = &self.snapshot.slots.clock {
                let old = native_time(codec, &previous.packet);
                let new = native_time(codec, packet);
                if matches!((old, new), (Ok(old), Ok(new)) if new < old
                    || crate::spending::server_day(old).ok() != crate::spending::server_day(new).ok())
                {
                    invalidation = Some(InvalidationKind::Clock);
                }
            }
        }
        if [10302, 10305].contains(&packet.command) {
            let value = complete_native_packet(codec, packet).ok();
            if packet.command == 10302 {
                self.wallet.full(packet.sequence, value, at);
            } else {
                self.wallet.apply(packet.sequence, value, at);
            }
            self.snapshot.wallet = self.wallet.snapshot();
            if invalidation.is_none() && self.snapshot.wallet.values().is_none() {
                invalidation = Some(InvalidationKind::Wallet);
            }
        }
        if invalidation.is_some() {
            self.clear_current();
        } else {
            self.snapshot.slots.insert(retained.clone());
            let mut seen = BTreeSet::new();
            let slot_bytes: usize = self
                .snapshot
                .slots
                .all()
                .into_iter()
                .flatten()
                .filter(|retained| seen.insert(retained.packet.sequence))
                .map(|retained| retained.packet.body.len())
                .sum();
            if slot_bytes > HISTORY_BYTES {
                self.clear_current();
                invalidation = Some(InvalidationKind::RetentionLimit);
            }
        }
        self.record(packet, at, Some(retained), invalidation);
    }
}

fn selected_role(codec: &Codec, packet: &Packet) -> Result<SelectedRole, TowerError> {
    let native = fact(codec, packet, 10301)?;
    let role = Role {
        rid: native.data["rid"]
            .as_u64()
            .and_then(|value| value.try_into().ok())
            .ok_or(TowerError::Identity)?,
        server_id: native.data["srv_id"]
            .as_str()
            .ok_or(TowerError::Identity)?
            .into(),
        name: native.data["name"]
            .as_str()
            .ok_or(TowerError::Identity)?
            .into(),
        level: native.data["lev"]
            .as_u64()
            .and_then(|value| value.try_into().ok())
            .ok_or(TowerError::Identity)?,
    };
    SelectedRole::from_selected(&role)
}

fn native_time(codec: &Codec, packet: &Packet) -> Result<i64, TowerError> {
    let native = fact(codec, packet, 1199)?;
    let time = native.data["time"]
        .as_u64()
        .and_then(|value| value.try_into().ok())
        .ok_or(TowerError::Day)?;
    crate::spending::server_day(time).map_err(|_| TowerError::Day)?;
    Ok(time)
}

fn validate_packet(codec: &Codec, packet: &Packet) -> Result<(), InvalidationKind> {
    let invalid = InvalidationKind::RawPacket;
    match packet.command {
        10301 => {
            selected_role(codec, packet).map_err(|_| invalid)?;
        }
        11320 => {
            Quota::from_packet(codec, packet).map_err(|_| invalid)?;
        }
        10400 => {
            DailyProgress::from_packet(codec, packet).map_err(|_| invalid)?;
        }
        20030 => {
            CombatState::from_packet(codec, packet).map_err(|_| invalid)?;
        }
        10302 => {
            let value = complete_native_packet(codec, packet).map_err(|_| invalid)?;
            if !crate::login::gateway::valid_assets(value) {
                return Err(invalid);
            }
        }
        10305 => {
            complete_native_packet(codec, packet).map_err(|_| invalid)?;
        }
        1199 => {
            native_time(codec, packet).map_err(|_| invalid)?;
        }
        11321 | 11324 => {
            TowerAck::from_packet(codec, packet).map_err(|_| invalid)?;
        }
        _ => return Err(invalid),
    }
    Ok(())
}

fn inspection_facts(inspection: &TowerInspection) -> [&Fact; 6] {
    [
        &inspection.native_role,
        &inspection.quota.full,
        &inspection.daily.full,
        &inspection.combat.full,
        &inspection.full_wallet,
        &inspection.clock,
    ]
}

fn slot_packet(slot: &Option<Arc<RetainedPacket>>) -> Result<&Packet, NativeError> {
    slot.as_ref()
        .map(|retained| &retained.packet)
        .ok_or(NativeError::Facts)
}

fn same_inspection(left: &TowerInspection, right: &TowerInspection) -> bool {
    left.nonce == right.nonce && left.evidence() == right.evidence()
}

fn role_for(inspection: &TowerInspection) -> Role {
    Role {
        rid: inspection.selected.rid,
        server_id: inspection.selected.server.clone(),
        name: inspection.selected.name.clone(),
        level: 0,
    }
}

pub(crate) struct WindowInputs<'a> {
    pub(crate) before: &'a TowerSnapshot,
    pub(crate) handoff: &'a TowerSnapshot,
    pub(crate) before_wallet: &'a WalletSnapshot,
    pub(crate) handoff_wallet: &'a WalletSnapshot,
    pub(crate) after_wallet: &'a WalletSnapshot,
    pub(crate) request: &'a RequestPreview,
    pub(crate) ack: &'a Packet,
}

#[derive(Debug)]
pub(crate) struct TowerWindow {
    proposal: ProposedPostState,
    origin: Uuid,
    before_cursor: u64,
    handoff_cursor: u64,
    after_cursor: u64,
    quota_transition: Option<u64>,
    daily_transition: Option<u64>,
    events: Vec<TowerEvent>,
}

impl TowerWindow {
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"continuous-native-tower-observation",
            "trackerOrigin":self.origin.to_string(), "beforeCursor":self.before_cursor,
            "handoffCursor":self.handoff_cursor, "afterCursor":self.after_cursor,
            "quotaTransitionSequence":self.quota_transition,
            "dailyTransitionSequence":self.daily_transition,
            "proposal":self.proposal.evidence(),
            "events":self.events.iter().map(TowerEvent::evidence).collect::<Vec<_>>(),
            "actorCoherenceObserved":true, "mutationAuthorized":false,
            "originalActorHandoffEstablished":false, "freshRunScopeEstablished":false,
            "grossDiamondHistoryEstablished":false, "fundingAuthorized":false,
            "settlementAuthorized":false, "confirmedPrefixAdvanced":false
        })
    }
}

impl TowerSnapshot {
    pub(crate) fn sweep_window(
        &self,
        codec: &Codec,
        planned: &OriginalSweep,
        inputs: WindowInputs<'_>,
    ) -> Result<TowerWindow, NativeError> {
        self.window(
            codec,
            &planned.original,
            inputs,
            false,
            |ack, after, request, cursor| {
                planned
                    .planned
                    .check_post(codec, request, cursor, ack, after)
            },
        )
    }

    pub(crate) fn first_buy_window(
        &self,
        codec: &Codec,
        planned: &OriginalBuy,
        inputs: WindowInputs<'_>,
    ) -> Result<TowerWindow, NativeError> {
        self.window(
            codec,
            &planned.original,
            inputs,
            true,
            |ack, after, request, cursor| {
                planned
                    .planned
                    .check_post(codec, request, cursor, ack, after)
            },
        )
    }

    fn window(
        &self,
        codec: &Codec,
        captured_original: &OriginalInspection,
        inputs: WindowInputs<'_>,
        allow_pre_ack_spend: bool,
        parent: impl FnOnce(
            &TowerAck,
            &TowerInspection,
            &RequestPreview,
            u64,
        ) -> Result<ProposedPostState, TowerError>,
    ) -> Result<TowerWindow, NativeError> {
        let before = inputs.before;
        let handoff = inputs.handoff;
        let original = &captured_original.inspection;
        if [before, handoff, self].into_iter().any(|snapshot| {
            snapshot.origin != captured_original.origin || snapshot.nonce != original.nonce
        }) {
            return Err(NativeError::Foreign);
        }
        before.check_coherence(codec, captured_original)?;
        let selected = role_for(original);
        let captured = before.inspection(
            codec,
            &selected,
            original.original_day,
            inputs.before_wallet,
        )?;
        if !same_inspection(captured.inspection(), original) {
            return Err(NativeError::Coherence);
        }
        let ready = handoff.inspection(
            codec,
            &selected,
            original.original_day,
            inputs.handoff_wallet,
        )?;
        let after =
            self.inspection(codec, &selected, original.original_day, inputs.after_wallet)?;
        let ready = ready.inspection();
        let after = after.inspection();
        let prewire = handoff.history_since(before)?;
        let events = self.history_since(before)?;
        if !original.same_origin(ready)
            || !original.same_origin(after)
            || !original.combat.idle
            || !ready.combat.idle
            || !original.quota.same_state(&ready.quota)
            || !original.daily.same_state(&ready.daily)
            || original.gold != ready.gold
            || original.red_gold != ready.red_gold
            || original.cursor() > before.cursor
            || before.cursor > handoff.cursor
            || handoff.cursor >= inputs.ack.sequence
            || inputs.ack.sequence >= self.cursor
        {
            return Err(NativeError::Window);
        }
        let anchor = before.inspection_event(original)?;
        let original_tail = before.events_after(anchor.ordinal)?;
        for event in original_tail.into_iter().chain(prewire.iter()) {
            unchanged_event(codec, event, original)?;
        }
        let exact = events
            .iter()
            .find(|event| event.sequence == inputs.ack.sequence)
            .and_then(TowerEvent::retained)
            .ok_or(NativeError::History)?;
        if exact.packet.command != inputs.ack.command
            || exact.packet.body != inputs.ack.body
            || exact.packet.data != inputs.ack.data
            || exact.packet.tail != inputs.ack.tail
        {
            return Err(NativeError::Window);
        }
        let ack = TowerAck::from_packet(codec, &exact.packet)?;
        let proposal = parent(&ack, after, inputs.request, handoff.cursor)?;
        let mut quota_transition = None;
        let mut daily_transition = None;
        let mut last_time = original.server_time;
        let mut ack_count = 0usize;
        for event in &events {
            if event.invalidation.is_some() {
                return Err(NativeError::Invalidated);
            }
            let Some(retained) = &event.retained else {
                continue;
            };
            let packet = &retained.packet;
            match packet.command {
                10301 => {
                    if selected_role(codec, packet)? != original.selected {
                        return Err(NativeError::Identity);
                    }
                }
                1199 => {
                    let time = native_time(codec, packet)?;
                    if time < last_time
                        || crate::spending::server_day(time).ok() != Some(original.original_day)
                    {
                        return Err(NativeError::Identity);
                    }
                    last_time = time;
                }
                20030 => {
                    if !CombatState::from_packet(codec, packet)?.idle {
                        return Err(NativeError::ProtectedChanged);
                    }
                }
                11320 => {
                    let next = Quota::from_packet(codec, packet)?;
                    transition(
                        next.same_state(&original.quota),
                        next.same_state(&after.quota),
                        packet.sequence,
                        inputs.ack.sequence,
                        &mut quota_transition,
                    )?;
                }
                10400 => {
                    let next = DailyProgress::from_packet(codec, packet)?;
                    transition(
                        next.same_state(&original.daily),
                        next.same_state(&after.daily),
                        packet.sequence,
                        inputs.ack.sequence,
                        &mut daily_transition,
                    )?;
                }
                10302 | 10305 if packet.sequence < inputs.ack.sequence => {
                    if allow_pre_ack_spend && packet.sequence > handoff.cursor {
                        first_buy_pre_ack_wallet(&event.wallet, original)?;
                    } else {
                        unchanged_wallet(&event.wallet, original)?;
                    }
                }
                10302 | 10305 => {}
                11321 | 11324 => {
                    ack_count += 1;
                    if packet.sequence != ack.full.sequence {
                        return Err(NativeError::Window);
                    }
                }
                _ => return Err(NativeError::Facts),
            }
        }
        if ack_count != 1 {
            return Err(NativeError::Window);
        }
        Ok(TowerWindow {
            proposal,
            origin: before.origin,
            before_cursor: before.cursor,
            handoff_cursor: handoff.cursor,
            after_cursor: self.cursor,
            quota_transition,
            daily_transition,
            events,
        })
    }
}

fn unchanged_wallet(
    wallet: &WalletSnapshot,
    original: &TowerInspection,
) -> Result<(), NativeError> {
    let values = wallet.values().ok_or(NativeError::Wallet)?;
    if wallet.session_nonce() != original.nonce
        || values.gold().value() != original.gold
        || values.red_gold().value() != original.red_gold
    {
        return Err(NativeError::ProtectedChanged);
    }
    Ok(())
}

fn first_buy_pre_ack_wallet(
    wallet: &WalletSnapshot,
    original: &TowerInspection,
) -> Result<(), NativeError> {
    let values = wallet.values().ok_or(NativeError::Wallet)?;
    let gold = values.gold().value();
    let red_gold = values.red_gold().value();
    let before_total = u64::from(original.gold) + u64::from(original.red_gold);
    let cur_total = u64::from(gold) + u64::from(red_gold);
    if wallet.session_nonce() != original.nonce
        || gold > original.gold
        || red_gold > original.red_gold
        || before_total.saturating_sub(cur_total) > 20
    {
        return Err(NativeError::ProtectedChanged);
    }
    Ok(())
}

fn unchanged_event(
    codec: &Codec,
    event: &TowerEvent,
    original: &TowerInspection,
) -> Result<(), NativeError> {
    if event.invalidation.is_some() {
        return Err(NativeError::Invalidated);
    }
    unchanged_wallet(&event.wallet, original)?;
    let Some(retained) = &event.retained else {
        return Ok(());
    };
    let packet = &retained.packet;
    let unchanged = match packet.command {
        10301 => selected_role(codec, packet)? == original.selected,
        11320 => Quota::from_packet(codec, packet)?.same_state(&original.quota),
        10400 => DailyProgress::from_packet(codec, packet)?.same_state(&original.daily),
        20030 => CombatState::from_packet(codec, packet)?.idle,
        10302 | 10305 => true,
        1199 => {
            let time = native_time(codec, packet)?;
            time >= original.server_time
                && crate::spending::server_day(time).ok() == Some(original.original_day)
        }
        _ => false,
    };
    if !unchanged {
        return Err(NativeError::ProtectedChanged);
    }
    Ok(())
}

fn transition(
    original: bool,
    final_state: bool,
    sequence: u64,
    ack: u64,
    changed: &mut Option<u64>,
) -> Result<(), NativeError> {
    if original && changed.is_none() {
        return Ok(());
    }
    if final_state && sequence > ack {
        changed.get_or_insert(sequence);
        return Ok(());
    }
    Err(NativeError::ProtectedChanged)
}

#[cfg(test)]
#[path = "tower_native_tests.rs"]
mod tests;

#[path = "tower_first_buy.rs"]
pub(crate) mod first_buy;

#[path = "tower_sweep.rs"]
pub(crate) mod sweep;
