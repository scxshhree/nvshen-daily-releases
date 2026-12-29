//! Fixed full BEFORE reads only. Nothing here can mint an economic or battle permit.
use super::*;
use crate::{
    login::service::stonedun_read_admission::ReadAdmission,
    run_scope::stonedun_clock::StonedunResultGuard,
    stonedun::{
        StonedunBlock, StonedunCombatState, StonedunNext, StonedunPlanner, StonedunRules,
        StonedunState, StonedunStats,
    },
};
use std::{
    collections::BTreeMap,
    sync::atomic::AtomicBool,
};

#[path = "stonedun_native_read_state.rs"]
mod state;
#[path = "stonedun_native_read_actor.rs"]
mod actor;
#[path = "stonedun_native_action.rs"]
pub(crate) mod action;

const HISTORY_FRAMES: usize = 2048;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;

struct Origin {
    nonce: crate::assets::SessionNonce,
    diagnostic: Arc<CloseState>,
    version: AtomicU64,
    input_version: Arc<AtomicU64>,
    closed: AtomicBool,
}

#[derive(Clone)]
struct Current {
    origin: Arc<Origin>,
    version: u64,
    input_version: u64,
}

impl Current {
    #[cfg(all(test, windows))]
    fn check(&self, session: &Session) -> Result<(), Cause> {
        if self.origin.nonce != session.scope_nonce()
            || !Arc::ptr_eq(&self.origin.diagnostic, &session.diagnostic)
            || self.origin.version.load(Ordering::SeqCst) != self.version
            || self.origin.input_version.load(Ordering::SeqCst) != self.input_version
            || self.origin.closed.load(Ordering::SeqCst)
            || self.origin.diagnostic.get().is_some()
            || !session.is_connected()
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
}

pub(super) fn input_seen(counter: &AtomicU64) -> Result<(), Failure> {
    let mut current = counter.load(Ordering::SeqCst);
    loop {
        let next = current.checked_add(1).filter(|next| *next < u64::MAX)
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        match counter.compare_exchange_weak(current, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return Ok(()),
            Err(observed) => current = observed,
        }
    }
}

#[cfg(test)]
mod input_counter45_tests {
    use super::*;

    #[test]
    fn input_seen_keeps_the_original_reserved_maximum_without_wrap_or_increment() {
        let counter = AtomicU64::new(u64::MAX - 2);
        input_seen(&counter).unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), u64::MAX - 1);
        assert!(input_seen(&counter).is_err());
        assert_eq!(counter.load(Ordering::SeqCst), u64::MAX - 1);
        counter.store(u64::MAX, Ordering::SeqCst);
        assert!(input_seen(&counter).is_err());
        assert_eq!(counter.load(Ordering::SeqCst), u64::MAX);
    }

    #[test]
    fn input_seen_concurrent_updates_never_lose_an_invalidation() {
        let counter = Arc::new(AtomicU64::new(0));
        let threads = (0..8).map(|_| {
            let counter = Arc::clone(&counter);
            std::thread::spawn(move || {
                for _ in 0..128 { input_seen(&counter).unwrap(); }
            })
        }).collect::<Vec<_>>();
        for thread in threads { thread.join().unwrap(); }
        assert_eq!(counter.load(Ordering::SeqCst), 1024);
    }
}

/// Used by the original idle Actor read as well as this fixed reader.
/// It invalidates a published observation on partial input, before a full Packet exists.
pub(in crate::transport) async fn read_observed_packet(
    stream: &mut TcpStream, buffer: &mut Vec<u8>, codec: &Codec, sequence: &mut u64,
    input_version: &AtomicU64,
) -> Result<Packet, Failure> {
    let mut chunk = vec![0; 16 * 1024];
    read_observed_packet_with_buffer(stream, buffer, codec, sequence, input_version, &mut chunk).await
}

pub(in crate::transport) async fn read_observed_packet_with_buffer(
    stream: &mut TcpStream, buffer: &mut Vec<u8>, codec: &Codec, sequence: &mut u64,
    input_version: &AtomicU64, chunk: &mut [u8],
) -> Result<Packet, Failure> {
    if chunk.is_empty() || chunk.len() > 256 * 1024 {
        return Err(Failure::invalid(FaultKind::BufferLimit, buffer.len()));
    }
    loop {
        if let Some(packet) = take_buffered_packet(buffer, codec, sequence)? { return Ok(packet); }
        let available = (MAX_BODY + 4 + 16 * 1024).saturating_sub(buffer.len());
        if available == 0 { return Err(Failure::invalid(FaultKind::BufferLimit, buffer.len())); }
        let length = chunk.len().min(available);
        let received = stream.read(&mut chunk[..length]).await;
        input_seen(input_version)?;
        let count = received.map_err(|error| Failure::io(WireOperation::Read, &error, buffer.len()))?;
        if count == 0 { return Err(Failure::eof(buffer.len())); }
        buffer.extend_from_slice(&chunk[..count]);
        if buffer.len() > MAX_BODY + 4 + 16 * 1024 {
            return Err(Failure::invalid(FaultKind::BufferLimit, buffer.len()));
        }
    }
}

