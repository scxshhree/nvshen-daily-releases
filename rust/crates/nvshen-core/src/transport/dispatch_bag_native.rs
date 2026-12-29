//! Proposed child of the original transport module. No socket or sender is added.
use super::*;
use crate::{
    assets::diamond_history::DiamondSnapshot,
    dispatch_execute::{
        bag::{ordinary_frame, ticket_quantity, BagError, BagResult, Page, PageCollection},
        ActionKind, Draft, ListTransition,
    },
    run_scope::dispatch_execute_wire::WireBinding,
};
use std::sync::atomic::AtomicU64;

const HISTORY_LIMIT: usize = 2048;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;
const QUIET: std::time::Duration = std::time::Duration::from_millis(250);

struct Origin {
    nonce: crate::assets::SessionNonce,
    live: AtomicU64,
}

#[derive(Clone)]
enum Purpose {
    BeforeAction,
    AfterAction { wire: BagWire, transition: ListTransition },
}

struct QueryOrigin {
    tracker: Arc<Origin>,
    request_cursor: u64,
    start_epoch: u64,
    purpose: Purpose,
}

/// Only the original transport parent can prepare or mark a fixed10500 query.
pub(super) struct BagRequest {
    origin: Arc<QueryOrigin>,
}

struct Collection {
    query: Arc<QueryOrigin>,
    page: PageCollection,
    sent: bool,
    last_related: Option<std::time::Instant>,
}

#[derive(Clone)]
struct Retained {
    packet: Packet,
    at: std::time::Instant,
    epoch: u64,
}

#[derive(Clone)]
struct Inspection {
    query: Arc<QueryOrigin>,
    end_cursor: u64,
    epoch: u64,
    page: Arc<Page>,
    finished_at: std::time::Instant,
}

/// A field of the original Actor. It does not replace Actor, Session or a ledger.
pub(super) struct OrdinaryBagState {
    origin: Arc<Origin>,
    cursor: u64,
    epoch: u64,
    floor: u64,
    bytes: usize,
    history: VecDeque<Retained>,
    at: Option<std::time::Instant>,
    collection: Option<Collection>,
    last: Option<Arc<Inspection>>,
    failure: Option<BagError>,
}

impl OrdinaryBagState {
    pub(super) fn new(nonce: crate::assets::SessionNonce) -> Self {
        Self {
            origin: Arc::new(Origin { nonce, live: AtomicU64::new(0) }),
            cursor: 0,
            epoch: 0,
            floor: 0,
            bytes: 0,
            history: VecDeque::new(),
            at: None,
            collection: None,
            last: None,
            failure: None,
        }
    }

    fn check(&self) -> BagResult<()> {
        self.failure.clone().map_or(Ok(()), Err)
    }

    fn invalidate(&mut self, error: BagError) {
        if self.failure.is_none() {
            self.failure = Some(error);
        }
        self.origin.live.store(u64::MAX, Ordering::SeqCst);
    }

    pub(super) fn invalidate_input(&mut self) {
        self.invalidate(BagError::Invalidated);
    }

    fn advance(&mut self) -> BagResult<()> {
        let previous = self.origin.live.load(Ordering::SeqCst);
        let Some(next) = previous.checked_add(1).filter(|next| *next < u64::MAX) else {
            self.invalidate(BagError::History);
            return Err(BagError::History);
        };
        self.origin.live.store(next, Ordering::SeqCst);
        Ok(())
    }

