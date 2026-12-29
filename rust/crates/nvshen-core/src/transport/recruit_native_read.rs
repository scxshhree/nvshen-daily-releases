//! Sealed acquisition on the original queued Actor. No gameplay-write authority.
use super::*;
use crate::{
    assets::SessionNonce,
    dispatch_execute::bag::Page,
    login::service::recruit_read_admission::ReadAdmission,
    recruit_domain::{
        protection::{
            ActorCursor, ActorIdentity, Domain, ObservedWindow, ProtectionContract,
            ProtectionSnapshot, SolicitedDetail, WindowBoundary, WindowEnd,
        },
        DailyRecruitObservation, ReadBoundary, RecruitObservation,
    },
    run_scope::stonedun_clock::StonedunResultGuard,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

#[path = "recruit_native_read_actor.rs"]
mod actor;
#[path = "recruit_native_read_state.rs"]
mod state;
#[path="cleanup145_effect.rs"]
mod cleanup_effect145;
#[path = "recruit_native_cleanup.rs"]
pub(crate) mod cleanup;
#[path = "recruit_native_action.rs"]
pub(crate) mod action;
#[path="recruit_attempt193.rs"]
pub(crate) mod attempt193;

const MAX_FRAMES: usize = 4096;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_GROUPS: usize = 64;
const MAX_ROWS: usize = u16::MAX as usize;
const QUIET: Duration = Duration::from_millis(250);
const MAX_WINDOW: Duration = Duration::from_secs(15);

#[cfg(all(test, windows))]
thread_local! {
    static PUBLICATION_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const {std::cell::RefCell::new(None)};
    static SEND_LIFE_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const {std::cell::RefCell::new(None)};
}

fn collected_age(ended: Instant, at: Instant) -> Result<(), Cause> {
    if at
        .checked_duration_since(ended)
        .is_none_or(|age| age > MAX_WINDOW)
    {
        Err(Cause::ScopeChanged)
    } else {
        Ok(())
    }
}

struct Origin {
    nonce: SessionNonce,
    diagnostic: Arc<CloseState>,
    version: AtomicU64,
    input: Arc<AtomicU64>,
    closed: AtomicBool,
}

#[derive(Clone)]
struct Retained {
    packet: Packet,
    at: Instant,
    original_at: std::time::Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Read {
    Clock,
    Initial,
    World,
    Campaign,
    Pools,
    Groups,
    Daily,
    Bag,
    Base,
    Detail(Vec<u32>),
    Main,
    EliteNormal,
    EliteKing,
    Cross,
    Peak,
    Resonance,
    Love,
}

impl Read {
    // Fixed complete native startup values, never protection-domain proofs.
    // Groups23204 is an update handler with uncertain reply cardinality and
    // deliberately retains its original quiet collection.
    fn startup_part(&self)->bool {
        matches!(self,Self::World|Self::Campaign|Self::Pools|Self::Daily)
    }
    fn command(&self) -> u16 {
        match self {
            Self::Clock => 1199,
            Self::Initial => 10300,
            Self::World => 10905,
            Self::Campaign => 13000,
            Self::Pools => 23200,
            Self::Groups => 23204,
            Self::Daily => 10400,
            Self::Bag => 10500,
            Self::Base => 11025,
            Self::Detail(_) => 11026,
            Self::Main => 11213,
            Self::EliteNormal | Self::EliteKing => 24920,
            Self::Cross => 25605,
            Self::Peak => 27726,
            Self::Resonance => 26425,
            Self::Love => 10353,
        }
    }
    fn body(&self) -> Value {
        match self {
            Self::Detail(ids) => json!({"partner_ids":ids.iter()
                .map(|id|json!({"partner_id":id})).collect::<Vec<_>>()}),
            Self::Main => json!({"type_list":[{"type":0},{"type":1},{"type":28}]}),
            Self::EliteNormal => json!({"type":1}),
            Self::EliteKing | Self::Cross => json!({"type":2}),
            _ => json!({}),
        }
    }
    fn accepts(&self, command: u16) -> bool {
        match self {
            Self::Initial => matches!(command, 10301 | 10302),
            Self::Bag => matches!(command, 10500 | 10504),
            _ => command == self.command(),
        }
    }
    fn responses(&self) -> &'static [u16] {
        match self {
            Self::Initial => &[10301, 10302],
            Self::Bag => &[10500, 10504],
            Self::Clock => &[1199],
            Self::World => &[10905],
            Self::Campaign => &[13000],
            Self::Pools => &[23200],
            Self::Groups => &[23204],
            Self::Daily => &[10400],
            Self::Base => &[11025],
            Self::Detail(_) => &[11026],
            Self::Main => &[11213],
            Self::EliteNormal | Self::EliteKing => &[24920],
            Self::Cross => &[25605],
            Self::Peak => &[27726],
            Self::Resonance => &[26425],
            Self::Love => &[10353],
        }
    }
    fn expected(&self) -> usize {
        if *self == Self::Initial {
            2
        } else {
            1
        }
    }
    fn spec(&self) -> RequestSpec {
        RequestSpec {
            command: self.command(),
            expected: if *self == Self::Initial {
                10302
            } else {
                self.command()
            },
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        }
    }
}

struct OriginalSend {
    serial: u64,
    floor: u64,
    read: Read,
    body: Arc<[u8]>,
    wire: Arc<[u8]>,
    at: Instant,
}
struct PendingSend {
    read: Read,
    body: Arc<[u8]>,
    floor: u64,
}
struct Writing {
    pending: PendingSend,
    wire: Arc<[u8]>,
    at: Instant,
}
struct Active {
    send: Arc<OriginalSend>,
    start: usize,
    replies: Vec<Packet>,
    base: Option<BaseProgress>,
}

#[derive(Default)]
struct BaseProgress {
    groups: usize,
    ids: BTreeSet<u32>,
    header: Option<(u64, u64)>,
}

impl BaseProgress {
    fn observe(&mut self, codec: &Codec, packet: &Packet) -> Result<(), Cause> {
        self.groups += 1;
        if self.groups > MAX_GROUPS {
            return Err(Cause::InvalidPacket);
        }
        let data = state::native(codec, packet)?;
        let capacity = data
            .get("num")
            .and_then(Value::as_u64)
            .ok_or(Cause::InvalidPacket)?;
        let buy = data
            .get("buy_num")
            .and_then(Value::as_u64)
            .ok_or(Cause::InvalidPacket)?;
        if capacity == 0 || self.header.is_some_and(|old| old != (capacity, buy)) {
            return Err(Cause::InvalidPacket);
        }
        self.header = Some((capacity, buy));
        for row in data
            .get("partners")
            .and_then(Value::as_array)
            .ok_or(Cause::InvalidPacket)?
        {
            let id = row
                .get("partner_id")
                .and_then(Value::as_u64)
                .and_then(|id| u32::try_from(id).ok())
                .filter(|id| *id > 0)
                .ok_or(Cause::InvalidPacket)?;
            if !self.ids.insert(id) || self.ids.len() > MAX_ROWS {
                return Err(Cause::InvalidPacket);
            }
        }
        Ok(())
    }
}
#[derive(Clone)]
pub(super) struct CallLife {
    cancel: CancellationToken,
    reply_live: Arc<AtomicBool>,
    cleanup_mutated:Arc<AtomicBool>,
    cleanup_results180:Option<Arc<std::sync::Mutex<Vec<Arc<cleanup::CleanupPublication>>>>>,
    cleanup_uncertain180:Option<Arc<AtomicBool>>,
    attempts193:Option<Arc<std::sync::Mutex<Vec<attempt193::Attempt193>>>>,
}
struct ReplyLife(Arc<AtomicBool>);
impl Drop for ReplyLife {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
impl CallLife {
    fn check(&self) -> Result<(), Cause> {
        if self.cancel.is_cancelled() || !self.reply_live.load(Ordering::SeqCst) {
            Err(Cause::Cancelled)
        } else {
            Ok(())
        }
    }
}
struct Collection {
    owner: Arc<()>,
    admission: ReadAdmission,
    first: u64,
    began: Instant,
    frames: Vec<Retained>,
    sends: Vec<Arc<OriginalSend>>,
    bytes: usize,
    failure: Option<Cause>,
    protection_error: Option<String>,
    active: Option<Active>,
    call: CallLife,
}

pub(super) struct ReadState {
    origin: Arc<Origin>,
    cursor: u64,
    serial: u64,
    pending: Option<PendingSend>,
    writing: Option<Writing>,
    collection: Option<Collection>,
    clock: Option<NativeTime>,
    failed: Option<Cause>,
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum QueryCompletion {ObservedQuiet,StartupPart}

#[derive(Clone)]
struct Query {
    completion:QueryCompletion,
    send: Arc<OriginalSend>,
    responses: Vec<Packet>,
    through: u64,
    began: Instant,
    last: Instant,
    ended: Instant,
}

struct Pass {
    snapshot: ProtectionSnapshot,
    windows: Vec<ObservedWindow>,
    details: Vec<SolicitedDetail>,
    began: Instant,
    ended: Instant,
}

/// Observed quantities only. An unobserved item has no authoritative zero.
pub(crate) struct Resources {
    wallet: Value,
    baseline: Packet,
    updates: Vec<Packet>,
    bag: Page,
    campaign: Packet,
}
impl Resources {
    pub(crate) fn wallet(&self) -> &Value {
        &self.wallet
    }
    pub(crate) fn wallet_sources(&self) -> (&Packet, &[Packet]) {
        (&self.baseline, &self.updates)
    }
    pub(crate) fn campaign(&self) -> &Packet {
        &self.campaign
    }
    pub(crate) fn friendship(&self) -> Option<u32> {
        self.wallet.get("friend_point")?.as_u64()?.try_into().ok()
    }
    pub(crate) fn observed_item_quantity(&self, bid: u32) -> Option<u32> {
        let mut quantities = self
            .bag
            .instances()
            .values()
            .filter(|row| row.base_id() == bid)
            .map(|row| row.quantity());
        let first = quantities.next()?;
        quantities.try_fold(first, u32::checked_add)
    }
    pub(crate) fn high_unlocked(&self) -> bool {
        self.campaign
            .data
            .as_ref()
            .and_then(|data| data.get("max_dun_id"))
            .and_then(Value::as_u64)
            .is_some_and(|id| id >= 10020)
    }
    pub(crate) fn ordinary_bag(&self) -> &Page {
        &self.bag
    }
}

struct Observation {
    admission: ReadAdmission,
    origin: Arc<Origin>,
    owner: Arc<()>,
    frames: Arc<[Retained]>,
    sends: Vec<Arc<OriginalSend>>,
    pools: RecruitObservation,
    daily: Option<DailyRecruitObservation>,
    resources: Resources,
    passes: [Pass; 2],
    version: u64,
    input: u64,
    cursor: u64,
    cancel: CancellationToken,
    guard: StonedunResultGuard,
    clock: NativeTime,
}

#[derive(Clone)]
pub(crate) struct RecruitBefore(Arc<Observation>);

impl RecruitBefore {
    pub(crate) fn daily_recheck_packets(&self)->Result<(&ReadAdmission,Vec<&Packet>),String> {
        let last=|cmd| self.0.frames.iter().rev().find(|p|p.packet.command==cmd)
            .map(|p|&p.packet).ok_or("缺少招募核对数据");
        let (pool,updates)=self.pools().native_sources();
        if !updates.is_empty() || !self.0.admission.daily() || self.daily().is_none() {
            return Err("招募面板已变化，等待重新核对".into());
        }
        let mut packets=vec![last(1199)?,last(10301)?,last(10302)?,pool,last(10400)?];
        if packets[2].data.as_ref()!=Some(self.resources().wallet()) {return Err("资产已经变化".into());}
        let crate::recruit_domain::protection::RosterSources::Native(source)=&self.protection().roster_sources
            else {return Err("缺少伙伴名单".into())};
        packets.extend(source.packets.iter().map(|p|p.packet()).filter(|p|p.command==11025));
        Ok((&self.0.admission,packets))
    }
    fn check_collection_age(&self, at: Instant) -> Result<(), Cause> {
        for pass in &self.0.passes {
            collected_age(pass.ended, at)?;
        }
        Ok(())
    }
    pub(crate) fn role(&self) -> &crate::login::gateway::Role {
        self.0.admission.role()
    }
    pub(crate) fn pools(&self) -> &RecruitObservation {
        &self.0.pools
    }
    pub(crate) fn daily(&self) -> Option<&DailyRecruitObservation> {
        self.0.daily.as_ref()
    }
    pub(crate) fn resources(&self) -> &Resources {
        &self.0.resources
    }
    pub(crate) fn protection(&self) -> &ProtectionSnapshot {
        &self.0.passes[1].snapshot
    }
    pub(crate) fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            && Arc::ptr_eq(&self.0.owner, &other.0.owner)
            && Arc::ptr_eq(&self.0.origin, &other.0.origin)
    }
    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        self.0.admission.check_result_custody()
    }
    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        let check = || -> Result<(), Cause> {
            if self.0.cancel.is_cancelled()
                || !session.is_connected()
                || self.0.origin.nonce != session.scope_nonce()
                || !Arc::ptr_eq(&self.0.origin.diagnostic, &session.diagnostic)
                || self.0.origin.closed.load(Ordering::SeqCst)
                || self.0.origin.diagnostic.get().is_some()
                || self.0.version != self.0.origin.version.load(Ordering::SeqCst)
                || self.0.input != self.0.origin.input.load(Ordering::SeqCst)
            {
                return Err(Cause::ScopeChanged);
            }
            self.check_collection_age(Instant::now())?;
            self.0
                .guard
                .publication_time(session, &self.0.clock, &self.0.cancel)?;
            Ok(())
        };
        check().map_err(|error| error.to_string())?;
        self.0.admission.check_session(session)?;
        check().map_err(|error| error.to_string())
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"original-actor-recruit-acquisition","selection":self.0.admission.evidence(),
            "pools":self.0.pools.evidence(),"ordinaryBag":self.0.resources.bag.evidence(),
            "walletBaseline":self.0.resources.baseline.sequence,
            "walletUpdates":self.0.resources.updates.iter().map(|p|p.sequence).collect::<Vec<_>>(),
            "friendship":self.0.resources.friendship(),"highUnlocked":self.0.resources.high_unlocked(),
            "cursor":self.0.cursor,"retainedFrames":self.0.frames.len(),
            "queries":self.0.sends.iter().map(|s|json!({"command":s.read.command(),"serial":s.serial,
                "floor":s.floor,"bodyLength":s.body.len(),"wireLength":s.wire.len()})).collect::<Vec<_>>(),
            "passes":self.0.passes.iter().map(|pass|json!({"ownedObserved":pass.snapshot.owned.len(),
                "capacity":pass.snapshot.capacity,"groups":pass.snapshot.evidence.roster_group_sequences,
                "collectionDurationMs":pass.ended.checked_duration_since(pass.began).map(|age|age.as_millis()),
                "intervals":pass.windows.iter().map(|w|json!({"domain":format!("{:?}",w.domain),
                    "floor":w.boundary.request_floor,"through":w.boundary.through_sequence,
                    "requestedAtMs":w.boundary.requested_at_ms,"lastPacketAtMs":w.boundary.last_packet_at_ms,
                    "observedUntilMs":w.boundary.observed_until_ms})).collect::<Vec<_>>(),
                "detailRequests":pass.details.len()})).collect::<Vec<_>>(),
            "stableTwoPassBoundedEvidence":true,"serverOwnedTotalKnown":false,
            "protocolComplete":false,"grantsDraw":false,"grantsDelete":false,"grantsSpending":false})
    }
}