#[derive(Clone)]
struct Retained {
    packet: Packet,
    at: std::time::Instant,
    original_at: Instant,
    native: Option<NativeTime>,
    activity_epoch: u64,
    inventory_epoch: u64,
}

struct InFlight {
    command: u16,
    cursor: u64,
    body: Arc<[u8]>,
    wire: Arc<[u8]>,
}

struct OriginalSend {
    serial: u64,
    cursor: u64,
    command: u16,
    body: Arc<[u8]>,
    wire: Arc<[u8]>,
}

struct Window {
    owner: Arc<()>,
    admission: ReadAdmission,
    first_cursor: u64,
    first_serial: u64,
    activity_epoch: u64,
    inventory_epoch: u64,
    frames: Vec<Retained>,
    sends: Vec<Arc<OriginalSend>>,
    bytes: usize,
    baseline: Option<Packet>,
}

pub(super) struct ReadState {
    origin: Arc<Origin>,
    cursor: u64,
    serial: u64,
    latest_role: Option<Packet>,
    latest_power: Option<Packet>,
    latest_state: Option<Packet>,
    latest_combat: Option<Packet>,
    clock: Option<NativeTime>,
    at: Option<std::time::Instant>,
    in_flight: Option<InFlight>,
    window: Option<Window>,
    action: Option<action::ActionOwner>,
    failure: Option<Cause>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read { Clock, Initial, State, Combat, Wallet }

impl Read {
    fn command(self) -> u16 {
        match self {
            Self::Clock => 1199,
            Self::Initial => 10300,
            Self::State => 13030,
            Self::Combat => 20030,
            Self::Wallet => 10300,
        }
    }
    fn responses(self) -> &'static [u16] {
        match self {
            Self::Clock => &[1199],
            Self::Initial => &[10301, 10302],
            Self::State => &[13030],
            Self::Combat => &[20030],
            Self::Wallet => &[10302],
        }
    }
    fn spec(self) -> RequestSpec {
        RequestSpec {
            command:self.command(), expected:*self.responses().last().unwrap(),
            effect:Effect::ReadOnly, timeout:Duration::from_secs(6),
        }
    }
}

struct Pending {
    origin: Arc<Origin>,
    window: Arc<()>,
    admission: ReadAdmission,
    owner: Arc<()>,
    read: Read,
    cursor: u64,
    serial: u64,
}

struct Sent { pending: Pending, outbound: Arc<OriginalSend> }

#[derive(Clone)]
struct QueryStamp {
    origin: Arc<Origin>,
    window: Arc<()>,
    admission: ReadAdmission,
    owner: Arc<()>,
    read: Read,
    outbound: Arc<OriginalSend>,
    responses: Vec<Packet>,
    end_cursor: u64,
}

/// A full newly solicited wallet plus its exact original subsequent absolute updates.
pub(crate) struct Wallet {
    baseline: Packet,
    latest_full: Packet,
    gold: u32,
    red_gold: u32,
    coin: u32,
    level: u32,
}

#[cfg(all(test, windows))]
impl Wallet {
    pub(crate) fn gold(&self) -> u32 { self.gold }
    pub(crate) fn red_gold(&self) -> u32 { self.red_gold }
    pub(crate) fn coin(&self) -> u32 { self.coin }
    pub(crate) fn baseline_sequence(&self) -> u64 { self.baseline.sequence }
}

struct Observation {
    admission: ReadAdmission,
    window: Arc<()>,
    queries: Vec<QueryStamp>,
    combat_packet: Option<Packet>,
    stats: StonedunStats,
    state: StonedunState,
    wallet: Wallet,
    #[cfg(all(test, windows))]
    proposals: BTreeMap<u8, StonedunNext>,
    frames: Arc<[Retained]>,
    baseline_cursor: u64,
    cursor: u64,
    last_serial: u64,
    final_clock_packet: Packet,
    #[cfg(test)]
    clock: NativeTime,
    #[cfg(all(test, windows))]
    guard: StonedunResultGuard,
    current: Current,
    cancel: CancellationToken,
}