    /// Call once for every original Actor::remember, after its inventory epoch update.
    fn remember_inner(
        &mut self, codec: &Codec, packet: &Packet, at: std::time::Instant, epoch: u64,
    ) -> BagResult<()> {
        self.check()?;
        if self.cursor.checked_add(1) != Some(packet.sequence)
            || self.at.is_some_and(|previous| previous > at)
        {
            return Err(BagError::History);
        }
        let expected_epoch = if matches!(packet.command, 10510..=10512) {
            self.epoch.checked_add(1).ok_or(BagError::Epoch)?
        } else {
            self.epoch
        };
        if epoch != expected_epoch {
            return Err(BagError::Epoch);
        }
        crate::economic_resources::complete_native_packet(codec, packet)
            .map_err(|_| BagError::Packet)?;
        if packet.command == 10310 {
            return Err(BagError::Invalidated);
        }
        if matches!(packet.command, 10500 | 10504 | 10510..=10512) {
            ordinary_frame(codec, packet)?;
        }
        self.advance()?;
        self.cursor = packet.sequence;
        self.epoch = epoch;
        self.at = Some(at);
        self.bytes = self.bytes.checked_add(packet.body.len()).ok_or(BagError::Limit)?;
        self.history.push_back(Retained { packet: packet.clone(), at, epoch });
        while self.history.len() > HISTORY_LIMIT || self.bytes > HISTORY_BYTES {
            let old = self.history.pop_front().ok_or(BagError::History)?;
            self.bytes = self.bytes.checked_sub(old.packet.body.len()).ok_or(BagError::History)?;
            self.floor = old.packet.sequence;
        }
        if let Some(collection) = &mut self.collection {
            if collection.query.request_cursor < self.floor {
                return Err(BagError::History);
            }
            if !collection.sent {
                return Err(BagError::QueryNotSent);
            }
            if matches!(packet.command, 10500 | 10504) {
                collection.page.push(codec, packet)?;
                collection.last_related = Some(at);
            } else if matches!(packet.command, 10501..=10512)
                || epoch != collection.query.start_epoch
            {
                return Err(BagError::Epoch);
            }
        }
        Ok(())
    }

    pub(super) fn remember(
        &mut self, codec: &Codec, packet: &Packet, at: std::time::Instant, epoch: u64,
    ) -> BagResult<()> {
        let result = self.remember_inner(codec, packet, at, epoch);
        if let Err(error) = &result {
            self.invalidate(error.clone());
        }
        result
    }

    fn begin(&mut self, purpose: Purpose, epoch: u64) -> BagResult<BagRequest> {
        self.check()?;
        if self.collection.is_some() || self.epoch != epoch {
            return Err(BagError::Window);
        }
        self.advance()?;
        let query = Arc::new(QueryOrigin {
            tracker: self.origin.clone(),
            request_cursor: self.cursor,
            start_epoch: epoch,
            purpose,
        });
        self.collection = Some(Collection {
            query: query.clone(),
            page: PageCollection::new(),
            sent: false,
            last_related: None,
        });
        Ok(BagRequest { origin: query })
    }

    pub(super) fn begin_before(&mut self, epoch: u64) -> BagResult<BagRequest> {
        self.begin(Purpose::BeforeAction, epoch)
    }

    pub(super) fn begin_after(
        &mut self, wire: &BagWire, transition: &ListTransition, epoch: u64,
    ) -> BagResult<BagRequest> {
        wire.check_transition(transition)?;
        if !Arc::ptr_eq(&self.origin, &wire.before.origin)
            || self.cursor < transition.after_cursor()
            || self.cursor <= wire.cursor()
        {
            return Err(BagError::Foreign);
        }
        self.begin(Purpose::AfterAction {
            wire: wire.clone(), transition: transition.clone(),
        }, epoch)
    }

    /// Call only after original Actor::send(10500, fixed_empty_body) succeeds.
    pub(super) fn mark_sent(&mut self, request: &BagRequest) -> BagResult<()> {
        let result = self.mark_sent_inner(request);
        if let Err(error) = &result {
            self.invalidate(error.clone());
        }
        result
    }

    fn mark_sent_inner(&mut self, request: &BagRequest) -> BagResult<()> {
        self.check()?;
        let collection = self.collection.as_mut().ok_or(BagError::Window)?;
        if !Arc::ptr_eq(&collection.query, &request.origin) || collection.sent
            || self.cursor != request.origin.request_cursor
        {
            return Err(BagError::Foreign);
        }
        collection.sent = true;
        Ok(())
    }

    /// Retains the native quiet-window fact; it never creates protocol completeness.
    pub(super) fn finish_quiet(
        &mut self, request: BagRequest, at: std::time::Instant,
        epoch: u64, tcp_buffer_empty: bool,
    ) -> BagResult<()> {
        self.check()?;
        let result = self.finish_inner(&request, at, epoch, tcp_buffer_empty);
        if let Err(error) = &result {
            self.invalidate(error.clone());
        }
        result
    }

