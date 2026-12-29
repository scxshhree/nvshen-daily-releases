//! Native currency observations only, not an ACK, quote, permit or settlement.
use super::{
    ObservationPoint, SessionNonce, WalletInvalidationKind, WalletSnapshot, WalletTracker,
    WalletValues,
};
use crate::{codec::Codec, economic_resources::complete_native_packet, transport::Packet};
use std::{collections::VecDeque, time::Instant};
use thiserror::Error;
use uuid::Uuid;

const HISTORY_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub(crate) enum DiamondHistoryError {
    #[error("diamond observations belong to different native trackers")]
    Foreign,
    #[error("diamond observation or ACK cursor window is invalid")]
    Window,
    #[error("a complete native diamond baseline is missing")]
    Baseline,
    #[error("retained diamond history is incomplete")]
    History,
    #[error("native diamond history contains an invalidation")]
    Invalidated,
    #[error("native diamond amounts do not form one original chain")]
    Chain,
    #[error("observed diamond totals overflowed")]
    Overflow,
    #[error("observed diamond changes do not match this fact")]
    Amounts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiamondInvalidationKind {
    Cursor,
    ObservationTime,
    RawPacket,
    InvalidFull,
    InvalidUpdate,
    MissingBaseline,
    HistoryOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DiamondAmounts {
    gold: u32,
    red_gold: u32,
}

impl DiamondAmounts {
    fn from_wallet(wallet: &WalletSnapshot) -> Option<Self> {
        let values = wallet.values()?;
        Some(Self {
            gold: values.gold().value(),
            red_gold: values.red_gold().value(),
        })
    }

    pub(crate) fn gold(self) -> u32 {
        self.gold
    }
    pub(crate) fn red_gold(self) -> u32 {
        self.red_gold
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiamondInvalidation {
    ordinal: u64,
    observation: ObservationPoint,
    kind: DiamondInvalidationKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiamondEvent {
    ordinal: u64,
    observation: ObservationPoint,
    before: Option<DiamondAmounts>,
    after: Option<DiamondAmounts>,
    full: bool,
    invalidation: Option<DiamondInvalidationKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiamondSnapshot {
    session_nonce: SessionNonce,
    origin: Uuid,
    cursor: u64,
    observed_at: Option<Instant>,
    wallet: WalletSnapshot,
    // A regressed receive cursor must not hide its newly recorded invalidation.
    event_cursor: u64,
    history_floor: u64,
    history: VecDeque<DiamondEvent>,
    last_invalidation: Option<DiamondInvalidation>,
    exhausted: bool,
}

impl DiamondSnapshot {
    pub(crate) fn session_nonce(&self) -> SessionNonce {
        self.session_nonce
    }
    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }
    pub(crate) fn observed_at(&self) -> Option<Instant> {
        self.observed_at
    }
    pub(crate) fn values(&self) -> Option<&WalletValues> {
        self.wallet.values()
    }
    pub(crate) fn last_invalidation(&self) -> Option<&DiamondInvalidation> {
        self.last_invalidation.as_ref()
    }
    pub(crate) fn history(&self) -> &VecDeque<DiamondEvent> {
        &self.history
    }

    pub(crate) fn history_since(
        &self,
        before: &Self,
    ) -> Result<Vec<DiamondEvent>, DiamondHistoryError> {
        if self.session_nonce != before.session_nonce || self.origin != before.origin {
            return Err(DiamondHistoryError::Foreign);
        }
        if self.exhausted || before.exhausted || before.event_cursor < self.history_floor {
            return Err(DiamondHistoryError::History);
        }
        if before.cursor > self.cursor
            || before.event_cursor > self.event_cursor
            || before.observed_at > self.observed_at
        {
            return Err(DiamondHistoryError::Window);
        }
        let mut expected = before.event_cursor;
        let mut events = Vec::new();
        for event in self
            .history
            .iter()
            .filter(|event| event.ordinal > before.event_cursor)
        {
            expected = expected
                .checked_add(1)
                .ok_or(DiamondHistoryError::History)?;
            if event.ordinal != expected || event.ordinal > self.event_cursor {
                return Err(DiamondHistoryError::History);
            }
            events.push(event.clone());
        }
        if expected != self.event_cursor {
            return Err(DiamondHistoryError::History);
        }
        Ok(events)
    }
}

pub(crate) struct DiamondTracker {
    wallet: WalletTracker,
    snapshot: DiamondSnapshot,
}

impl DiamondTracker {
    pub(crate) fn new(session_nonce: SessionNonce) -> Self {
        let wallet = WalletTracker::new(session_nonce);
        Self {
            snapshot: DiamondSnapshot {
                session_nonce,
                origin: Uuid::new_v4(),
                cursor: 0,
                observed_at: None,
                wallet: wallet.snapshot(),
                event_cursor: 0,
                history_floor: 0,
                history: VecDeque::new(),
                last_invalidation: None,
                exhausted: false,
            },
            wallet,
        }
    }

    pub(crate) fn snapshot(&self) -> DiamondSnapshot {
        self.snapshot.clone()
    }

    fn clear_wallet(&mut self) {
        self.wallet = WalletTracker::new(self.snapshot.session_nonce);
        self.snapshot.wallet = self.wallet.snapshot();
    }

    fn record(
        &mut self,
        observation: ObservationPoint,
        before: Option<DiamondAmounts>,
        full: bool,
        mut invalidation: Option<DiamondInvalidationKind>,
    ) {
        match self.snapshot.event_cursor.checked_add(1) {
            Some(next) => self.snapshot.event_cursor = next,
            None => {
                self.snapshot.exhausted = true;
                invalidation = Some(DiamondInvalidationKind::HistoryOverflow);
                self.clear_wallet();
            }
        }
        let ordinal = self.snapshot.event_cursor;
        if let Some(kind) = invalidation {
            self.snapshot.last_invalidation = Some(DiamondInvalidation {
                ordinal,
                observation,
                kind,
            });
        }
        self.snapshot.history.push_back(DiamondEvent {
            ordinal,
            observation,
            before,
            after: DiamondAmounts::from_wallet(&self.snapshot.wallet),
            full,
            invalidation,
        });
        while self.snapshot.history.len() > HISTORY_LIMIT {
            if let Some(event) = self.snapshot.history.pop_front() {
                self.snapshot.history_floor = self.snapshot.history_floor.max(event.ordinal);
            }
        }
    }

    fn invalidate(
        &mut self,
        observation: ObservationPoint,
        before: Option<DiamondAmounts>,
        full: bool,
        kind: DiamondInvalidationKind,
    ) {
        self.clear_wallet();
        self.record(observation, before, full, Some(kind));
    }

    /// The actor must offer every accepted packet, not a filtered asset cache.
    pub(crate) fn remember(&mut self, codec: &Codec, packet: &Packet, observed_at: Instant) {
        let before = DiamondAmounts::from_wallet(&self.snapshot.wallet);
        let ordered = self.snapshot.cursor.checked_add(1) == Some(packet.sequence);
        let monotonic = self
            .snapshot
            .observed_at
            .is_none_or(|previous| observed_at >= previous);
        self.snapshot.cursor = self.snapshot.cursor.max(packet.sequence);
        self.snapshot.observed_at = Some(
            self.snapshot
                .observed_at
                .map_or(observed_at, |previous| previous.max(observed_at)),
        );
        let observation = ObservationPoint {
            sequence: packet.sequence,
            observed_at,
        };
        let full = packet.command == 10302;
        if self.snapshot.exhausted {
            self.invalidate(
                observation,
                before,
                full,
                DiamondInvalidationKind::HistoryOverflow,
            );
            return;
        }
        if !ordered {
            self.invalidate(observation, before, full, DiamondInvalidationKind::Cursor);
            return;
        }
        if !monotonic {
            self.invalidate(
                observation,
                before,
                full,
                DiamondInvalidationKind::ObservationTime,
            );
            return;
        }
        if ![10302, 10305].contains(&packet.command) {
            return;
        }
        let Ok(value) = complete_native_packet(codec, packet) else {
            self.invalidate(
                observation,
                before,
                full,
                DiamondInvalidationKind::RawPacket,
            );
            return;
        };
        if full {
            self.wallet.full(packet.sequence, Some(value), observed_at);
        } else {
            self.wallet.apply(packet.sequence, Some(value), observed_at);
        }
        self.snapshot.wallet = self.wallet.snapshot();
        let invalidation = self.snapshot.wallet.values().is_none().then(|| {
            if full {
                DiamondInvalidationKind::InvalidFull
            } else if self
                .snapshot
                .wallet
                .last_invalidation()
                .is_some_and(|invalid| {
                    invalid.observation() == observation
                        && invalid.kind() == WalletInvalidationKind::InvalidUpdate
                })
            {
                DiamondInvalidationKind::InvalidUpdate
            } else {
                DiamondInvalidationKind::MissingBaseline
            }
        });
        self.record(observation, before, full, invalidation);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiamondChanges {
    gold_decrease: u64,
    gold_increase: u64,
    red_gold_decrease: u64,
    red_gold_increase: u64,
}

impl DiamondChanges {
    fn add(
        &mut self,
        before: DiamondAmounts,
        after: DiamondAmounts,
    ) -> Result<(), DiamondHistoryError> {
        fn currency(
            old: u32,
            new: u32,
            decrease: &mut u64,
            increase: &mut u64,
        ) -> Result<(), DiamondHistoryError> {
            if old > new {
                *decrease = decrease
                    .checked_add(u64::from(old - new))
                    .ok_or(DiamondHistoryError::Overflow)?;
            } else {
                *increase = increase
                    .checked_add(u64::from(new - old))
                    .ok_or(DiamondHistoryError::Overflow)?;
            }
            Ok(())
        }
        currency(
            before.gold,
            after.gold,
            &mut self.gold_decrease,
            &mut self.gold_increase,
        )?;
        currency(
            before.red_gold,
            after.red_gold,
            &mut self.red_gold_decrease,
            &mut self.red_gold_increase,
        )
    }

    pub(crate) fn gold_decrease(&self) -> u64 {
        self.gold_decrease
    }
    pub(crate) fn gold_increase(&self) -> u64 {
        self.gold_increase
    }
    pub(crate) fn red_gold_decrease(&self) -> u64 {
        self.red_gold_decrease
    }
    pub(crate) fn red_gold_increase(&self) -> u64 {
        self.red_gold_increase
    }
}

struct Window {
    before: DiamondAmounts,
    after: DiamondAmounts,
    original_baseline: ObservationPoint,
    after_baseline: ObservationPoint,
    changes: DiamondChanges,
}

fn compare(
    before: &DiamondSnapshot,
    ack_cursor: u64,
    after: &DiamondSnapshot,
) -> Result<Window, DiamondHistoryError> {
    let events = after.history_since(before)?;
    if before.cursor == 0 || before.cursor >= ack_cursor || ack_cursor >= after.cursor {
        return Err(DiamondHistoryError::Window);
    }
    let first = before.values().ok_or(DiamondHistoryError::Baseline)?;
    let last = after.values().ok_or(DiamondHistoryError::Baseline)?;
    let original_baseline = first.full_baseline();
    let after_baseline = last.full_baseline();
    if original_baseline.sequence() == 0
        || original_baseline.sequence() > before.cursor
        || after_baseline.sequence() <= ack_cursor
        || after_baseline.sequence() > after.cursor
    {
        return Err(DiamondHistoryError::Baseline);
    }
    let original =
        DiamondAmounts::from_wallet(&before.wallet).ok_or(DiamondHistoryError::Baseline)?;
    let final_amounts =
        DiamondAmounts::from_wallet(&after.wallet).ok_or(DiamondHistoryError::Baseline)?;
    let mut amounts = original;
    let mut changes = DiamondChanges::default();
    let mut cursor = before.cursor;
    let mut observed_at = before.observed_at.ok_or(DiamondHistoryError::Window)?;
    let mut fresh_full = None;
    for event in events {
        if event.invalidation.is_some() {
            return Err(DiamondHistoryError::Invalidated);
        }
        if event.observation.sequence() <= cursor
            || event.observation.sequence() > after.cursor
            || event.observation.observed_at() < observed_at
            || Some(amounts) != event.before
        {
            return Err(DiamondHistoryError::Chain);
        }
        let next = event.after.ok_or(DiamondHistoryError::Chain)?;
        changes.add(amounts, next)?;
        amounts = next;
        cursor = event.observation.sequence();
        observed_at = event.observation.observed_at();
        if event.full && event.observation.sequence() > ack_cursor {
            fresh_full = Some(event.observation);
        }
    }
    if amounts != final_amounts
        || fresh_full != Some(after_baseline)
        || after.observed_at.is_none_or(|at| observed_at > at)
    {
        return Err(DiamondHistoryError::Chain);
    }
    Ok(Window {
        before: original,
        after: final_amounts,
        original_baseline,
        after_baseline,
        changes,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiamondProofKind {
    UnchangedSweep,
    FirstTowerBuy,
    RejectedTowerBuyUnchanged,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DiamondProof {
    session_nonce: SessionNonce,
    origin: Uuid,
    kind: DiamondProofKind,
    before_cursor: u64,
    ack_cursor: u64,
    after_cursor: u64,
    original_baseline: ObservationPoint,
    after_baseline: ObservationPoint,
    before: DiamondAmounts,
    after: DiamondAmounts,
    changes: DiamondChanges,
}

impl DiamondProof {
    pub(crate) fn rejected_tower_buy(
        before: &DiamondSnapshot,
        ack_cursor: u64,
        after: &DiamondSnapshot,
    ) -> Result<Self, DiamondHistoryError> {
        let window = compare(before, ack_cursor, after)?;
        if window.changes != DiamondChanges::default() {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(Self::observed(
            DiamondProofKind::RejectedTowerBuyUnchanged,
            before,
            ack_cursor,
            after,
            window,
        ))
    }
    fn observed(
        kind: DiamondProofKind,
        before: &DiamondSnapshot,
        ack_cursor: u64,
        after: &DiamondSnapshot,
        window: Window,
    ) -> Self {
        Self {
            session_nonce: before.session_nonce,
            origin: before.origin,
            kind,
            before_cursor: before.cursor,
            ack_cursor,
            after_cursor: after.cursor,
            original_baseline: window.original_baseline,
            after_baseline: window.after_baseline,
            before: window.before,
            after: window.after,
            changes: window.changes,
        }
    }

    pub(crate) fn unchanged_sweep(
        before: &DiamondSnapshot,
        ack_cursor: u64,
        after: &DiamondSnapshot,
    ) -> Result<Self, DiamondHistoryError> {
        let window = compare(before, ack_cursor, after)?;
        if window.changes != DiamondChanges::default() {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(Self::observed(
            DiamondProofKind::UnchangedSweep,
            before,
            ack_cursor,
            after,
            window,
        ))
    }

    pub(crate) fn first_tower_buy(
        before: &DiamondSnapshot,
        ack_cursor: u64,
        after: &DiamondSnapshot,
    ) -> Result<Self, DiamondHistoryError> {
        let window = compare(before, ack_cursor, after)?;
        let before_total = u64::from(window.before.red_gold) + u64::from(window.before.gold);
        let after_total = u64::from(window.after.red_gold) + u64::from(window.after.gold);
        let total_decrease = window
            .changes
            .gold_decrease
            .checked_add(window.changes.red_gold_decrease);
        if before_total < 20
            || before_total.checked_sub(20) != Some(after_total)
            || window.changes.gold_increase != 0
            || window.changes.red_gold_increase != 0
            || total_decrease != Some(20)
            || window.after.red_gold > window.before.red_gold
            || window.after.gold > window.before.gold
        {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(Self::observed(
            DiamondProofKind::FirstTowerBuy,
            before,
            ack_cursor,
            after,
            window,
        ))
    }

    pub(crate) fn kind(&self) -> DiamondProofKind {
        self.kind
    }
    pub(crate) fn session_nonce(&self) -> SessionNonce {
        self.session_nonce
    }
    pub(crate) fn before_cursor(&self) -> u64 {
        self.before_cursor
    }
    pub(crate) fn ack_cursor(&self) -> u64 {
        self.ack_cursor
    }
    pub(crate) fn after_cursor(&self) -> u64 {
        self.after_cursor
    }
    pub(crate) fn original_baseline(&self) -> ObservationPoint {
        self.original_baseline
    }
    pub(crate) fn after_baseline(&self) -> ObservationPoint {
        self.after_baseline
    }
    pub(crate) fn before(&self) -> DiamondAmounts {
        self.before
    }
    pub(crate) fn after(&self) -> DiamondAmounts {
        self.after
    }
    pub(crate) fn changes(&self) -> &DiamondChanges {
        &self.changes
    }
}

#[cfg(test)]
#[path = "diamond_history_tests.rs"]
mod tests;

#[path = "dispatch_diamonds.rs"]
pub(crate) mod dispatch_execute_diamonds;

#[path = "diamond_history_quickbattle.rs"]
pub(crate) mod quickbattle;