pub(super) struct ReadMessage {
    admission: ReadAdmission,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<RecruitBefore, Error>>,
    call: CallLife,
}
impl ReadMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}
impl Session {
    pub(crate) async fn capture_recruit_before(
        &self,
        admission: ReadAdmission,
        cancel: &CancellationToken,
    ) -> Result<RecruitBefore, Error> {
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        admission
            .check_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let reply_live = Arc::new(AtomicBool::new(true));
        let _original_reply_life = ReplyLife(reply_live.clone());
        let call = CallLife {
            cancel: cancel.clone(),
            reply_live,
            cleanup_mutated:Arc::new(AtomicBool::new(false)),
            cleanup_results180:None,
            cleanup_uncertain180:None,
            attempts193:None,
        };
        let (reply, receive) = oneshot::channel();
        tokio::select! { biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            result=self.messages.send(Message::RecruitRead(Box::new(ReadMessage {
                admission:admission.clone(),cancel:cancel.clone(),reply,call,
            })))=>result.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        let before = receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::ReadOnly)))?;
        if !before.0.admission.same(&admission) {
            return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
        }
        before
            .check_current(self)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        Ok(before)
    }
}

#[cfg(all(test, windows))]
#[path = "recruit_native_read_tests.rs"]
mod tests;