    fn finish_inner(
        &mut self, request: &BagRequest, at: std::time::Instant,
        epoch: u64, tcp_buffer_empty: bool,
    ) -> BagResult<()> {
        let collection = self.collection.take().ok_or(BagError::Window)?;
        if !Arc::ptr_eq(&collection.query, &request.origin)
            || !Arc::ptr_eq(&request.origin.tracker, &self.origin)
        {
            return Err(BagError::Foreign);
        }
        if !collection.sent {
            return Err(BagError::QueryNotSent);
        }
        if !tcp_buffer_empty {
            return Err(BagError::PartialBuffer);
        }
        if epoch != self.epoch || epoch != request.origin.start_epoch {
            return Err(BagError::Epoch);
        }
        let last = collection.last_related.ok_or(BagError::Base)?;
        if at.checked_duration_since(last).is_none_or(|duration| duration < QUIET)
            || self.at.is_some_and(|previous| previous > at)
        {
            return Err(BagError::QuietWindow);
        }
        if self.cursor <= request.origin.request_cursor
            || request.origin.request_cursor < self.floor
        {
            return Err(BagError::History);
        }
        let page = collection.page.finish()?;
        self.advance()?;
        self.at = Some(at);
        self.last = Some(Arc::new(Inspection {
            query: request.origin.clone(), end_cursor: self.cursor, epoch,
            page: Arc::new(page), finished_at: at,
        }));
        Ok(())
    }

    /// The original Actor supplies self.diamonds.snapshot(), not a caller-built wallet.
    pub(super) fn current(&self, currency: DiamondSnapshot) -> BagResult<BagObservation> {
        self.check()?;
        let inspection = self.last.clone().ok_or(BagError::Base)?;
        if self.collection.is_some() || inspection.query.request_cursor < self.floor
            || currency.session_nonce() != self.origin.nonce
            || currency.cursor() != self.cursor
        {
            return Err(BagError::History);
        }
        Ok(BagObservation {
            origin: self.origin.clone(),
            revision: self.origin.live.load(Ordering::SeqCst),
            inspection,
            cursor: self.cursor,
            epoch: self.epoch,
            floor: self.floor,
            history: self.history.iter().map(|retained| retained.packet.clone()).collect(),
            retained_at: self.history.iter().map(|retained|
                (retained.packet.sequence, retained.at, retained.epoch)).collect(),
            currency,
        })
    }

    pub(super) fn bind_before_wire(
        &self, codec: &Codec, draft: &Draft, binding: &WireBinding,
        currency: DiamondSnapshot,
    ) -> BagResult<BagWire> {
        let before = self.current(currency)?;
        if before.origin.nonce != draft.nonce()
            || !matches!(&before.inspection.query.purpose, Purpose::BeforeAction)
            || before.inspection.end_cursor >= draft.context().oldest_for_bag()
            || before.inspection.epoch != self.epoch
        {
            return Err(BagError::Foreign);
        }
        draft.check_before_wire(
            codec, draft.nonce(), &before.history, before.cursor, binding.guard().server_time(),
        ).map_err(|_| BagError::DispatchChanged)?;
        for packet in before.history_after(before.inspection.end_cursor)? {
            if matches!(packet.command, 10500..=10512) {
                return Err(BagError::Delta);
            }
        }
        let tickets = ticket_quantity(before.page())?;
        if draft.kind() == ActionKind::TicketRefresh && tickets == 0
            || draft.kind() == ActionKind::DiamondRefresh30 && tickets != 0
        {
            return Err(BagError::Delta);
        }
        if binding.guard().wire_assets().is_some() {
            return Err(BagError::Window);
        }
        Ok(BagWire {
            draft: draft.clone(), binding: binding.clone(), before, lineage: Arc::new(()),
        })
    }
}

#[derive(Clone)]
pub(crate) struct BagObservation {
    origin: Arc<Origin>,
    revision: u64,
    inspection: Arc<Inspection>,
    cursor: u64,
    epoch: u64,
    floor: u64,
    history: VecDeque<Packet>,
    retained_at: Vec<(u64, std::time::Instant, u64)>,
    currency: DiamondSnapshot,
}