/// Fields/constructor stay private; evidence JSON is not an input to any factory.
#[derive(Clone)]
pub(crate) struct BeforeRead(Arc<Observation>);

impl BeforeRead {
    #[cfg(all(test, windows))]
    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        if self.0.cancel.is_cancelled() { return Err(Cause::Cancelled.to_string()); }
        self.0.current.check(session).map_err(|error| error.to_string())?;
        self.0.admission.check_session(session)?;
        self.0.guard.publication_time(session, &self.0.clock, &self.0.cancel)
            .map_err(|error| error.to_string())?;
        self.0.current.check(session).map_err(|error| error.to_string())?;
        #[cfg(all(test, windows))]
        tests::final_admission_boundary();
        self.0.admission.check_session(session)?;
        self.0.admission.check_live()?;
        self.0.guard.publication_time(session, &self.0.clock, &self.0.cancel)
            .map_err(|error| error.to_string())?;
        self.0.current.check(session).map_err(|error| error.to_string())
    }
    #[cfg(all(test, windows))]
    pub(crate) fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            && Arc::ptr_eq(&self.0.current.origin, &other.0.current.origin)
            && Arc::ptr_eq(&self.0.window, &other.0.window)
            && self.0.admission.same(&other.0.admission)
    }
    pub(crate) fn stats(&self) -> &StonedunStats { &self.0.stats }
    pub(crate) fn state(&self) -> &StonedunState { &self.0.state }
    #[cfg(all(test, windows))]
    pub(crate) fn wallet(&self) -> &Wallet { &self.0.wallet }
    #[cfg(all(test, windows))]
    pub(crate) fn proposal(&self, kind: u8) -> Option<&StonedunNext> {
        self.0.proposals.get(&kind)
    }
    pub(crate) fn cursor(&self) -> u64 { self.0.cursor }
    pub(crate) fn native_timestamp(&self) -> i64 {
        self.0.final_clock_packet.data.as_ref().unwrap()["time"].as_i64().unwrap()
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"stonedun-original-actor-full-before",
            "selection":self.0.admission.evidence(),
            "stats":self.0.stats.evidence(),"state":self.0.state.evidence(),
            "wallet":{"gold":self.0.wallet.gold,"redGold":self.0.wallet.red_gold,
                "coin":self.0.wallet.coin,"baseline":self.0.wallet.baseline.sequence,
                "latestFull":self.0.wallet.latest_full.sequence},
            "nativeTimestamp":self.native_timestamp(),
            "baselineCursor":self.0.baseline_cursor,"cursor":self.0.cursor,
            "lastSendSerial":self.0.last_serial,"retainedFrames":self.0.frames.len(),
            "queries":self.0.queries.iter().map(|query| json!({
                "command":query.outbound.command,"sendSerial":query.outbound.serial,
                "sendCursor":query.outbound.cursor,
                "responses":query.responses.iter().map(|packet| packet.sequence).collect::<Vec<_>>()
            })).collect::<Vec<_>>(),
            "grantsNativeAction":false,"grantsFinanceAdmission":false,
            "battleResultEstablished":false,"finalResourcesEstablished":false,
            "receiptCompleted":false,"taskCompleted":false
        })
    }
}

#[cfg(all(test, windows))]
pub(super) struct ReadMessage {
    admission: ReadAdmission,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<BeforeRead, Error>>,
}

#[cfg(all(test, windows))]
impl ReadMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

#[cfg(all(test, windows))]
impl Session {
    pub(crate) async fn capture_stonedun_before(
        &self, admission: ReadAdmission, cancel: &CancellationToken,
    ) -> Result<BeforeRead, Error> {
        if cancel.is_cancelled() { return Err(Error::before(Cause::Cancelled)); }
        admission.check_session(self).map_err(|_| Error::before(Cause::ScopeChanged))?;
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            _ = self.stop.cancelled() => return Err(Error::before(Cause::Disconnected)),
            sent = self.messages.send(Message::StonedunBefore(Box::new(ReadMessage {
                admission:admission.clone(), cancel:cancel.clone(), reply,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        // The Actor owns cancellation/closed-reply handling once the message is queued.
        let observed = receive.await.unwrap_or_else(|_| {
            Err(Error::after(Cause::Disconnected, Effect::ReadOnly))
        })?;
        if cancel.is_cancelled() { return Err(Error::after(Cause::Cancelled, Effect::ReadOnly)); }
        if !observed.0.admission.same(&admission) {
            return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
        }
        observed.check_current(self)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        Ok(observed)
    }
}

#[cfg(all(test, windows))]
#[path = "stonedun_native_read_tests.rs"]
mod tests;