impl BagObservation {
    pub(crate) fn page(&self) -> &Page {
        &self.inspection.page
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn request_cursor(&self) -> u64 {
        self.inspection.query.request_cursor
    }

    pub(crate) fn end_cursor(&self) -> u64 {
        self.inspection.end_cursor
    }

    pub(crate) fn currency(&self) -> &DiamondSnapshot {
        &self.currency
    }

    pub(crate) fn history(&self) -> &VecDeque<Packet> {
        &self.history
    }

    pub(crate) fn history_after(&self, cursor: u64) -> BagResult<Vec<&Packet>> {
        if cursor < self.floor || cursor > self.cursor {
            return Err(BagError::History);
        }
        let mut expected = cursor;
        let mut packets = Vec::new();
        for packet in self.history.iter().filter(|packet| packet.sequence > cursor) {
            expected = expected.checked_add(1).ok_or(BagError::History)?;
            if packet.sequence != expected || packet.sequence > self.cursor {
                return Err(BagError::History);
            }
            packets.push(packet);
        }
        if expected != self.cursor {
            return Err(BagError::History);
        }
        Ok(packets)
    }

    pub(crate) fn is_current(&self) -> bool {
        self.origin.live.load(Ordering::SeqCst) == self.revision
    }

    pub(crate) fn check_same_action(
        &self, wire: &BagWire, transition: &ListTransition,
    ) -> BagResult<()> {
        if !Arc::ptr_eq(&self.origin, &wire.before.origin) || !self.is_current() {
            return Err(BagError::Foreign);
        }
        let Purpose::AfterAction { wire: queried_wire, transition: queried_transition } =
            &self.inspection.query.purpose
        else {
            return Err(BagError::Foreign);
        };
        if !queried_transition.same(transition) || !queried_wire.same(wire)
            || self.request_cursor() < transition.after_cursor()
            || self.end_cursor() <= self.request_cursor()
            || self.cursor < self.end_cursor()
            || self.epoch != self.inspection.epoch
            || self.inspection.finished_at < wire.before.inspection.finished_at
        {
            return Err(BagError::Window);
        }
        self.history_after(wire.before.request_cursor())?;
        Ok(())
    }

    pub(crate) fn evidence(&self) -> Value {
        serde_json::json!({
            "kind":"unadmitted-original-actor-ordinary-bag",
            "sessionNonceRetained":true,"requestCursor":self.request_cursor(),
            "endCursor":self.end_cursor(),"captureCursor":self.cursor,
            "requestEpoch":self.inspection.query.start_epoch,
            "endEpoch":self.inspection.epoch,"captureEpoch":self.epoch,
            "retainedFloor":self.floor,"retainedPackets":self.history.len(),
            "queryOriginRetained":true,"originalBodyArcRetained":true,
            "retainedNativeEpochPoints":self.retained_at.iter().map(|(sequence,_,epoch)|
                serde_json::json!({"sequence":sequence,"epoch":epoch})).collect::<Vec<_>>(),
            "page":self.page().evidence(),"current":self.is_current(),
            "fullDispatchReadAdmissionEstablished":false,"grantsWireAuthority":false
        })
    }
}

#[derive(Clone)]
pub(crate) struct BagWire {
    draft: Draft,
    binding: WireBinding,
    before: BagObservation,
    lineage: Arc<()>,
}

impl BagWire {
    pub(crate) fn before(&self) -> &BagObservation {
        &self.before
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.before.cursor
    }

    pub(crate) fn currency(&self) -> &DiamondSnapshot {
        &self.before.currency
    }

    fn same(&self, other: &Self) -> bool {
        self.draft.same(&other.draft)
            && Arc::ptr_eq(&self.lineage, &other.lineage)
            && Arc::ptr_eq(&self.before.origin, &other.before.origin)
            && Arc::ptr_eq(&self.before.inspection, &other.before.inspection)
            && self.cursor() == other.cursor()
    }

    pub(crate) fn check_transition(&self, transition: &ListTransition) -> BagResult<()> {
        if !transition.belongs_to(&self.draft) || self.cursor() != transition.wire_cursor() {
            return Err(BagError::Foreign);
        }
        self.binding.wire_assets(transition).map_err(|_| BagError::Foreign)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "dispatch_bag_native_tests.rs"]
mod tests;
