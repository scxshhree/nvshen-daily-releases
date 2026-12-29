//! A single task owns each socket, including idle reads and heartbeat writes.
use tokio::io::{AsyncReadExt, AsyncWriteExt};
pub mod diagnostics;

#[path = "transport/equipment_daily_selected.rs"]
pub(crate) mod equipment_daily_selected;
pub use diagnostics::CloseDiagnostic;

#[path = "transport/pass_executor.rs"]
mod battlepass_executor;
pub(crate) use battlepass_executor::{CompositePassFacts,CompositePassRun};
#[path = "transport/pass_actor_observation.rs"]
mod battlepass_observation;
#[path = "transport/pass_actor_state.rs"]
mod battlepass_state;
#[path = "transport/stonedun_collector.rs"]
mod stonedun_collector;
#[path = "transport/stonedun_native_read.rs"]
pub(crate) mod stonedun_native_read;
#[path = "transport/recruit_native_read.rs"]
pub(crate) mod recruit_native_read;
#[path="transport/arena235_native.rs"]
pub(crate) mod arena235;
#[path="transport/guildboss_native.rs"]
pub(crate) mod guildboss;
#[path="transport/usegift_native.rs"]
pub(crate) mod usegift_native;
#[path="transport/helper_native.rs"]
pub(crate) mod helper_native;
#[path="transport/heaven_native.rs"]
pub(crate) mod heaven_native;
#[path="transport/bossrealm_native.rs"]
pub(crate) mod bossrealm_native;
#[path="transport/endless2_native.rs"]
pub(crate) mod endless2_native;
#[path="transport/economic_socket_combination.rs"]
pub(crate) mod economic_socket_combination;
#[path="transport/festivalclaim_wire.rs"]
mod festivalclaim_wire;
#[path="transport/festivalclaim_read.rs"]
pub(crate) mod festivalclaim_read;
#[path="transport/festivalclaim_trace.rs"]
mod festivalclaim_trace;
#[path="transport/guildbox_native.rs"]
pub(crate) mod guildbox_native;
#[path="transport/element_native.rs"]
pub(crate) mod element_native;
#[path="transport/story_sweep_native.rs"]
pub(crate) mod story_sweep_native;
#[path="transport/pyramid_native.rs"]
pub(crate) mod pyramid_native;
#[path="transport/blackshop_native.rs"]
pub(crate) mod blackshop_native;
#[path="transport/interstellar_native.rs"]pub(crate) mod interstellar_native;

pub(crate) mod pass_receipts {
    pub(crate) use super::battlepass_observation::receipts::{
        AckProof, Completion, DebitProof, NativeClose, NativeStep, NativeTarget, NativeWire,
        StateProof,
    };
}

#[path = "transport/wire.rs"]
mod wire;
pub use wire::{Cause, Effect, Error, Outcome, Packet, RequestSpec, needs_signature, signing_fields, PREAMBLE};
pub(crate) use wire::{Failure, TerminalFailure, read_packet, take_buffered_packet};
use wire::{GUARD_BYTE_BUDGET, GUARD_FRAME_BUDGET, MAX_BODY, MAX_CACHE};

#[cfg(debug_assertions)]
#[path = "transport/clock_control.rs"]
mod clock_control;
#[cfg(debug_assertions)]
pub use clock_control::{
    ClockControlFailure, ClockControlMode, ClockControlRead, ClockControlReport, ClockControlStage,
};
#[cfg(debug_assertions)]
use clock_control::{clock_millis, ClockControlSpec};

#[path = "transport/donation_actor.rs"]
mod donation_actor;
pub(crate) use donation_actor::DonationObservation;

#[cfg(test)]
#[path = "transport/diamond_observation.rs"]
mod diamond_observation;

#[path = "transport/tower_actor.rs"]
mod tower_actor;
pub(crate) use tower_actor::{TowerBuyReceipt, TowerObservation};

use crate::{
    codec::{self, Codec},
    run_scope::{Constraints, NativeClock, NativeClockUse, NativeTime, RunScope, SendGuard},
};
use diagnostics::{
    CloseContext, ClosePhase, CloseReason, CloseStage, CloseState, FaultKind, Trace, WireFault,
    WireOperation,
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::TcpStream,
    sync::{mpsc, oneshot, watch},
    time::Instant,
};

use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
enum CoinQuery {
    Snapshot,
    Refresh,
}

impl CoinQuery {
    fn reply_error(self, cause: Cause) -> Error {
        match self {
            Self::Snapshot => Error::before(cause),
            Self::Refresh => Error::after(cause, Effect::ReadOnly),
        }
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Retain the sealed observer facade; the engine uses the ordered native read set."
    )
)]
enum TowerQuery {
    Current,
    RefreshWallet,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Retain the sealed observer facade; the engine uses the ordered native read set."
    )
)]
impl TowerQuery {
    fn reply_error(self, cause: Cause) -> Error {
        match self {
            Self::Current => Error::before(cause),
            Self::RefreshWallet => Error::after(cause, Effect::ReadOnly),
        }
    }
}

enum Message {
    ReadBoundary{cancel:CancellationToken,reply:oneshot::Sender<Result<Vec<Packet>,Cause>>},
    DispatchRead(Box<dispatch_actor_read::DispatchReadMessage>),
    RecruitRead(Box<recruit_native_read::ReadMessage>),
    RecruitSingle(Box<recruit_native_read::action::SingleMessage>),
    RecruitConfigured180(Box<recruit_native_read::action::configured180::ConfiguredMessage180>),
    Arena235(Box<arena235::Message235>),
    Guildboss(Box<guildboss::MessageGuild>),
    UseGift(Box<usegift_native::GiftMessage>),
    Helper(Box<helper_native::HelperMessage>),
    Heaven(Box<heaven_native::HeavenMessage>),
    Bossrealm(Box<bossrealm_native::BossrealmMessage>),
    Guildsecret(Box<guildsecret_native::GuildsecretMessage>),
    Labyrinth(Box<labyrinth_native::LabyrinthMessage>),
    Endless(Box<endless2_native::EndlessMessage>),
    CompositeRead(Box<festivalclaim_read::CompositeRead>),
    CompositeTrace(Box<festivalclaim_trace::Begin>),
    Guildbox(Box<guildbox_native::PaidMessage>),
    Element(Box<element_native::ElementMessage>),
    StorySweep(Box<story_sweep_native::SweepMessage>),
    Pyramid(Box<pyramid_native::PyramidMessage>),
    Blackshop(Box<blackshop_native::BlackshopMessage>),
    ShopPurchase(Box<shop_purchase_native::ShopPurchaseMessage>),
    GuildModes(Box<guild_modes_native::GuildModesMessage>),
    HomeProgression(Box<home_progression_native::HomeProgressionMessage>),
    Interstellar(Box<interstellar_native::InterstellarMessage>),
    Crossarena(Box<crossarena_native::Input>),
    Crossladder(Box<crossladder_native::Input>),
    Elitematch(Box<elitematch_native::Input>),
    StargodDraw(Box<stargod_draw_native::Input>),
    TrialTraining(Box<trial_training_native::Input>),
    PractisePrimus(Box<practise_primus_native::Input>),
    AdditionalPlay(Box<additional_play_native::Input>),
    ActchainScope(Box<actchain_scope::Input>),
    CompleteFourScope(Box<complete_four_scope::Input>),
    Gemrealm(Box<gemrealm_native::Input>),
    ArenaTeam(Box<arena_team_native::Input>),
    #[cfg(all(test, windows))]
    StonedunBefore(Box<stonedun_native_read::ReadMessage>),
    #[cfg(all(test, windows))]
    StonedunAction(Box<stonedun_native_read::action::ActionMessage>),
    StonedunInvocation(Box<stonedun_native_read::action::looping::InvocationMessage>),
    #[cfg(test)]
    GuildWarBox(Box<guildwar_box::GuildBoxMessage>),
    #[cfg(test)]
    EquipmentObservation(equipment_actor_observation::EquipmentMessage),
    PrepareTowerSweep {
        preparation: crate::tower::native::sweep::SweepPreparation,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<crate::tower::native::sweep::SweepGuard, Error>>,
    },
    TowerSweep {
        handoff: crate::economic::tower::sweep::TowerSweepHandoff,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<TowerSweepReceipt, Error>>,
    },
    ReadTowerSet {
        daily_wallet: bool,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<TowerReadSet, Error>>,
    },
    #[cfg(test)]
    DiamondObservation {
        query: CoinQuery,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<crate::assets::diamond_history::DiamondSnapshot, Error>>,
    },
    SelectedEquipmentDaily {
        admission: Box<crate::economic_callers::ServerSelectedDailyAdmission>,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<equipment_daily_selected::PublishedDaily, Error>>,
    },
    DonationObservation {
        query: CoinQuery,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<DonationObservation, Error>>,
    },
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Retain the sealed observer facade; the engine uses the ordered native read set."
        )
    )]
    TowerObservation {
        query: TowerQuery,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<TowerObservation, Error>>,
    },
    PrepareFirstTowerBuy {
        preparation: crate::tower::native::first_buy::FirstBuyPreparation,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<crate::tower::native::first_buy::FirstBuyGuard, Error>>,
    },
    FirstTowerBuy {
        handoff: crate::economic::tower::TowerHandoff,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<TowerBuyReceipt, Error>>,
    },
    PrepareDonationGuard {
        preparation: crate::donation::send::DonationPreparation,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<crate::donation::send::DonationSendGuard, Error>>,
    },
    GuardedDonation {
        handoff: crate::economic::DonationHandoff,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<Packet, Error>>,
    },
    #[cfg(test)]
    CoinQuery {
        query: CoinQuery,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<crate::assets::CoinSnapshot, Error>>,
    },
    ObserveClock {
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<NativeTime, Error>>,
    },
    ObserveBoundedClock {
        purpose: NativeClockUse,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<NativeTime, Error>>,
    },
    ObserveMutationClock {
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<NativeTime, Error>>,
    },
    ObserveJournalMutationClock {
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<NativeTime, Error>>,
    },
    DispatchClaim(Box<dispatch_claim::DispatchMessage>),
    AccountStage(Box<account_stage::AccountStageMessage>),
    #[cfg(debug_assertions)]
    ClockControl {
        spec: ClockControlSpec,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<ClockControlReport, Error>>,
    },
    Bag {
        command: u16,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<Vec<Packet>, Error>>,
    },
    Request {
        command: u16,
        body: Vec<u8>,
        expected: u16,
        effect: Effect,
        timeout: Duration,
        after_sequence: Option<u64>,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<Packet, Error>>,
    },
    PrepareGuard {
        scope: RunScope,
        constraints: Constraints,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<SendGuard, Error>>,
    },
    DailyInitial(Box<daily_initial::InitialMessage>),
    GuardedRequest {
        spec: RequestSpec,
        body: Vec<u8>,
        guard: SendGuard,
        cancel: CancellationToken,
        reply: oneshot::Sender<Result<Packet, Error>>,
    },
    Cached(oneshot::Sender<Vec<Packet>>),
    LatestAssets(oneshot::Sender<Option<crate::assets::Snapshot>>),
    LatestRole(oneshot::Sender<Option<(Packet, Instant)>>),
    WalletSnapshot(oneshot::Sender<crate::assets::WalletSnapshot>),
    HotelDate(Box<hotel_date::DateMessage>),
    QuickBattle(Box<quickbattle::QuickMessage>),
    Battlepass(Box<battlepass_executor::PassMessage>),
    ServerTime(oneshot::Sender<Option<i64>>),
}

pub struct Session {
    messages: mpsc::Sender<Message>,
    stop: CancellationToken,
    connected: watch::Receiver<bool>,
    activity_epoch: Arc<AtomicU64>,
    inventory_epoch: Arc<AtomicU64>,
    clock_sequence: Arc<AtomicU64>,
    role_sequence: Arc<AtomicU64>,
    session_nonce: crate::assets::SessionNonce,
    diagnostic: Arc<CloseState>,
}

#[derive(Clone)]
pub struct Observer {
    connected: watch::Receiver<bool>,
    stop: CancellationToken,
    activity_epoch: Arc<AtomicU64>,
    inventory_epoch: Arc<AtomicU64>,
    diagnostic: Arc<CloseState>,
}
impl Observer {
    pub fn close_diagnostic(&self) -> Option<CloseDiagnostic> {
        self.diagnostic.get()
    }
    pub fn is_connected(&self) -> bool {
        *self.connected.borrow() && !self.stop.is_cancelled()
    }
    pub fn activity_epoch(&self) -> u64 {
        self.activity_epoch.load(Ordering::SeqCst)
    }
    pub fn inventory_epoch(&self) -> u64 {
        self.inventory_epoch.load(Ordering::SeqCst)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.diagnostic.owner_close(true);
        self.stop.cancel();
    }
}

impl Session {
    #[cfg(test)]
    pub(crate) async fn coin_snapshot(
        &self,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::CoinSnapshot, Error> {
        self.query_coin(CoinQuery::Snapshot, cancel).await
    }

    #[cfg(test)]
    pub(crate) async fn refresh_coin(
        &self,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::CoinSnapshot, Error> {
        self.query_coin(CoinQuery::Refresh, cancel).await
    }

    #[cfg(test)]
    async fn query_coin(
        &self,
        query: CoinQuery,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::CoinSnapshot, Error> {
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::CoinQuery { query, cancel: cancel.clone(), reply }) => {
                sent.map_err(|_| Error::before(Cause::Disconnected))?;
            },
        }
        let snapshot = receive
            .await
            .unwrap_or_else(|_| Err(query.reply_error(Cause::Disconnected)))?;
        if cancel.is_cancelled() {
            return Err(query.reply_error(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(query.reply_error(Cause::Disconnected));
        }
        if snapshot.session_nonce() != self.session_nonce {
            return Err(query.reply_error(Cause::InvalidPacket));
        }
        Ok(snapshot)
    }

    pub(crate) async fn observe_clock(
        &self,
        cancel: &CancellationToken,
    ) -> Result<NativeTime, Error> {
        self.observe_clock_for(cancel, NativeClockUse::Observation)
            .await
    }

    pub(crate) async fn observe_clock_for(
        &self,
        cancel: &CancellationToken,
        purpose: NativeClockUse,
    ) -> Result<NativeTime, Error> {
        self.request_clock(cancel,purpose,false).await
    }

    pub(crate) async fn observe_resource_clock(&self,cancel:&CancellationToken)->Result<NativeTime,Error>{
        self.request_clock(cancel,NativeClockUse::Observation,true).await
    }

    pub(crate) async fn observe_daily_preparation_clock(
        &self, cancel: &CancellationToken,
    ) -> Result<NativeTime, Error> {
        self.request_clock(cancel, NativeClockUse::MutationPreparation, true).await
    }

    pub(crate) async fn observe_daily_step_clock(
        &self, cancel:&CancellationToken,
    )->Result<NativeTime,Error>{
        self.request_clock(cancel, NativeClockUse::JournalMutationPreparation, true).await
    }

    async fn request_clock(&self,cancel:&CancellationToken,purpose:NativeClockUse,wait_for_partial_frame:bool)->Result<NativeTime,Error>{
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let (reply, receive) = oneshot::channel();
        let message = match purpose {
            purpose if wait_for_partial_frame => Message::ObserveBoundedClock { purpose, cancel:cancel.clone(),reply },
            NativeClockUse::Observation => Message::ObserveClock {
                cancel: cancel.clone(),
                reply,
            },
            NativeClockUse::MutationPreparation => Message::ObserveMutationClock {
                cancel: cancel.clone(),
                reply,
            },
            NativeClockUse::JournalMutationPreparation => Message::ObserveJournalMutationClock {
                cancel: cancel.clone(),
                reply,
            },
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(message) => {
                sent.map_err(|_| Error::before(Cause::Disconnected))?;
            },
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::ReadOnly)))
    }

    pub(crate) async fn bag_page(
        &self,
        command: u16,
        cancel: &CancellationToken,
    ) -> Result<Vec<Packet>, Error> {
        if !(10500..=10503).contains(&command) {
            return Err(Error::before(Cause::InvalidPacket));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            sent=self.messages.send(Message::Bag {command,cancel:cancel.clone(),reply})=>{
                sent.map_err(|_|Error::before(Cause::Disconnected))?;
            },
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::ReadOnly)))
    }
    pub async fn connect(
        address: SocketAddr,
        codec: Arc<Codec>,
        cancel: &CancellationToken,
    ) -> Result<Self, Error> {


        Self::connect_with_heartbeat(address, codec, cancel, Duration::from_secs(10)).await
    }

    async fn connect_with_heartbeat(
        address: SocketAddr,
        codec: Arc<Codec>,
        cancel: &CancellationToken,
        heartbeat_interval: Duration,
    ) -> Result<Self, Error> {
        let stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            result = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect(address)) => {
                result.map_err(|_| Error::before(Cause::Timeout))?.map_err(|_| Error::before(Cause::Disconnected))?
            }
        };
        stream
            .set_nodelay(true)
            .map_err(|_| Error::before(Cause::Disconnected))?;
        let (messages, receiver) = mpsc::channel(16);
        let (status, connected) = watch::channel(true);
        let stop = CancellationToken::new();
        let activity_epoch = Arc::new(AtomicU64::new(0));
        let inventory_epoch = Arc::new(AtomicU64::new(0));
        let clock_sequence = Arc::new(AtomicU64::new(0));
        let role_sequence = Arc::new(AtomicU64::new(0));
        let session_nonce = crate::assets::SessionNonce::generate();
        let diagnostic = Arc::new(CloseState::new());
        let stonedun_reads = stonedun_native_read::ReadState::new(session_nonce, diagnostic.clone());

        let recruit_reads = recruit_native_read::ReadState::new(
            session_nonce, diagnostic.clone(), stonedun_reads.input_counter(),
        );
        let mut actor = Actor {
            stream,
            codec,
            receiver,
            stop: stop.clone(),
            status,
            buffer: Vec::new(),
            cache: VecDeque::new(),
            synthetic_packets: VecDeque::new(),
            cache_bytes: 0,
            sequence: 0,
            index: 0,
            time_diff: 0,
            last_io: Instant::now(),
            activity_epoch: activity_epoch.clone(),
            inventory_epoch: inventory_epoch.clone(),
            clock_sequence: clock_sequence.clone(),
            role_sequence: role_sequence.clone(),
            latest_assets: None,
            latest_role: None,
            latest_role_received_at: None,
            boss_wallet_push: crate::bossrealm::push::Tracker::new(session_nonce),
            wallet: crate::assets::WalletTracker::new(session_nonce),
            coins: crate::assets::CoinTracker::new(session_nonce),
            diamonds: crate::assets::diamond_history::DiamondTracker::new(session_nonce),
            #[cfg(test)]
            diamond_full: None,
            donation: crate::donation::native::DonationTracker::new(session_nonce),
            #[cfg(test)]
            equipment: equipment_actor_observation::EquipmentActorState::new(session_nonce),
            tower: crate::tower::native::TowerTracker::new(session_nonce),
            #[cfg(test)]
            dispatch_bags: dispatch_bag_native::OrdinaryBagState::new(session_nonce),
            dispatch_reads: dispatch_actor_read::DispatchReadState::new(session_nonce),
            stonedun_battle: stonedun_collector::CollectorSlot::default(),
            stonedun_reads,
            recruit_reads,
            recruit_action: None,
            recruit_cleanup: None,
            pass_read: battlepass_observation::PassReadState::new(session_nonce),
            pass_receipts: battlepass_observation::receipts::ReceiptState::new(),
            heartbeat_interval,
            arena235:None,
            guildboss:None,
            usegift:None,
            helper:None,
            heaven:None,
            endless2:None,
            guildbox:None,
            element:None,
            bossrealm:None,
            guildsecret:None,labyrinth:None,
            story_sweep:None,
            pyramid:None,
            blackshop:None,
            shop_purchase:None,
            guild_modes:None,
            home_progression:None,
            interstellar:None,
            crossarena:None,
            crossladder:None,
            elitematch:None,
            stargod_draw:None,
            trial_training:None,arena_team:None,
            practise_primus:None,additional_play:None,actchain_scope:None,complete_four_scope:None,gemrealm:None,
            stargod_send:None,
            holy_refine_send:None,
            formation_send:None,
            festivalclaim_send:None,ordinary_free_send:None,
            festivalclaim_stage:None,
            server_clock: None,
            native_clock: None,
            session_nonce,
            diagnostic: diagnostic.clone(),
            trace: Trace::new(),
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            result = tokio::time::timeout(Duration::from_secs(3), actor.stream.write_all(PREAMBLE)) => {
                result.map_err(|_| Error::before(Cause::Timeout))?.map_err(|_| Error::before(Cause::Disconnected))?;
            }
        }

        tokio::spawn(actor.run());

        Ok(Self {
            messages,
            stop,
            connected,
            activity_epoch,
            inventory_epoch,
            clock_sequence,
            role_sequence,
            session_nonce,
            diagnostic,
        })
    }

    pub fn is_connected(&self) -> bool {
        *self.connected.borrow() && !self.stop.is_cancelled()
    }
    pub fn close_diagnostic(&self) -> Option<CloseDiagnostic> {
        self.diagnostic.get()
    }
    pub fn observer(&self) -> Observer {
        Observer {
            connected: self.connected.clone(),
            stop: self.stop.clone(),
            activity_epoch: self.activity_epoch.clone(),
            inventory_epoch: self.inventory_epoch.clone(),
            diagnostic: self.diagnostic.clone(),
        }
    }
    pub fn activity_epoch(&self) -> u64 {
        self.activity_epoch.load(Ordering::SeqCst)
    }
    pub fn inventory_epoch(&self) -> u64 {
        self.inventory_epoch.load(Ordering::SeqCst)
    }
    pub(crate) fn native_clock_sequence(&self) -> u64 {
        self.clock_sequence.load(Ordering::SeqCst)
    }

    pub(crate) fn native_role_sequence(&self) -> u64 {
        self.role_sequence.load(Ordering::SeqCst)
    }
    pub fn disconnect(&self) {
        self.diagnostic.owner_close(false);
        self.stop.cancel();
    }

    pub async fn close(&self) {
        self.diagnostic.owner_close(false);
        self.stop.cancel();
        let mut connected = self.connected.clone();
        while *connected.borrow_and_update() {
            if connected.changed().await.is_err() {
                break;
            }
        }
    }

    pub async fn request(
        &self,
        codec: &Codec,
        spec: RequestSpec,
        values: &Value,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        let body = codec
            .encode(spec.command, values)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        self.request_raw(spec, body, cancel).await
    }

    pub(crate) async fn request_raw(
        &self,
        spec: RequestSpec,
        body: Vec<u8>,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        if festivalclaim_wire::exclusive_command(spec.command){return Err(Error::before(Cause::ScopeChanged));}
        if matches!(spec.command,13405|13407|26801|26802|26804|26805|31001|31004|31607|30112|25001|25002|25003|25215|25231|25217|25208|23901|23911) { return Err(Error::before(Cause::ScopeChanged)); }
        self.request_after(spec, body, None, cancel).await
    }

    pub(crate) fn scope_nonce(&self) -> crate::assets::SessionNonce {
        self.session_nonce
    }

    pub(crate) async fn prepare_mutation_guard(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        cancel: &CancellationToken,
    ) -> Result<SendGuard, Error> {
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::PrepareGuard {
                scope: scope.clone(), constraints: constraints.clone(),
                cancel: cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::before(Cause::Disconnected)))
    }

    pub(crate) async fn request_guarded(
        &self,
        codec: &Codec,
        spec: RequestSpec,
        values: &Value,
        guard: &SendGuard,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        if festivalclaim_wire::exclusive_command(spec.command)&&guard.festivalclaim_scope().map_err(Error::before)?.is_none(){return Err(Error::before(Cause::ScopeChanged));}
        if spec.effect != Effect::Mutation {
            return Err(Error::before(Cause::InvalidPacket));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        let body = codec
            .encode(spec.command, values)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if body.len() > MAX_BODY {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::GuardedRequest {
                spec,body,guard:guard.clone(),cancel:cancel.clone(),reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        // Queue acceptance can precede a lost actor after bytes; a dropped sender is not proof.
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }

    pub(crate) async fn request_after(
        &self,
        spec: RequestSpec,
        body: Vec<u8>,
        after_sequence: Option<u64>,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        if festivalclaim_wire::exclusive_command(spec.command){return Err(Error::before(Cause::ScopeChanged));}
        let RequestSpec {
            command,
            expected,
            effect,
            timeout,
        } = spec;
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if body.len() > MAX_BODY {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let (reply, receive) = oneshot::channel();
        let request = Message::Request {
            command,
            body,
            expected,
            effect,
            timeout,
            after_sequence,
            cancel: cancel.clone(),
            reply,
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            result = self.messages.send(request) => result.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        // Actor owns cancellation after queue acceptance, and reports whether transmission began.
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, effect)))
    }

    pub async fn cached(&self) -> Vec<Packet> {
        let (reply, receive) = oneshot::channel();
        if self.messages.send(Message::Cached(reply)).await.is_err() {
            return Vec::new();
        }
        receive.await.unwrap_or_default()
    }

    pub async fn latest_assets(&self) -> Option<crate::assets::Snapshot> {
        let (reply, receive) = oneshot::channel();
        if self
            .messages
            .send(Message::LatestAssets(reply))
            .await
            .is_err()
        {
            return None;
        }
        receive.await.ok().flatten()
    }
    /// Returns the newest raw 10301, including invalid data or tails for caller validation.
    pub async fn latest_role(&self) -> Option<Packet> {
        self.latest_role_observation().await.map(|(packet, _)| packet)
    }
    pub(crate) async fn latest_role_observation(&self) -> Option<(Packet, Instant)> {
        if !self.is_connected() {
            return None;
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => return None,
            sent = self.messages.send(Message::LatestRole(reply)) => sent.ok()?,
        }
        let packet = tokio::select! {
            biased;
            _ = self.stop.cancelled() => return None,
            value = receive => value.ok().flatten()?,
        };
        self.is_connected().then_some(packet)
    }
    pub async fn wallet_snapshot(&self) -> Option<crate::assets::WalletSnapshot> {
        if !self.is_connected() {
            return None;
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => return None,
            sent = self.messages.send(Message::WalletSnapshot(reply)) => sent.ok()?,
        }
        let snapshot = tokio::select! {
            biased;
            _ = self.stop.cancelled() => return None,
            value = receive => value.ok()?,
        };
        (self.is_connected() && snapshot.session_nonce() == self.session_nonce).then_some(snapshot)
    }
    pub async fn server_time(&self) -> Option<i64> {
        if !self.is_connected() {
            return None;
        }
        let (reply, receive) = oneshot::channel();
        self.messages.send(Message::ServerTime(reply)).await.ok()?;
        receive.await.ok().flatten()
    }
}

struct RecruitBagRead<'a> {
    admission: &'a crate::login::service::recruit_read_admission::ReadAdmission,
    cancel: &'a CancellationToken,
    reply: &'a mut oneshot::Sender<Result<recruit_native_read::RecruitBefore, Error>>,
}

// 10300 normally supplies a role and balances. A wallet-only reader must not
// receive a copied role frame; a missing post-action update needs a new read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AssetRead {
    SessionPair,
    WalletOnly,
    Server,
}

struct Actor {
    stream: TcpStream,
    codec: Arc<Codec>,
    receiver: mpsc::Receiver<Message>,
    stop: CancellationToken,
    status: watch::Sender<bool>,
    buffer: Vec<u8>,
    cache: VecDeque<Packet>,
    synthetic_packets: VecDeque<Packet>,
    cache_bytes: usize,
    sequence: u64,
    index: u32,
    time_diff: i64,
    last_io: Instant,
    activity_epoch: Arc<AtomicU64>,
    inventory_epoch: Arc<AtomicU64>,
    clock_sequence: Arc<AtomicU64>,
    role_sequence: Arc<AtomicU64>,
    latest_assets: Option<crate::assets::Snapshot>,
    boss_wallet_push: crate::bossrealm::push::Tracker,
    latest_role: Option<Packet>,
    latest_role_received_at: Option<Instant>,
    wallet: crate::assets::WalletTracker,
    coins: crate::assets::CoinTracker,
    diamonds: crate::assets::diamond_history::DiamondTracker,
    #[cfg(test)]
    diamond_full: Option<crate::assets::diamond_history::DiamondSnapshot>,
    donation: crate::donation::native::DonationTracker,
    #[cfg(test)]
    equipment: equipment_actor_observation::EquipmentActorState,
    tower: crate::tower::native::TowerTracker,
    #[cfg(test)]
    dispatch_bags: dispatch_bag_native::OrdinaryBagState,
    dispatch_reads: dispatch_actor_read::DispatchReadState,
    stonedun_battle: stonedun_collector::CollectorSlot,
    stonedun_reads: stonedun_native_read::ReadState,
    recruit_reads: recruit_native_read::ReadState,
    recruit_action: Option<recruit_native_read::action::ActionState>,
    recruit_cleanup: Option<recruit_native_read::cleanup::CleanupState>,
    arena235:Option<arena235::State235>,
    guildboss:Option<guildboss::State>,
    usegift:Option<usegift_native::GiftState>,
    helper:Option<helper_native::HelperState>,
    heaven:Option<heaven_native::HeavenState>,
    bossrealm:Option<bossrealm_native::BossrealmState>,
    guildsecret:Option<guildsecret_native::GuildsecretState>,
    labyrinth:Option<labyrinth_native::LabyrinthState>,
    endless2:Option<endless2_native::EndlessState>,
    guildbox:Option<guildbox_native::PaidState>,
    element:Option<element_native::ElementState>,
    story_sweep:Option<story_sweep_native::SweepState>,
    pyramid:Option<pyramid_native::PyramidState>,
    blackshop:Option<blackshop_native::BlackshopState>,
    shop_purchase:Option<shop_purchase_native::ShopPurchaseState>,
    guild_modes:Option<guild_modes_native::GuildModesState>,
    home_progression:Option<home_progression_native::HomeProgressionState>,
    interstellar:Option<interstellar_native::InterstellarState>,
    crossarena:Option<crossarena_native::State>,
    crossladder:Option<crossladder_native::State>,
    elitematch:Option<elitematch_native::State>,
    stargod_draw:Option<stargod_draw_native::State>,
    trial_training:Option<trial_training_native::State>,
    practise_primus:Option<practise_primus_native::State>,
    additional_play:Option<additional_play_native::State>,
    actchain_scope:Option<crate::login::service::actchain_binding::Binding>,
    complete_four_scope:Option<complete_four_scope::Parent>,
    gemrealm:Option<gemrealm_native::State>,
    arena_team:Option<arena_team_native::State>,
    stargod_send:Option<crate::stargod::admission::Admission>,
    holy_refine_send:Option<crate::holy_refine::admission::Admission>,
    formation_send:Option<crate::formation::admission::Admission>,
    festivalclaim_send:Option<festivalclaim_wire::BoundWrite>,
    ordinary_free_send:Option<(SendGuard,Arc<crate::receipts::ordinary::OrdinaryWriteOwner>)>,
    festivalclaim_stage:Option<crate::login::service::festivalclaim_scope::StageScope>,
    pass_read: battlepass_observation::PassReadState,
    pass_receipts: battlepass_observation::receipts::ReceiptState,
    heartbeat_interval: Duration,
    server_clock: Option<(u32, Instant)>,
    native_clock: Option<NativeClock>,
    session_nonce: crate::assets::SessionNonce,
    diagnostic: Arc<CloseState>,
    trace: Trace,
}

impl Actor {
    #[cfg(test)]
    fn scope_refusal_input(&self) -> crate::run_scope::ScopeRefusalInput<'_> {
        crate::run_scope::ScopeRefusalInput::new(
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )
    }

    #[cfg(test)]
    fn diagnose_guard_refusal(&self, phase: &'static str, predicate: &'static str) {
        let declared = self
            .buffer
            .get(..4)
            .map(|header| u64::from(u32::from_be_bytes(header.try_into().unwrap())) + 4);
        let partial = !self.buffer.is_empty()
            && declared.is_none_or(|length| length > self.buffer.len() as u64);
        eprintln!(
            "[actor-guard-refusal] phase={phase} predicate={predicate} receive_sequence={} buffered_bytes={} declared_frame_bytes={declared:?} partial_input={partial} frame_budget={} byte_budget={} stopped={}",
            self.sequence,
            self.buffer.len(),
            GUARD_FRAME_BUDGET,
            GUARD_BYTE_BUDGET,
            self.stop.is_cancelled(),
        );
    }

    #[cfg(test)]
    fn diagnose_drain_refusal(
        &self,
        predicate: &'static str,
        frames: usize,
        bytes: usize,
        read_bytes: usize,
    ) {
        self.diagnose_guard_refusal("ready-input-drain", predicate);
        eprintln!(
            "[guard-drain-refusal] predicate={predicate} frames={frames} parsed_bytes={bytes} read_bytes={read_bytes}"
        );
    }

    fn record_close(&self, context: CloseContext) {
        self.diagnostic.publish(self.trace.report(
            context,
            self.buffer.len(),
            self.last_io.elapsed(),
        ));
    }

    fn terminal_result<T>(
        &self,
        phase: ClosePhase,
        spec: RequestSpec,
        result: Result<T, TerminalFailure>,
    ) -> Result<T, Error> {
        result.map_err(|failure| {
            self.record_close(CloseContext::active(
                phase,
                spec,
                &failure.error,
                failure.reason,
                failure.wire_fault,
            ));
            failure.error
        })
    }

    #[inline(never)]
    fn run(self)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+Send>> {
        Box::new(self).run_heap()
    }

    #[inline(never)]
    fn run_heap(self:Box<Self>)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+Send>> {
        Box::pin(self.run_inner257())
    }

    async fn run_inner257(mut self:Box<Self>) {
        // Construct each large future in its own frame, not in this shared poll.
        #[inline(never)]
        fn boxed_call<F: std::future::Future>(make: impl FnOnce() -> F) -> std::pin::Pin<Box<F>> {
            Box::pin(make())
        }
        // Inline actor messages avoid an allocation on every queued operation.
        #[allow(clippy::large_enum_variant)]
        enum Event {
            Stop,
            Message(Option<Message>),
            Frame(Result<Packet, Failure>),
            Heartbeat,
        }
        #[cfg(test)]
        macro_rules! observed_guard {
            ($result:expr, $phase:expr, $predicate:expr $(,)?) => {{
                let result = $result;
                if result.is_err() {
                    self.diagnose_guard_refusal($phase, $predicate);
                }
                result
            }};
        }
        #[cfg(not(test))]
        macro_rules! observed_guard {
            ($result:expr, $phase:expr, $predicate:expr $(,)?) => {
                $result
            };
        }
        loop {
            if let Some(packet) = match self.pop_synthetic_packet() {
                Ok(packet) => packet,
                Err(failure) => {
                    self.record_close(CloseContext::passive(
                        ClosePhase::IdleRead,
                        failure.reason(),
                        failure.cause,
                        failure.wire_fault,
                    ));
                    break;
                }
            } {
                if let Err(failure) = self.remember(packet) {
                    self.record_close(CloseContext::passive(
                        ClosePhase::IdleRead,
                        failure.reason(),
                        failure.cause,
                        failure.wire_fault,
                    ));
                    break;
                }
                continue;
            }
            let stop = self.stop.clone();
            let deadline = self.last_io + self.heartbeat_interval;
            self.trace.begin(ClosePhase::IdleRead, CloseStage::Idle);
            // Reads are cancellation-safe; partial bytes remain in the actor's buffer.
            let stonedun_input = self.stonedun_reads.input_counter();
            let event = tokio::select! {
                biased;
                _ = stop.cancelled() => Event::Stop,
                message = self.receiver.recv() => Event::Message(message),
                packet = stonedun_native_read::read_observed_packet(
                    &mut self.stream, &mut self.buffer, &self.codec, &mut self.sequence,
                    &stonedun_input,
                ) => Event::Frame(packet),
                _ = tokio::time::sleep_until(deadline) => Event::Heartbeat,
            };
            match event {
                Event::Stop => {
                    let reason = self.diagnostic.stop_reason();
                    let phase = if reason == CloseReason::OwnerDropped {
                        ClosePhase::OwnersGone
                    } else {
                        ClosePhase::OwnerClosed
                    };
                    self.trace.stage(CloseStage::Stopping);
                    self.record_close(CloseContext::passive(phase, reason, Cause::Cancelled, None));
                    break;
                }
                Event::Message(None) => {
                    self.trace.stage(CloseStage::Stopping);
                    self.record_close(CloseContext::passive(
                        ClosePhase::OwnersGone,
                        CloseReason::MessageChannelClosed,
                        Cause::Disconnected,
                        None,
                    ));
                    break;
                }
                Event::Frame(Err(failure)) => {
                    self.record_close(CloseContext::passive(
                        ClosePhase::IdleRead,
                        failure.reason(),
                        failure.cause,
                        failure.wire_fault,
                    ));
                    break;
                }
                Event::Frame(Ok(packet)) => {
                    if let Err(failure) = self.remember(packet) {
                        self.record_close(CloseContext::passive(
                            ClosePhase::IdleRead,
                            failure.reason(),
                            failure.cause,
                            failure.wire_fault,
                        ));
                        break;
                    }
                }
                Event::Heartbeat => {
                    self.trace
                        .begin(ClosePhase::Heartbeat, CloseStage::Encoding);
                    let body = match self.codec.encode(1199, &json!({})) {
                        Ok(body) => body,
                        Err(_) => {
                            let mut context = CloseContext::passive(
                                ClosePhase::Heartbeat,
                                CloseReason::InvalidPacket,
                                Cause::InvalidPacket,
                                Some(WireFault::invalid(
                                    FaultKind::LocalEncoding,
                                    self.buffer.len(),
                                )),
                            );
                            context.command = Some(1199);
                            context.expected = Some(1199);
                            context.effect = Some(Effect::ReadOnly);
                            self.record_close(context);
                            break;
                        }
                    };
                    // Consume this heartbeat's reply before a foreground clock query can start.
                    let result = tokio::select! {
                        _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
                        result = tokio::time::timeout(Duration::from_secs(6), self.perform(1199, &body,1199,None)) => match result {
                            Ok(Ok(packet)) => Ok(packet),
                            Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                            Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
                        },
                    };
                    if let Err(failure) = result {
                        let mut context = CloseContext::active(
                            ClosePhase::Heartbeat,
                            RequestSpec {
                                command: 1199,
                                expected: 1199,
                                effect: Effect::ReadOnly,
                                timeout: Duration::from_secs(6),
                            },
                            &failure.error,
                            failure.reason,
                            failure.wire_fault,
                        );
                        context.outcome = None;
                        self.record_close(context);
                        break;
                    }
                }
                #[cfg(debug_assertions)]
                Event::Message(Some(Message::ClockControl {
                    spec,
                    cancel,
                    reply,
                })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let report = self.clock_control(spec, &cancel).await;
                    let failed = !report.completed;
                    let _ = reply.send(Ok(report));
                    if failed {
                        break;
                    }
                }
                Event::Message(Some(Message::Cached(reply))) => {
                    let _ = reply.send(self.cache.iter().cloned().collect());
                }
                #[cfg(test)]
                Event::Message(Some(Message::GuildWarBox(message))) => {
                    if self.guildwar_box_message(*message).await {
                        break;
                    }
                }
                Event::Message(Some(Message::ReadBoundary{cancel,reply}))=>{
                    let result=if cancel.is_cancelled(){Err(Cause::Cancelled)}else{self.drain_scope_input().map(|()|self.cache.iter().cloned().collect()).map_err(|failure|failure.cause)};
                    let _=reply.send(result);
                }
                Event::Message(Some(Message::LatestAssets(reply))) => {
                    let _ = reply.send(self.latest_assets.clone());
                }
                Event::Message(Some(Message::LatestRole(reply))) => {
                    let _ = reply.send(self.latest_role.clone().zip(self.latest_role_received_at));
                }
                Event::Message(Some(Message::QuickBattle(message))) => {
                    if boxed_call(|| self.quickbattle_message(*message)).await {
                        break;
                    }
                }
                Event::Message(Some(Message::Battlepass(message))) => {
                    if boxed_call(|| self.battlepass_message(*message)).await {
                        break;
                    }
                }
                Event::Message(Some(Message::HotelDate(message))) => {
                    if self.hotel_date_message(*message).await {
                        break;
                    }
                }
                Event::Message(Some(Message::WalletSnapshot(reply))) => {
                    let _ = reply.send(self.wallet.snapshot());
                }
                Event::Message(Some(Message::ServerTime(reply))) => {
                    let value = self
                        .native_clock
                        .as_ref()
                        .filter(|clock| clock.recent())
                        .and(self.server_clock.as_ref())
                        .and_then(|(time, at)| {
                            i64::from(*time).checked_add(at.elapsed().as_secs().try_into().ok()?)
                        });
                    let _ = reply.send(value);
                }
                #[cfg(test)]
                Event::Message(Some(Message::DiamondObservation {
                    query,
                    cancel,
                    reply,
                })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self.observe_diamonds(query, &cancel).await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                #[cfg(test)]
                Event::Message(Some(Message::EquipmentObservation(message))) => {
                    if self.equipment_message(message).await {
                        break;
                    }
                }
                Event::Message(Some(Message::SelectedEquipmentDaily {
                    admission,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self
                        .run_selected_equipment_daily_native(*admission, &cancel, &reply)
                        .await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    if fatal {
                        if let Err(error) = &result {
                            self.selected_daily_terminal(error);
                        }
                    }
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::DispatchRead(message))) => {
                    if self.dispatch_read_message(*message).await {
                        break;
                    }
                }
                Event::Message(Some(Message::RecruitRead(message))) => {
                    if boxed_call(|| self.recruit_read_message(*message)).await {
                        break;
                    }
                }
                Event::Message(Some(Message::RecruitSingle(message))) => {
                    if boxed_call(|| self.recruit_single_message(*message)).await {
                        break;
                    }
                }
                Event::Message(Some(Message::Guildboss(message)))=>{if boxed_call(|| crate::economic::recruit::with_roster_reads(self.guildboss_message(*message))).await {break;}}
                Event::Message(Some(Message::StorySweep(message)))=>{if boxed_call(|| self.sweep_message(*message)).await {break;}}
                Event::Message(Some(Message::Guildbox(message)))=>{if boxed_call(|| self.guildbox_message(*message)).await {break;}}
                Event::Message(Some(Message::Pyramid(message)))=>{if boxed_call(|| self.pyramid_message(*message)).await {break;}}
                Event::Message(Some(Message::Blackshop(message)))=>{if boxed_call(|| self.blackshop_message(*message)).await {break;}}
                Event::Message(Some(Message::ShopPurchase(message)))=>{if boxed_call(|| self.shop_purchase_message(*message)).await {break;}}
                Event::Message(Some(Message::GuildModes(message)))=>{if boxed_call(|| self.guild_modes_message(*message)).await {break;}}
                Event::Message(Some(Message::HomeProgression(message)))=>{if boxed_call(|| self.home_progression_message(*message)).await {break;}}
                Event::Message(Some(Message::Interstellar(message)))=>{if boxed_call(|| crate::economic::recruit::with_roster_reads(self.interstellar_message(*message))).await {break;}}
                Event::Message(Some(Message::Crossarena(message)))=>{if boxed_call(|| self.crossarena_message(*message)).await {break;}}
                Event::Message(Some(Message::Crossladder(message)))=>{if boxed_call(|| self.crossladder_message(*message)).await {break;}}
                Event::Message(Some(Message::Elitematch(message)))=>{if boxed_call(|| self.elitematch_message(*message)).await {break;}}
                Event::Message(Some(Message::StargodDraw(message)))=>{if boxed_call(|| self.stargod_draw_message(*message)).await {break;}}
                Event::Message(Some(Message::TrialTraining(message)))=>{if boxed_call(|| self.trial_training_message(*message)).await {break;}}
                Event::Message(Some(Message::PractisePrimus(message)))=>{if boxed_call(|| self.practise_primus_message(*message)).await {break;}}
                Event::Message(Some(Message::CompleteFourScope(message)))=>{self.complete_four_scope_message(*message);}
                Event::Message(Some(Message::ActchainScope(message)))=>{self.actchain_scope_message(*message);}
                Event::Message(Some(Message::AdditionalPlay(message)))=>{if boxed_call(|| self.additional_play_message(*message)).await {break;}}
                Event::Message(Some(Message::Gemrealm(message)))=>{if boxed_call(|| self.gemrealm_message(*message)).await {break;}}
                Event::Message(Some(Message::ArenaTeam(message)))=>{if boxed_call(|| self.arena_team_message(*message)).await {break;}}
                Event::Message(Some(Message::Element(message)))=>{if boxed_call(|| crate::economic::recruit::with_roster_reads(self.element_message(*message))).await {break;}}
                Event::Message(Some(Message::Heaven(message)))=>{if boxed_call(|| crate::economic::recruit::with_roster_reads(self.heaven_message(*message))).await {break;}}
                Event::Message(Some(Message::Bossrealm(message)))=>{if crate::economic::recruit::with_roster_reads(self.bossrealm_message(*message)).await {break;}}
                Event::Message(Some(Message::Guildsecret(message)))=>{if boxed_call(|| self.guildsecret_message(*message)).await {break;}}
                Event::Message(Some(Message::Labyrinth(message)))=>{if boxed_call(|| crate::economic::recruit::with_roster_reads(self.labyrinth_message(*message))).await {break;}}
                Event::Message(Some(Message::Endless(message)))=>{if boxed_call(|| crate::economic::recruit::with_roster_reads(self.endless2_message(*message))).await {break;}}
                Event::Message(Some(Message::CompositeRead(message)))=>{if self.composite_read_message(*message).await{break;}}
                Event::Message(Some(Message::CompositeTrace(message)))=>{self.composite_trace_message(*message);}
                Event::Message(Some(Message::Helper(message)))=>{if boxed_call(|| self.helper_message(*message)).await {break;}}
                Event::Message(Some(Message::UseGift(message)))=>{
                    if boxed_call(|| self.gift_message(*message)).await {break;}
                }
                Event::Message(Some(Message::Arena235(message)))=>{
                    if boxed_call(|| crate::economic::recruit::with_roster_reads(self.arena235_message(*message))).await {break;}
                }
                Event::Message(Some(Message::RecruitConfigured180(message))) => {
                    if boxed_call(|| self.recruit_configured_message180(*message)).await {
                        break;
                    }
                }
                #[cfg(all(test, windows))]
                Event::Message(Some(Message::StonedunBefore(message))) => {
                    if boxed_call(|| self.stonedun_before_message(*message)).await {
                        break;
                    }
                }
                #[cfg(all(test, windows))]
                Event::Message(Some(Message::StonedunAction(message))) => {
                    if boxed_call(|| self.stonedun_action_message(*message)).await {
                        break;
                    }
                }
                Event::Message(Some(Message::StonedunInvocation(message))) => {
                    if boxed_call(|| crate::economic::recruit::with_roster_reads(self.stonedun_invocation_message(*message))).await {
                        break;
                    }
                }
                Event::Message(Some(Message::DonationObservation {
                    query,
                    cancel,
                    reply,
                })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self.observe_donation_observation(query, &cancel).await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                Event::Message(Some(Message::TowerObservation {
                    query,
                    cancel,
                    reply,
                })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self.observe_tower_observation(query, &cancel).await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                Event::Message(Some(Message::PrepareTowerSweep {
                    preparation,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self
                        .prepare_tower_sweep_native(preparation, &cancel, &reply)
                        .await;
                    let fatal = matches!(&result, Err(error) if
                        matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::TowerSweep {
                    handoff,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self.perform_tower_sweep(&handoff, &cancel, &reply).await;
                    let fatal = matches!(&result, Err(error) if error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::ReadTowerSet { cancel, reply, daily_wallet })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self.read_tower_native_set(&cancel, &reply, daily_wallet).await;
                    let fatal = matches!(&result, Err(error) if error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                Event::Message(Some(Message::PrepareFirstTowerBuy {
                    preparation,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self
                        .prepare_first_tower_native(preparation, &cancel, &reply)
                        .await;
                    let fatal = matches!(&result, Err(error) if
                        matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::FirstTowerBuy {
                    handoff,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self.perform_first_tower(&handoff, &cancel, &reply).await;
                    let fatal = matches!(&result, Err(error) if error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                #[cfg(test)]
                Event::Message(Some(Message::CoinQuery {
                    query,
                    cancel,
                    reply,
                })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self.observe_coin(query, &cancel).await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                Event::Message(Some(Message::ObserveClock { cancel, reply })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self.observe_native_clock(&cancel).await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                Event::Message(Some(Message::ObserveBoundedClock { purpose, cancel, reply })) => {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _=reply.send(Err(Error::before(Cause::Cancelled)));continue;
                    }
                    let result=Box::pin(self.observe_bounded_clock_native(&cancel,purpose)).await;
                    let fatal=matches!(&result,Err(error) if error.outcome!=Outcome::NotSent || matches!(error.cause,Cause::InvalidPacket|Cause::Disconnected));
                    let _=reply.send(result);if fatal{break;}
                }
                Event::Message(Some(Message::DispatchClaim(message))) => {
                    if self.dispatch_claim_message(*message).await {
                        break;
                    }
                }
                Event::Message(Some(message @ (Message::ObserveMutationClock { .. }
                    | Message::ObserveJournalMutationClock { .. }))) => {
                    let (cancel, reply, purpose) = match message {
                        Message::ObserveMutationClock { cancel, reply } =>
                            (cancel, reply, NativeClockUse::MutationPreparation),
                        Message::ObserveJournalMutationClock { cancel, reply } =>
                            (cancel, reply, NativeClockUse::JournalMutationPreparation),
                        _ => unreachable!(),
                    };
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        continue;
                    }
                    let result = self
                        .observe_native_clock_for(&cancel, purpose)
                        .await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        break;
                    }
                }
                Event::Message(Some(Message::PrepareDonationGuard {
                    preparation,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self.prepare_donation_guard_native(preparation, &cancel, &reply);
                    let fatal = matches!(&result, Err(error) if
                        matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::GuardedDonation {
                    handoff,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let result = self
                        .perform_donation_guarded(&handoff, &cancel, &reply)
                        .await;
                    let fatal = matches!(&result, Err(error) if
                        error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::PrepareGuard {
                    scope,
                    constraints,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        #[cfg(test)]
                        {
                            self.diagnose_guard_refusal("prepare-guard", "cancelled-or-abandoned");
                            scope.diagnose_refusal(
                                "actor-prepare-cancelled-or-abandoned",
                                &constraints,
                                self.scope_refusal_input(),
                            );
                        }
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    self.trace
                        .begin(ClosePhase::GuardPreparation, CloseStage::Draining);
                    let drained = self.drain_scope_input();
                    let result = drained
                        .and_then(|()| {
                            observed_guard!(
                                constraints.check_assets(self.latest_assets.as_ref()),
                                "prepare-guard",
                                "assets-predicate"
                            )?;
                            observed_guard!(
                                constraints.check_ack_window(&self.cache, self.sequence),
                                "prepare-guard",
                                "ack-window"
                            )?;
                            scope
                                .check(
                                    &self.codec,
                                    self.session_nonce,
                                    self.latest_role.as_ref(),
                                    self.native_clock.as_ref(),
                                    self.activity_epoch.load(Ordering::SeqCst),
                                    &constraints,
                                )
                                .map_err(Failure::from)
                        })
                        .map_err(|failure| {
                            #[cfg(test)]
                            {
                                self.diagnose_guard_refusal("prepare-guard", "admission-refused");
                                scope.diagnose_refusal(
                                    "actor-prepare-admission-refused",
                                    &constraints,
                                    self.scope_refusal_input(),
                                );
                            }
                            let error = Error::before(failure.cause);
                            if matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected) {
                                let mut context = CloseContext::passive(
                                    ClosePhase::GuardPreparation,
                                    failure.reason(),
                                    failure.cause,
                                    failure.wire_fault,
                                );
                                context.outcome = Some(error.outcome);
                                self.record_close(context);
                            }
                            error
                        });
                    let fatal = matches!(&result, Err(error) if matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
                    let _ = reply.send(result);
                    if fatal {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::DailyInitial(message)))=>{if boxed_call(|| self.daily_initial_message(*message)).await{break;}},
                Event::Message(Some(Message::GuardedRequest {
                    spec,
                    body,
                    guard,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if matches!(spec.command,13405|13407) {
                        let _=reply.send(Err(Error::before(Cause::ScopeChanged)));return false;
                    }
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        #[cfg(test)]
                        {
                            self.diagnose_guard_refusal(
                                "guarded-request",
                                "cancelled-or-abandoned",
                            );
                            guard.diagnose_refusal(
                                "actor-send-cancelled-or-abandoned",
                                self.scope_refusal_input(),
                            );
                        }
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    // Receipt binding and the queue may consume the time reserved for SQL.
                    // Refresh only the still-valid point-gold clock, before taking any send lease.
                    if spec.command == 23607
                        && guard.free_receipt_owner().is_some()
                        && self.native_clock.as_ref().is_some_and(|clock| {
                            clock.recent() && !clock.recent_for(NativeClockUse::JournalMutationPreparation)
                        })
                    {
                        if let Err(error) = self.observe_native_clock_for(
                            &cancel, NativeClockUse::JournalMutationPreparation,
                        ).await {
                            let fatal = error.outcome != Outcome::NotSent
                                || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected);
                            let _ = reply.send(Err(Error::before(error.cause)));
                            return fatal;
                        }
                    }
                    self.trace
                        .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
                    let checked = self.drain_scope_input().and_then(|()| {
                        observed_guard!(
                            guard.check_assets(self.latest_assets.as_ref()),
                            "guarded-request",
                            "assets-predicate"
                        )?;
                        observed_guard!(
                            guard.check_ack_window(&self.cache, self.sequence),
                            "guarded-request",
                            "ack-window"
                        )?;
                        guard
                            .recheck(
                                &self.codec,
                                self.session_nonce,
                                self.latest_role.as_ref(),
                                self.native_clock.as_ref(),
                                self.activity_epoch.load(Ordering::SeqCst),
                            )
                            .map_err(Failure::from)
                    });
                    if let Err(failure) = checked {
                        #[cfg(test)]
                        {
                            self.diagnose_guard_refusal("guarded-request", "admission-refused");
                            guard.diagnose_refusal(
                                "actor-send-admission-refused",
                                self.scope_refusal_input(),
                            );
                        }
                        let fatal =
                            matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected);
                        let error = Error::before(failure.cause);
                        if fatal {
                            self.record_close(CloseContext::active(
                                ClosePhase::GuardedRequest,
                                spec,
                                &error,
                                failure.reason(),
                                failure.wire_fault,
                            ));
                        }
                        let _ = reply.send(Err(error));
                        if fatal {
                            return true;
                        }
                        return false;
                    }
                    if cancel.is_cancelled() || reply.is_closed() || stop.is_cancelled() {
                        #[cfg(test)]
                        {
                            self.diagnose_guard_refusal("guarded-request", "cancelled-after-check");
                            guard.diagnose_refusal(
                                "actor-send-cancelled-after-check",
                                self.scope_refusal_input(),
                            );
                        }
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    let formation=match guard.formation_admission(){Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
                    if let Some(original)=&formation{if original.check_request(spec.command,&body).is_err(){let _=reply.send(Err(Error::before(Cause::ScopeChanged)));return false;}}
                    let stargod = match guard.stargod_admission() {
                        Ok(value) => value,
                        Err(cause) => { let _ = reply.send(Err(Error::before(cause))); return false; }
                    };
                    if spec.command == 31607 {
                        if stargod.as_ref().is_none_or(|original| original.check_operation(&body).is_err()) {
                            let _ = reply.send(Err(Error::before(Cause::ScopeChanged))); return false;
                        }
                    } else if stargod.is_some() {
                        let _ = reply.send(Err(Error::before(Cause::ScopeChanged))); return false;
                    }
                    let holy_refine=match guard.holy_refine_admission(){Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
                    if matches!(spec.command,11090|11094){if holy_refine.as_ref().is_none_or(|owner|owner.require(spec.command,&body).is_err()){let _=reply.send(Err(Error::before(Cause::ScopeChanged)));return false;}}
                    else if holy_refine.is_some(){let _=reply.send(Err(Error::before(Cause::ScopeChanged)));return false;}
                    let composite=match guard.festivalclaim_scope(){Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
                    let composite=if let Some(scope)=composite{match festivalclaim_wire::BoundWrite::capture(scope,guard.clone(),&self.codec,spec.command,&body){Ok(value)=>Some(value),Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}}}else{None};
                    let account_permit = match guard.account_send_permit() {
                        Ok(permit) => permit,
                        Err(cause) => {
                            let _ = reply.send(Err(Error::before(cause)));
                            return false;
                        }
                    };
                    if let Err(cause) =
                        guard.record_wire_assets(self.sequence, self.latest_assets.as_ref())
                    {
                        #[cfg(test)]
                        {
                            self.diagnose_guard_refusal("guarded-request", "wire-assets-record");
                            guard.diagnose_refusal(
                                "actor-send-wire-assets-record",
                                self.scope_refusal_input(),
                            );
                        }
                        let _ = reply.send(Err(Error::before(cause)));
                        return false;
                    }
                    if self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some(){
                        let _=reply.send(Err(Error::before(Cause::ScopeChanged)));return false;
                    }
                    self.stargod_send = stargod;
                    self.holy_refine_send=holy_refine;
                    self.formation_send=formation;
                    self.festivalclaim_send=composite;
                    self.ordinary_free_send=guard.free_receipt_owner().map(|owner|(guard.clone(),owner));
                    let result = tokio::select! {
                        biased;
                        _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::Mutation)),
                        _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::Mutation)),
                        result = async {
                            if self.ordinary_free_send.is_none() {
                                return tokio::time::timeout(spec.timeout,self.perform_with_account_permit(
                                    spec.command,&body,spec.expected,None,account_permit,
                                )).await;
                            }
                            // Local receipt validation can consume the send budget.
                            // Once sent, allow a full reply window without sending twice.
                            let sent = tokio::time::timeout(spec.timeout,self.send(spec.command,&body)).await;
                            drop(account_permit);
                            match sent {
                                Ok(Ok(())) => tokio::time::timeout(spec.timeout,self.await_reply(spec.expected,None)).await,
                                Ok(Err(failure)) => Ok(Err(failure)),
                                Err(elapsed) => Err(elapsed),
                            }
                        } => {
                            match result {
                                Ok(Ok(packet)) => Ok(packet),
                                Ok(Err(failure)) => Err(TerminalFailure::after(failure,Effect::Mutation)),
                                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
                            }
                        },
                    };
                    self.stargod_send = None;
                    self.formation_send=None;
                    let result=match result{Err(mut failure)=>{
                        if self.holy_refine_send.as_ref().is_some_and(|owner|owner.proven_not_sent())||self.festivalclaim_send.as_ref().is_some_and(|bound|bound.proves_not_sent())||self.ordinary_free_send.as_ref().is_some_and(|(_,owner)|owner.proven_not_sent()){failure.error=Error::before(failure.error.cause);}Err(failure)
                    },Ok(value)=>Ok(value)};
                    self.festivalclaim_send=None;
                    self.holy_refine_send=None;
                    self.ordinary_free_send=None;
                    let fatal = match &result { Ok(_) => false, Err(failure) => !(crate::spending::is_full_approval_active() && failure.error.outcome == Outcome::NotSent && failure.error.cause == Cause::ScopeChanged && self.buffer.is_empty() && !self.stop.is_cancelled()) };
                    let result = if fatal { self.terminal_result(ClosePhase::GuardedRequest, spec, result) } else { result.map_err(|failure| failure.error) };
                    let _ = reply.send(result);
                    fatal
                    }).await { break; }
                }
                Event::Message(Some(Message::Bag {
                    command,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    self.trace
                        .begin(ClosePhase::BagCollection, CloseStage::Encoding);
                    let result = tokio::select! {
                        biased;
                        _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
                        _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
                        result=tokio::time::timeout(Duration::from_secs(20),self.collect_bag(command))=>{
                            match result {
                                Ok(Ok(packets))=>Ok(packets),
                                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                                Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
                            }
                        },
                    };
                    let result = self.terminal_result(
                        ClosePhase::BagCollection,
                        RequestSpec {
                            command,
                            expected: command,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(20),
                        },
                        result,
                    );
                    let failed = result.is_err();
                    let _ = reply.send(result);
                    if failed {
                        return true;
                    }
                    false
                    }).await { break; }
                }
                Event::Message(Some(Message::AccountStage(message))) => {
                    if boxed_call(|| self.account_stage_message(*message)).await {
                        break;
                    }
                }
                Event::Message(Some(Message::Request {
                    command,
                    body,
                    expected,
                    effect,
                    timeout,
                    after_sequence,
                    cancel,
                    reply,
                })) => {
                    if boxed_call(|| async {
                    if cancel.is_cancelled() || reply.is_closed() {
                        let _ = reply.send(Err(Error::before(Cause::Cancelled)));
                        return false;
                    }
                    self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
                    let result = tokio::select! {
                        biased;
                        _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), effect)),
                        _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, effect)),
                        result = tokio::time::timeout(timeout, self.perform(command, &body, expected, after_sequence)) => {
                            match result {
                                Ok(Ok(packet)) => Ok(packet),
                                Ok(Err(failure)) => Err(TerminalFailure::after(failure, effect)),
                                Err(_) => Err(TerminalFailure::timeout(effect)),
                            }
                        }
                    };
                    let fatal = match &result { Ok(_) => false, Err(failure) => !(crate::spending::is_full_approval_active() && failure.error.outcome == Outcome::NotSent && failure.error.cause == Cause::ScopeChanged && self.buffer.is_empty() && !self.stop.is_cancelled()) };
                    let result = if fatal {
                        self.terminal_result(
                            ClosePhase::Request,
                            RequestSpec {
                                command,
                                expected,
                                effect,
                                timeout,
                            },
                            result,
                        )
                    } else {
                        result.map_err(|failure| failure.error)
                    };
                    let _ = reply.send(result);
                    fatal
                    }).await { break; }
                }
            }
        }
        self.stonedun_abort_collector();
        self.dispatch_reads.close();
        self.stonedun_reads.close();
        self.recruit_reads.close();
        self.stop.cancel();
        self.receiver.close();
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::DispatchRead(message) => (*message).disconnected(),
                Message::RecruitRead(message) => (*message).disconnected(),
                Message::RecruitSingle(message) => (*message).disconnected(),
                Message::RecruitConfigured180(message) => (*message).disconnected(),
                Message::Arena235(message)=>(*message).disconnected(),
                Message::Guildboss(message)=>(*message).disconnected(),
                Message::Bossrealm(message)=>(*message).disconnected(),
                Message::Guildsecret(message)=>(*message).disconnected(),
                Message::Labyrinth(message) => (*message).disconnected(),
                Message::CompositeRead(message)=>(*message).disconnected(),
                Message::CompositeTrace(message)=>(*message).disconnected(),
                Message::Guildbox(message)=>(*message).disconnected(),
                Message::Element(message)=>(*message).disconnected(),
                #[cfg(all(test, windows))]
                Message::StonedunBefore(message) => (*message).disconnected(),
                #[cfg(all(test, windows))]
                Message::StonedunAction(message) => (*message).disconnected(),
                Message::StonedunInvocation(message) => (*message).disconnected(),
                #[cfg(test)]
                Message::GuildWarBox(message) => (*message).disconnected(),
                #[cfg(test)]
                Message::DiamondObservation { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                #[cfg(test)]
                Message::EquipmentObservation(message) => message.disconnected(),
                Message::DispatchClaim(message) => (*message).disconnected(),
                Message::AccountStage(message) => (*message).disconnected(),
                Message::SelectedEquipmentDaily { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::DonationObservation { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::TowerObservation { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::PrepareFirstTowerBuy { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::FirstTowerBuy { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::PrepareTowerSweep { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::TowerSweep { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::ReadTowerSet { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::PrepareDonationGuard { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::GuardedDonation { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                #[cfg(test)]
                Message::CoinQuery { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::ObserveClock { reply, .. }
                | Message::ObserveBoundedClock { reply, .. }
                | Message::ObserveMutationClock { reply, .. }
                | Message::ObserveJournalMutationClock { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                #[cfg(debug_assertions)]
                Message::ClockControl { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::Request { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::DailyInitial(message)=>message.disconnected(),
                Message::GuardedRequest { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::PrepareGuard { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::Bag { reply, .. } => {
                    let _ = reply.send(Err(Error::before(Cause::Disconnected)));
                }
                Message::HotelDate(message) => (*message).disconnected(),
                Message::QuickBattle(message) => (*message).disconnected(),
                Message::UseGift(message) => (*message).disconnected(),
                Message::Helper(message) => (*message).disconnected(),
                Message::Heaven(message) => (*message).disconnected(),
                Message::Endless(message) => (*message).disconnected(),
                Message::StorySweep(message) => (*message).disconnected(),
                Message::Pyramid(message) => (*message).disconnected(),
                Message::Blackshop(message) => (*message).disconnected(),
                Message::ShopPurchase(message) => (*message).disconnected(),
                Message::Interstellar(message) => (*message).disconnected(),
                Message::Crossarena(message) => (*message).disconnected(),
                Message::Crossladder(message) => (*message).disconnected(),
                Message::Elitematch(message) => (*message).disconnected(),
                Message::StargodDraw(message) => (*message).disconnected(),
                Message::TrialTraining(message) => (*message).disconnected(),
                Message::PractisePrimus(message) => (*message).disconnected(),
                Message::CompleteFourScope(message)=>{let _=message.reply.send(Err(Error::before(Cause::Disconnected)));}
                Message::ActchainScope(message)=>{let _=message.reply.send(Err(Error::before(Cause::Disconnected)));}
                Message::AdditionalPlay(message) => (*message).disconnected(),
                Message::Gemrealm(message) => (*message).disconnected(),
                Message::ArenaTeam(message) => (*message).disconnected(),
                Message::Battlepass(message) => (*message).disconnected(),
                _ => {}
            }
        }
        let _ = self.stream.shutdown().await;
        let _ = self.status.send(false);
    }

    async fn observe_coin(
        &mut self,
        query: CoinQuery,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::CoinSnapshot, Error> {
        self.trace.begin(ClosePhase::Request, CloseStage::Draining);
        if let Err(failure) = self.drain_scope_input() {
            let error = Error::before(failure.cause);
            if matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected) {
                let mut context = CloseContext::passive(
                    ClosePhase::Request,
                    failure.reason(),
                    failure.cause,
                    failure.wire_fault,
                );
                context.outcome = Some(Outcome::NotSent);
                self.record_close(context);
            }
            return Err(error);
        }
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if matches!(query, CoinQuery::Snapshot) {
            return Ok(self.coins.snapshot());
        }
        // Refresh requires a new server baseline, even when the cache is valid.
        let before = self.sequence;
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let body = self.codec.encode(10300, &json!({})).map_err(|_| {
            let mut context = CloseContext::passive(
                ClosePhase::Request,
                CloseReason::InvalidPacket,
                Cause::InvalidPacket,
                Some(WireFault::invalid(
                    FaultKind::LocalEncoding,
                    self.buffer.len(),
                )),
            );
            context.command = Some(10300);
            context.expected = Some(10302);
            context.effect = Some(Effect::ReadOnly);
            context.outcome = Some(Outcome::NotSent);
            self.record_close(context);
            Error::before(Cause::InvalidPacket)
        })?;
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            result = tokio::time::timeout(Duration::from_secs(6), self.read_wallet(&body, None, AssetRead::Server)) => {
                match result {
                    Ok(Ok(packet)) => {
                        let valid_full = packet.sequence > before
                            && packet.tail.is_empty()
                            && self.coins.snapshot().values().is_some_and(|values| {
                                values.full_baseline().sequence() == packet.sequence
                            });
                        if valid_full {
                            Ok(packet)
                        } else {
                            Err(TerminalFailure::after(
                                Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()), Effect::ReadOnly,
                            ))
                        }
                    },
                    Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                    Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
                }
            },
        };
        let result = result.and_then(|_| {
            self.drain_scope_input()
                .map_err(|failure| TerminalFailure::after(failure, Effect::ReadOnly))?;
            if cancel.is_cancelled() || self.stop.is_cancelled() {
                return Err(TerminalFailure::cancelled(
                    if self.stop.is_cancelled() {
                        self.diagnostic.stop_reason()
                    } else {
                        CloseReason::RequestCancelled
                    },
                    Effect::ReadOnly,
                ));
            }
            let snapshot = self.coins.snapshot();
            if snapshot.session_nonce() != self.session_nonce
                || snapshot.cursor() != self.sequence
                || !snapshot
                    .values()
                    .is_some_and(|values| values.full_baseline().sequence() > before)
            {
                return Err(TerminalFailure::after(
                    Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()),
                    Effect::ReadOnly,
                ));
            }
            Ok(snapshot)
        });
        self.terminal_result(
            ClosePhase::Request,
            RequestSpec {
                command: 10300,
                expected: 10302,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            result,
        )
    }

    async fn observe_native_clock(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<NativeTime, Error> {
        self.observe_native_clock_for(cancel, NativeClockUse::Observation)
            .await
    }

    async fn observe_native_clock_for(
        &mut self,
        cancel: &CancellationToken,
        purpose: NativeClockUse,
    ) -> Result<NativeTime, Error> {
        self.observe_native_clock_with_reuse(cancel, purpose, true)
            .await
    }

    async fn observe_native_clock_with_reuse(
        &mut self,
        cancel: &CancellationToken,
        purpose: NativeClockUse,
        reuse: bool,
    ) -> Result<NativeTime, Error> {
        self.observe_clock_inner(cancel,purpose,reuse,None).await
    }

    async fn observe_bounded_clock_native(
        &mut self, cancel: &CancellationToken, purpose: NativeClockUse,
    ) -> Result<NativeTime,Error> {
        self.observe_clock_inner(cancel,purpose,true,Some(Instant::now()+Duration::from_secs(6))).await
    }

    async fn observe_clock_inner(&mut self,cancel:&CancellationToken,purpose:NativeClockUse,reuse:bool,resource_deadline:Option<Instant>)->Result<NativeTime,Error>{
        self.trace.begin(ClosePhase::Request, CloseStage::Draining);
        let drained=match resource_deadline{
            Some(deadline)=>self.drain_resource_clock_input(cancel,deadline).await,
            None=>self.drain_scope_input(),
        };
        if let Err(failure) = drained {
            #[cfg(debug_assertions)]
            if resource_deadline.is_some() && std::env::var_os("NVSHEN_RESOURCE_CLOCK_TRACE").is_some() {
                eprintln!("RESOURCE_CLOCK input not ready: {:?}; buffered_bytes={}",failure.cause,self.buffer.len());
            }
            let error = Error::before(failure.cause);
            if matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected) {
                let mut context = CloseContext::passive(
                    ClosePhase::Request,
                    failure.reason(),
                    failure.cause,
                    failure.wire_fault,
                );
                context.outcome = Some(Outcome::NotSent);
                self.record_close(context);
            }
            return Err(error);
        }
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if let Some(clock) = &self.native_clock {
            if !clock.valid() {
                #[cfg(debug_assertions)]
                if resource_deadline.is_some() && std::env::var_os("NVSHEN_RESOURCE_CLOCK_TRACE").is_some() {
                    eprintln!("RESOURCE_CLOCK invalid latest native sample; query not sent");
                }
                return Err(Error::before(Cause::ScopeChanged));
            }
            if reuse && clock.recent_for(purpose) {
                return clock.observation(self.session_nonce).map_err(Error::before);
            }
        }
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let body = self.codec.encode(1199, &json!({})).map_err(|_| {
            let mut context = CloseContext::passive(
                ClosePhase::Request,
                CloseReason::InvalidPacket,
                Cause::InvalidPacket,
                Some(WireFault::invalid(
                    FaultKind::LocalEncoding,
                    self.buffer.len(),
                )),
            );
            context.command = Some(1199);
            context.expected = Some(1199);
            context.effect = Some(Effect::ReadOnly);
            context.outcome = Some(Outcome::NotSent);
            self.record_close(context);
            Error::before(Cause::InvalidPacket)
        })?;
        let stop = self.stop.clone();
        let deadline=resource_deadline.unwrap_or_else(||Instant::now()+Duration::from_secs(6));
        if Instant::now()>=deadline{return Err(Error::before(Cause::Timeout));}
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            result = tokio::time::timeout_at(deadline, self.perform(1199, &body, 1199, None)) => {
                match result {
                    Ok(Ok(packet)) => {
                        if packet.tail.is_empty() && self.native_clock.as_ref().is_some_and(NativeClock::recent) {
                            Ok(packet)
                        } else {
                            Err(TerminalFailure::after(
                                Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()), Effect::ReadOnly,
                            ))
                        }
                    },
                    Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                    Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
                }
            },
        };
        let result = result.and_then(|_| {
            self.drain_scope_input()
                .map_err(|failure| TerminalFailure::after(failure, Effect::ReadOnly))?;
            if cancel.is_cancelled() || self.stop.is_cancelled() {
                return Err(TerminalFailure::cancelled(
                    if self.stop.is_cancelled() {
                        self.diagnostic.stop_reason()
                    } else {
                        CloseReason::RequestCancelled
                    },
                    Effect::ReadOnly,
                ));
            }
            self.native_clock
                .as_ref()
                .ok_or_else(|| {
                    TerminalFailure::after(
                        Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()),
                        Effect::ReadOnly,
                    )
                })?
                .observation(self.session_nonce)
                .map_err(|cause| TerminalFailure::after(cause.into(), Effect::ReadOnly))
        });
        self.terminal_result(
            ClosePhase::Request,
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            result,
        )
    }

    #[inline(never)]
    fn send<'a>(&'a mut self, command: u16, body: &'a [u8])
        -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<(), Failure>>+Send+'a>> {
        Box::pin(self.send_inner(command, body, AssetRead::SessionPair))
    }
    async fn send_inner(&mut self, command: u16, body: &[u8], assets: AssetRead) -> Result<(), Failure> {
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("send-enter",body);}
        #[cfg(all(test, windows))]
        let _deep_send = self.guildboss_cost_test("send.all");
        #[cfg(all(test, windows))]
        let deep_before_wire = self.guildboss_cost_test("send.before-game-wire");
        let formation=self.formation_send.clone();
        let _formation_account=if let Some(original)=&formation{
            if self.gemrealm.is_some()||self.interstellar.is_some()||self.holy_refine_send.is_some(){return Err(Cause::ScopeChanged.into());}
            original.check_request(command,body).map_err(|_|Cause::ScopeChanged)?;
            Some(original.send_permit().map_err(|_|Cause::ScopeChanged)?)
        }else{
            if matches!(command,11212|25211|28611)
                && !(command==11212&&self.gemrealm.is_some()||command==28611&&self.interstellar.is_some()){
                return Err(Cause::ScopeChanged.into());
            }None
        };
        let _holy_sql=if matches!(command,11090|11094){Some(self.holy_refine_send.as_ref().ok_or(Cause::ScopeChanged)?.send_lease().map_err(|_|Cause::ScopeChanged)?)}else{None};
        if matches!(command,11090|11094){let original=self.holy_refine_send.as_ref().ok_or(Cause::ScopeChanged)?;
            original.require(command,body).map_err(|_|Cause::ScopeChanged)?;original.check_window(&self.cache,self.sequence).map_err(|_|Cause::ScopeChanged)?;}
        if command == 31607 {
            let original = self.stargod_send.as_ref().ok_or(Cause::ScopeChanged)?;
            original.check_operation(body).map_err(|_| Cause::ScopeChanged)?;
            original.check_equipment_window(&self.cache, self.sequence).map_err(|_| Cause::ScopeChanged)?;
        }
        let _pass_daily_account=festivalclaim_wire::observed("send.pass_complete_daily_before_send_v8",self.pass_complete_daily_before_send_v8(command))?;
        let _sweep_account=festivalclaim_wire::observed("send.sweep_before_send",self.sweep_before_send(command,body))?;
        let _pyramid_account=festivalclaim_wire::observed("send.pyramid_before_send",self.pyramid_before_send(command,body))?;
        let _gift_account=festivalclaim_wire::observed("send.gift_before_send",self.gift_before_send(command,body))?;
        let _helper_account=festivalclaim_wire::observed("send.helper_before_send",self.helper_before_send(command,body))?;
        let _heaven_account=festivalclaim_wire::observed("send.heaven_before_send",self.heaven_before_send(command,body))?;
        let _bossrealm_account=festivalclaim_wire::observed("send.bossrealm_before_send",self.bossrealm_before_send(command,body))?;
        let _endless2_account=festivalclaim_wire::observed("send.endless2_before_send",self.endless2_before_send(command,body))?;
        festivalclaim_wire::observed("send.festivalclaim_before_send",self.festivalclaim_before_send(command,body))?;
        let _blackshop_account=if self.shop_purchase.is_none(){self.blackshop_before_send(command,body)?}else{None};
        let _shop_purchase_account=self.shop_purchase_before_send(command,body)?;
        let _guild_modes_account=self.guild_modes_before_send(command,body)?;
        let _home_progression_account=self.home_progression_before_send(command,body)?;
        let _guildsecret_account=self.guildsecret_before_send(command,body)?;
        let _interstellar_account=if formation.is_some()&&command==28611{None}else{self.interstellar_before_send(command,body)?};
        let _crossarena_account=self.crossarena_before_send(command,body)?;
        let _crossladder_account=self.crossladder_before_send(command,body)?;
        let _elitematch_account=self.elitematch_before_send(command,body)?;
        let _stargod_draw_account=self.stargod_draw_before_send(command,body)?;
        let _trial_training_account=self.trial_training_before_send(command,body)?;
        let _practise_primus_account=self.practise_primus_before_send(command,body)?;
        self.complete_four_before_send()?;self.actchain_before_send()?;
        let _additional_play_account=self.additional_play_before_send(command,body)?;
        let _gemrealm_account=if formation.is_some()&&command==11212{None}else{self.gemrealm_before_send(command,body)?};
        let _arena_team_account=self.arena_team_before_send(command,body)?;
        let _labyrinth_account=self.labyrinth_before_send(command,body)?;
        let _festivalclaim_pass_account=self.pass_receipts.composite_account_permit(&self.codec,command,body).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let _guildbox_account=festivalclaim_wire::observed("send.guildbox_before_send",self.guildbox_before_send(command,body))?;
        let _element_account=festivalclaim_wire::observed("send.element_before_send",self.element_before_send(command,body))?;
        let _arena235_account=festivalclaim_wire::observed("send.arena235_before_send",self.arena235_before_send(command,body))?;
        let _guildboss_account=festivalclaim_wire::observed("send.guildboss_before_send",self.guildboss_before_send(command,body))?;
        let _recruit_account_permit = festivalclaim_wire::observed("send.recruit_action_before_send",self.recruit_action_before_send(command, body))?;
        let _cleanup_account_permit = festivalclaim_wire::observed("send.recruit_cleanup_before_send",self.recruit_cleanup_before_send(command, body))?;
        let _stonedun_action_permit = festivalclaim_wire::observed("send.stonedun_action_before_send",self.stonedun_action_before_send(command, body))?;
        let _stonedun_account_permit = festivalclaim_wire::observed("send.stonedun_before_send",self.stonedun_before_send(command, body))?;
        let delegated = self.recruit_cleanup.as_ref().is_some_and(|state|state.delegates_read());
        let read_owned = self.recruit_action.is_none() && (self.recruit_cleanup.is_none() || delegated);
        if read_owned { festivalclaim_wire::observed("send.recruit_before_send",self.recruit_before_send(command, body))?; }
        self.diagnostic.advance_equipment_daily_activity();
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("send-after-original-before-checks",body);}
        self.trace.stage(CloseStage::Encoding);
        let _festivalclaim_lease=festivalclaim_wire::observed("send.festivalclaim_socket_lease",self.festivalclaim_socket_lease(command,body))?;
        let mut bytes = Vec::new();
        let mut signed = None;
        if needs_signature(command) {
            let index = self
                .index
                .checked_add(1)
                .ok_or_else(|| Failure::invalid(FaultKind::LocalEncoding, self.buffer.len()))?;
            let time = match self.interstellar_signing_time(command,body)? {
                Some(time)=>time,
                None=>match self.labyrinth_signing_time(command,body)?.or(self.guildsecret_signing_time(command,body)?).or(self.guild_modes_signing_time(command,body)?).or(self.endless2_signing_time(command,body)?).or(self.bossrealm_signing_time(command,body)?).or(self.element_signing_time(command,body)?).or(self.arena235_signing_time(command,body)?){
                    Some(time)=>time,
                    None=>match self.pass_shared_signing_time25231(command,body)? {
                    Some(time)=>time,
                    None=>epoch()
                        .checked_add(self.time_diff)
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or_else(|| Failure::invalid(FaultKind::LocalEncoding, self.buffer.len()))?,
                    },
                },
            };
            let signature = signing_fields(command, index, time);
            let body = self
                .codec
                .encode(1197, &signature)
                .map_err(|_| Failure::invalid(FaultKind::LocalEncoding, self.buffer.len()))?;
            bytes.extend(
                codec::frame(1197, &body)
                    .map_err(|_| Failure::invalid(FaultKind::LocalEncoding, self.buffer.len()))?,
            );
            self.index = index;
            signed = Some((index, body.len()));
        }
        bytes.extend(
            codec::frame(command, body)
                .map_err(|_| Failure::invalid(FaultKind::LocalEncoding, self.buffer.len()))?,
        );
        self.trace.stage(CloseStage::Writing);
        if let Some((index, size)) = signed {
            self.trace.write(1197, size, Some(index), false);
        }
        self.trace
            .write(command, body.len(), signed.map(|(index, _)| index), false);
        self.stonedun_reads.action_enter_write(command, body)?;
        self.stonedun_reads.sending(command, body, &bytes, self.sequence);
        if read_owned {
            if delegated {self.recruit_reads.sending_delegated_cleanup213(command,body,&bytes,self.sequence)?;}
            else {self.recruit_reads.sending(command,body,&bytes,self.sequence)?;}
        }
        festivalclaim_wire::observed("send.recruit_action_sending",self.recruit_action_sending(command, body, &bytes, self.sequence))?;
        festivalclaim_wire::observed("send.recruit_cleanup_sending",self.recruit_cleanup_sending(command, body, &bytes, self.sequence))?;
        if let Err(error)=festivalclaim_wire::observed("send.arena235_sending",self.arena235_sending(command,body,&bytes,self.sequence)) {
            // Arena journal preparation has not touched the socket.
            if matches!(command,20203|20206|20207) {
                if let Some((index,_))=signed {self.index=index-1;}
            }
            return Err(error);
        }
        festivalclaim_wire::observed("send.guildboss_sending",self.guildboss_sending(command,body,&bytes,self.sequence))?;
        #[cfg(all(test, windows))]
        drop(deep_before_wire);
        festivalclaim_wire::observed("send.gift_sending",self.gift_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.helper_sending",self.helper_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.heaven_sending",self.heaven_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.bossrealm_sending",self.bossrealm_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.endless2_sending",self.endless2_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.guildbox_sending",self.guildbox_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.element_sending",self.element_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.sweep_sending",self.sweep_sending(command,body,&bytes,self.sequence))?;
        festivalclaim_wire::observed("send.pyramid_sending",self.pyramid_sending(command,body,&bytes,self.sequence))?;
        if self.shop_purchase.is_none(){self.blackshop_sending(command,body,&bytes,self.sequence)?;}
        if self.shop_purchase.is_some(){self.shop_purchase_sending(command,body,&bytes,self.sequence)?;}
        bytes=self.guild_modes_expand_wire(command,body,bytes)?;
        if self.guild_modes.is_some(){self.guild_modes_sending(command,body,&bytes,self.sequence)?;}
        if self.home_progression.is_some(){self.home_progression_sending(command,body,&bytes,self.sequence)?;}
        self.guildsecret_sending(command,body,&bytes,self.sequence)?;
        self.interstellar_sending(command,body,&bytes,self.sequence)?;
        self.crossarena_sending(command,body,&bytes,self.sequence)?;
        self.crossladder_sending(command,body,&bytes,self.sequence)?;
        self.elitematch_sending(command,body,&bytes,self.sequence)?;
        self.stargod_draw_sending(command,body,&bytes,self.sequence)?;
        self.trial_training_sending(command,body,&bytes,self.sequence)?;
        self.practise_primus_sending(command,body,&bytes,self.sequence)?;
        self.additional_play_sending(command,body,&bytes,self.sequence)?;
        self.gemrealm_sending(command,body,&bytes,self.sequence)?;
        self.arena_team_sending(command,body,&bytes,self.sequence)?;
        self.labyrinth_sending(command,body,&bytes,self.sequence)?;
        #[cfg(all(test,windows))]
        if let Some(prefix)=recruit_native_read::action::take_arena235_partial(command,&bytes) {
            let _arena_sql=self.arena_bossrealm_socket_guard(command,body)?;
            festivalclaim_wire::observed("send.pyramid_socket_enter",self.pyramid_socket_enter(command))?;
            self.complete_four_before_send()?;self.actchain_before_send()?;
            festivalclaim_wire::observed("send.festivalclaim_entering",self.festivalclaim_entering(command,body))?;
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]
        recruit_native_read::cleanup::pause_cleanup_socket145(command,&mut self.stream,&bytes,&self.diagnostic).await?;
        #[cfg(all(test, windows))]
        if let Some(prefix) = recruit_native_read::action::take_test_partial_draw_prefix(command, &bytes) {
            let _arena_sql=self.arena_bossrealm_socket_guard(command,body)?;
            festivalclaim_wire::observed("send.pyramid_socket_enter",self.pyramid_socket_enter(command))?;
            self.complete_four_before_send()?;self.actchain_before_send()?;
            festivalclaim_wire::observed("send.festivalclaim_entering",self.festivalclaim_entering(command,body))?;
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await
                .map_err(|error| Failure::io(WireOperation::Write, &error, self.buffer.len()))?;
            let interrupted=std::io::Error::new(std::io::ErrorKind::ConnectionAborted,
                "recruit111 actual native prefix written; fixture interrupts remainder");
            return Err(Failure::io(WireOperation::Write, &interrupted, self.buffer.len()));
        }
        #[cfg(all(test, windows))]
        if let Some(prefix) = recruit_native_read::cleanup::take_test_partial_cleanup_prefix(command, &bytes) {
            let _arena_sql=self.arena_bossrealm_socket_guard(command,body)?;
            festivalclaim_wire::observed("send.pyramid_socket_enter",self.pyramid_socket_enter(command))?;
            self.complete_four_before_send()?;self.actchain_before_send()?;
            festivalclaim_wire::observed("send.festivalclaim_entering",self.festivalclaim_entering(command,body))?;
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await
                .map_err(|error| Failure::io(WireOperation::Write, &error, self.buffer.len()))?;
            return Err(Failure::from(Cause::Disconnected));
        }
        #[cfg(all(test, windows))]
        let deep_socket_write = self.guildboss_cost_test("send.socket-write");
        #[cfg(all(test,windows))]
        if let Some(prefix)=crate::receipts::festivalclaim::test_hooks::take_partial(command,&bytes){
            self.complete_four_before_send()?;self.actchain_before_send()?;
            festivalclaim_wire::observed("send.festivalclaim_entering",self.festivalclaim_entering(command,body))?;
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            return Err(Cause::Disconnected.into());
        }
        festivalclaim_wire::observed("send.guildbox_socket_entering",self.guildbox_socket_entering(command))?;
        festivalclaim_wire::observed("send.pyramid_socket_enter",self.pyramid_socket_enter(command))?;
            self.complete_four_before_send()?;self.actchain_before_send()?;
            festivalclaim_wire::observed("send.festivalclaim_entering",self.festivalclaim_entering(command,body))?;
        festivalclaim_wire::observed("send.element_socket_entering",self.element_socket_entering(command))?;
        festivalclaim_wire::observed("send.heaven_socket_entering",self.heaven_socket_entering(command))?;
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("send-before-original-pass-sql",body);}
        festivalclaim_wire::observed("send.combined_socket_owner_exclusive",self.combined_socket_owner_exclusive(command))?;
        let ordinary_free_sql=festivalclaim_wire::observed("send.ordinary_free_socket_lease",self.ordinary_free_socket_lease(command,body))?;
        let helper_socket_sql=festivalclaim_wire::observed("send.helper_socket_guard",self.helper_socket_guard(command,body))?;
        let _pass_shared_manual_sql=festivalclaim_wire::observed("send.pass_shared_manual_sql25231",self.pass_shared_manual_sql25231(command,body))?;
        // Original V8 Pass owns its original single same-DB lease. Other
        // native producers only take their command-specific typed lease.
        let _pass_daily_final_account=festivalclaim_wire::observed("send.pass_complete_daily_socket_entering_v8",self.pass_complete_daily_socket_entering_v8(command,body))?;
        let _pass_canonical_sql=festivalclaim_wire::observed("send.pass_canonical_socket_lease",self.pass_canonical_socket_lease(command,body))?;
        // A single reverse socket lease checks BOTH module tables and the
        // original typed own/foreign matrix on its held connection. Pass owns
        // its existing lease and performs those checks in that connection.
        let (other_native_socket_sql,heaven_socket_sql)=if _pass_daily_final_account.is_none()&&_pass_shared_manual_sql.is_none()&&_pass_canonical_sql.is_none(){([
            self.recruit_bossrealm_socket_guard(command,body)?,self.cleanup_bossrealm_socket_guard(command,body)?,
            self.arena_bossrealm_socket_guard(command,body)?,self.guildboss_bossrealm_socket_guard(command,body)?,
            self.guildbox_bossrealm_socket_guard(command,body)?,self.gift_bossrealm_socket_guard(command,body)?,
            self.sweep_bossrealm_socket_guard(command,body)?,self.element_bossrealm_socket_guard(command,body)?,
            self.pyramid_bossrealm_socket_guard(command,body)?
        ],self.heaven_bossrealm_socket_guard(command,body)?)}else{(std::array::from_fn(|_|None),None)};
        let blackshop_socket_lease=if self.shop_purchase.is_none(){self.blackshop_socket_guard(command,body)?}else{None};
        let shop_purchase_socket_lease=if self.shop_purchase.is_some(){self.shop_purchase_socket_guard(command,body)?}else{None};
        let guild_modes_socket_lease=if self.guild_modes.is_some(){self.guild_modes_socket_guard(command,body)?}else{None};
        let home_progression_socket_lease=if self.home_progression.is_some(){self.home_progression_socket_guard(command,body)?}else{None};
        let crossarena_socket_lease=self.crossarena_socket(command,body)?;
        let crossladder_socket_lease=self.crossladder_socket(command,body)?;
        let elitematch_socket_lease=self.elitematch_socket(command,body)?;
        let stargod_draw_socket_lease=self.stargod_draw_socket(command,body)?;
        let trial_training_socket_lease=self.trial_training_socket(command,body)?;
        let practise_primus_socket_lease=self.practise_primus_socket(command,body)?;
        let additional_play_socket_lease=self.additional_play_socket(command,body)?;
        let gemrealm_socket_lease=self.gemrealm_socket(command,body)?;
        let arena_team_socket_lease=self.arena_team_socket(command,body)?;
        #[cfg(all(test,windows))]if let Some(prefix)=trial_training_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        #[cfg(all(test,windows))]if let Some(prefix)=practise_primus_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        #[cfg(all(test,windows))]if let Some(prefix)=additional_play_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        #[cfg(all(test,windows))]if let Some(prefix)=gemrealm_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        let interstellar_socket_lease=self.interstellar_socket_entering(command,body)?;
        #[cfg(all(test,windows))]if let Some(prefix)=interstellar_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=arena_team_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        if self.shop_purchase.is_none(){self.blackshop_socket_enter(command)?;}
        if self.shop_purchase.is_some(){self.shop_purchase_socket_enter(command)?;}
        if self.guild_modes.is_some(){self.guild_modes_socket_enter(command)?;}
        #[cfg(all(test,windows))]if let Some(prefix)=guild_modes_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        if self.home_progression.is_some(){self.home_progression_socket_enter(command)?;}
        #[cfg(all(test,windows))]if let Some(prefix)=home_progression_native::take_partial(command,&bytes){self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|e|Failure::io(WireOperation::Write,&e,self.buffer.len()))?;return Err(Cause::Disconnected.into());}
        #[cfg(all(test,windows))]if let Some(prefix)=crossarena_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=crossladder_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=elitematch_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=stargod_draw_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=blackshop_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=shop_purchase_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            return Err(Cause::Disconnected.into());
        }
        let bossrealm_socket_lease=if _pass_daily_final_account.is_none()&&_pass_shared_manual_sql.is_none()&&_pass_canonical_sql.is_none(){self.bossrealm_socket_entering(command,body)?}else{None};
        let endless2_socket_sql=if _pass_daily_final_account.is_none()&&_pass_shared_manual_sql.is_none()&&_pass_canonical_sql.is_none(){self.endless2_socket_entering(command)?}else{None};
        let guildsecret_socket_lease=if _pass_daily_final_account.is_none()&&_pass_shared_manual_sql.is_none()&&_pass_canonical_sql.is_none(){self.guildsecret_socket_entering(command,body)?}else{None};
        let labyrinth_socket_lease=self.labyrinth_socket_entering(command,body)?;
        #[cfg(all(test,windows))]if let Some(prefix)=labyrinth_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=crate::receipts::ordinary::take_partial(command,&bytes){
            if matches!(command,11090|11094){self.holy_refine_send.as_ref().ok_or(Cause::ScopeChanged)?.enter_wire(command,body).map_err(|_|Cause::ScopeChanged)?;}
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if let Some(prefix)=guildsecret_native::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;return Err(Cause::Disconnected.into());
        }
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("send-before-write-all",body);}
        #[cfg(all(test,windows))]
        if let Some(prefix)=self.helper_partial_prefix(command,&bytes) {
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            return Err(Failure::from(Cause::Disconnected));
        }
        #[cfg(all(test,windows))]
        if let Some(prefix)=crate::receipts::helper_boundary::take_partial(command,&bytes){
            self.diagnostic.actchain_wire_entry(command);self.stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,self.buffer.len()))?;
            crate::receipts::helper_boundary::partial_written(command,prefix,bytes.len());
            return Err(Failure::from(Cause::Disconnected));
        }
        self.complete_four_before_send()?;self.actchain_before_send()?;self.diagnostic.actchain_wire_entry(command);
        if matches!(command,11090|11094){self.holy_refine_send.as_ref().ok_or(Cause::ScopeChanged)?.enter_wire(command,body).map_err(|_|Cause::ScopeChanged)?;}
        festivalclaim_wire::observed("send.heaven_enter_native_wire",self.heaven_enter_native_wire(command,heaven_socket_sql.as_ref()))?;
        let projected = if command == 10300 && assets != AssetRead::Server {
            self.build_synth_10301_packet().zip(self.build_synth_10302_packet())
        } else { None };
        if let Some((role, wallet)) = projected {
            if assets == AssetRead::SessionPair {
                self.synthetic_packets.push_back(role);
            }
            self.synthetic_packets.push_back(wallet);
        } else {
            self.stream
                .write_all(&bytes)
                .await
                .map_err(|error| Failure::io(WireOperation::Write, &error, self.buffer.len()))?;
        }
        drop(blackshop_socket_lease);drop(shop_purchase_socket_lease);drop(guild_modes_socket_lease);drop(home_progression_socket_lease);
        drop(interstellar_socket_lease);
        drop(crossarena_socket_lease);
        drop(crossladder_socket_lease);
        drop(elitematch_socket_lease);
        drop(stargod_draw_socket_lease);
        drop(trial_training_socket_lease);
        drop(practise_primus_socket_lease);
        drop(additional_play_socket_lease);
        drop(gemrealm_socket_lease);
        drop(arena_team_socket_lease);
        drop(endless2_socket_sql);
        drop(helper_socket_sql);
        drop(heaven_socket_sql);
        drop(other_native_socket_sql);
        drop(ordinary_free_sql);
        #[cfg(all(test, windows))]
        drop(deep_socket_write);
        if let Some((index, size)) = signed {
            self.trace.write(1197, size, Some(index), true);
        }
        self.trace
            .write(command, body.len(), signed.map(|(index, _)| index), true);
        self.last_io = Instant::now();
        festivalclaim_wire::observed("send.festivalclaim_written",self.festivalclaim_written())?;
        self.dispatch_reads.sent(command, body, self.sequence);
        self.stonedun_reads.sent(command, body, self.sequence);
        self.stonedun_reads.action_written(command)?;
        self.recruit_action_written(command)?;
        self.recruit_cleanup_written(command)?;
        self.arena235_written(command)?;
        self.guildboss_written(command)?;
        self.gift_written(command)?;
        self.helper_written(command)?;
        self.heaven_written(command)?;
        drop(bossrealm_socket_lease);
        drop(guildsecret_socket_lease);
        drop(labyrinth_socket_lease);
        self.bossrealm_written(command)?;
        self.guildsecret_written(command)?;
        self.labyrinth_written(command)?;
        self.endless2_written(command)?;
        self.guildbox_written(command)?;
        self.element_written(command)?;
        self.sweep_written(command)?;
        self.pyramid_written(command)?;
        if self.shop_purchase.is_none(){self.blackshop_written(command)?;}
        if self.shop_purchase.is_some(){self.shop_purchase_written(command)?;}
        if self.guild_modes.is_some(){self.guild_modes_written(command)?;}
        if self.home_progression.is_some(){self.home_progression_written(command)?;}
        self.interstellar_written(command)?;
        self.crossarena_written(command)?;
        self.crossladder_written(command)?;
        self.elitematch_written(command)?;
        self.stargod_draw_written(command)?;
        self.trial_training_written(command)?;
        self.practise_primus_written(command)?;
        self.additional_play_written(command)?;
        self.gemrealm_written(command)?;
        self.arena_team_written(command)?;
        if read_owned { self.recruit_reads.written(command, body, self.sequence)?; }
        self.stonedun_after_send(command)?;
        Ok(())
    }

    fn drain_scope_input(&mut self) -> Result<(), Failure> {
        if self.drain_available_scope_input(&mut (0,0,0))?{Ok(())}else{Err(Cause::ScopeChanged.into())}
    }

    async fn wait_daily_clock(&mut self, sampled:Instant, deadline:Instant, cancel:&CancellationToken)->Result<(),Cause>{
        let next=sampled+Duration::from_millis(4800);
        if next>=deadline {return Err(Cause::Timeout);}
        tokio::select!{biased;
            _=cancel.cancelled()=>return Err(Cause::Cancelled),
            _=self.stop.cancelled()=>return Err(Cause::Disconnected),
            _=tokio::time::sleep_until(next)=>{}
        }
        self.drain_resource_clock_input(cancel,deadline).await.map_err(|e|e.cause)
    }

    async fn drain_resource_clock_input(&mut self,cancel:&CancellationToken,deadline:Instant)->Result<(),Failure>{
        let mut counts=(0,0,0);
        if self.drain_available_scope_input(&mut counts)?{return Ok(());}
        // Only the already-started frame may wait. Preserve drain budgets and never issue a request here.
        let original=self.sequence;
        let until=deadline.min(Instant::now()+Duration::from_millis(500));
        loop{
            tokio::select!{biased;
                _=cancel.cancelled()=>return Err(Cause::Cancelled.into()),
                _=self.stop.cancelled()=>return Err(Cause::Cancelled.into()),
                _=tokio::time::sleep_until(until)=>return Err(Cause::Timeout.into()),
                ready=self.stream.readable()=>ready.map_err(|error|Failure::io(WireOperation::Read,&error,self.buffer.len()))?,
            }
            if self.drain_available_scope_input(&mut counts)?{return Ok(());}
            if self.sequence!=original{return Err(Cause::ScopeChanged.into());}
        }
    }

    fn drain_available_scope_input(&mut self,progress:&mut (usize,usize,usize))->Result<bool,Failure>{
        self.trace.stage(CloseStage::Draining);
        let (mut frames,mut bytes,mut read_bytes)=*progress;
        #[cfg(test)]
        macro_rules! observed_drain {
            ($result:expr, $predicate:expr $(,)?) => {{
                let result = $result;
                if result.is_err() {
                    self.diagnose_drain_refusal($predicate, frames, bytes, read_bytes);
                }
                result
            }};
        }
        #[cfg(not(test))]
        macro_rules! observed_drain {
            ($result:expr, $predicate:expr $(,)?) => {
                $result
            };
        }
        loop {
            loop {
                if frames >= GUARD_FRAME_BUDGET || bytes >= GUARD_BYTE_BUDGET {
                    #[cfg(test)]
                    self.diagnose_drain_refusal(
                        "frame-or-parsed-byte-budget",
                        frames,
                        bytes,
                        read_bytes,
                    );
                    return Err(Cause::ScopeChanged.into());
                }
                if self.buffer.len() >= 4 {
                    let size = u32::from_be_bytes(self.buffer[..4].try_into().unwrap()) as usize;
                    if !(2..=MAX_BODY + 2).contains(&size) {
                        #[cfg(test)]
                        self.diagnose_drain_refusal(
                            "invalid-frame-length",
                            frames,
                            bytes,
                            read_bytes,
                        );
                        return Err(Failure::invalid(
                            FaultKind::InvalidLength,
                            self.buffer.len(),
                        ));
                    }
                    if size + 4 > GUARD_BYTE_BUDGET - bytes {
                        #[cfg(test)]
                        self.diagnose_drain_refusal(
                            "next-frame-byte-budget",
                            frames,
                            bytes,
                            read_bytes,
                        );
                        return Err(Cause::ScopeChanged.into());
                    }
                }
                let before = self.buffer.len();
                let packet = observed_drain!(
                    take_buffered_packet(&mut self.buffer, &self.codec, &mut self.sequence),
                    "buffered-frame-decode-or-sequence",
                )?;
                let Some(packet) = packet else { break };
                frames += 1;
                bytes += before - self.buffer.len();
                observed_drain!(self.remember(packet), "remember-or-server-close")?;
            }
            let mut chunk = [0u8; 16 * 1024];
            match self.stream.try_read(&mut chunk) {
                Ok(0) => {
                    self.stonedun_reads.input_seen();
                    #[cfg(test)]
                    self.diagnose_drain_refusal("ready-eof", frames, bytes, read_bytes);
                    return Err(Failure::eof(self.buffer.len()));
                }
                Ok(count) => {
                    self.stonedun_reads.input_seen();
                    self.buffer.extend_from_slice(&chunk[..count]);
                    read_bytes += count;
                    if self.buffer.len() > MAX_BODY + 4 + chunk.len() {
                        #[cfg(test)]
                        self.diagnose_drain_refusal("buffer-limit", frames, bytes, read_bytes);
                        return Err(Failure::invalid(FaultKind::BufferLimit, self.buffer.len()));
                    }
                    if read_bytes >= GUARD_BYTE_BUDGET {
                        #[cfg(test)]
                        self.diagnose_drain_refusal(
                            "ready-read-byte-budget",
                            frames,
                            bytes,
                            read_bytes,
                        );
                        return Err(Cause::ScopeChanged.into());
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    *progress=(frames,bytes,read_bytes);
                    return if self.buffer.is_empty() {
                        Ok(true)
                    } else {
                        #[cfg(test)]
                        self.diagnose_drain_refusal(
                            "partial-input-would-block",
                            frames,
                            bytes,
                            read_bytes,
                        );
                        Ok(false)
                    };
                }
                Err(error) => {
                    self.stonedun_reads.input_seen();
                    #[cfg(test)]
                    self.diagnose_drain_refusal("ready-read-io", frames, bytes, read_bytes);
                    return Err(Failure::io(WireOperation::Read, &error, self.buffer.len()));
                }
            }
        }
    }

    fn build_synth_10301_packet(&self) -> Option<Packet> {
        self.latest_role.clone()
    }

    fn build_synth_10302_packet(&self) -> Option<Packet> {
        let data = self.latest_assets.as_ref()?.data.as_ref()?.clone();
        let fields = self.codec.schema.recv.get("10302")?;
        let body: Arc<[u8]> = crate::codec::encode_fields(fields, &data, 0).ok()?.into();
        Some(Packet {
            sequence: 0,
            command: 10302,
            body,
            data: Some(data),
            tail: Arc::from([]),
        })
    }

    fn pop_synthetic_packet(&mut self) -> Result<Option<Packet>, Failure> {
        let Some(mut pkt) = self.synthetic_packets.pop_front() else {
            return Ok(None);
        };
        let next_seq = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| Failure::invalid(FaultKind::SequenceOverflow, self.buffer.len()))?;
        self.sequence = next_seq;
        pkt.sequence = next_seq;
        Ok(Some(pkt))
    }

    fn accept_synth_packet(&mut self, mut pkt: Packet) -> Result<Packet, Failure> {
        let next_seq = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| Failure::invalid(FaultKind::SequenceOverflow, self.buffer.len()))?;
        self.sequence = next_seq;
        pkt.sequence = next_seq;
        self.remember(pkt.clone())?;
        Ok(pkt)
    }

    pub(super) async fn read_actor_packet(&mut self) -> Result<Packet, Failure> {
        if let Some(pkt) = self.pop_synthetic_packet()? {
            return Ok(pkt);
        }
        read_packet(&mut self.stream, &mut self.buffer, &self.codec, &mut self.sequence).await
    }

    pub(super) async fn read_actor_observed_packet(
        &mut self,
        input_version: &AtomicU64,
    ) -> Result<Packet, Failure> {
        self.read_actor_observed_with_buffer(input_version, &mut vec![0; 16 * 1024]).await
    }

    // Buffered readers must consume the same pending role/asset pair as the
    // ordinary reader. Waiting on the socket alone strands the second read.
    async fn read_actor_observed_with_buffer(
        &mut self,
        input_version: &AtomicU64,
        chunk: &mut [u8],
    ) -> Result<Packet, Failure> {
        if let Some(pkt) = self.pop_synthetic_packet()? {
            stonedun_native_read::input_seen(input_version)?;
            return Ok(pkt);
        }
        stonedun_native_read::read_observed_packet_with_buffer(
            &mut self.stream,
            &mut self.buffer,
            &self.codec,
            &mut self.sequence,
            input_version,
            chunk,
        )
        .await
    }

    async fn perform(
        &mut self,
        command: u16,
        body: &[u8],
        expected: u16,
        after_sequence: Option<u64>,
    ) -> Result<Packet, Failure> {
        if command == 10300 && expected == 10301 && self.latest_role.is_some() {
            if let Some(pkt) = self.build_synth_10301_packet() {
                return self.accept_synth_packet(pkt);
            }
        }
        if command == 10300
            && expected == 10302
            && self.latest_role.is_some()
            && self.latest_assets.as_ref().and_then(|s| s.data.as_ref()).is_some()
        {
            if let Some(p2) = self.build_synth_10302_packet() {
                return self.accept_synth_packet(p2);
            }
        }
        self.send(command, body).await?;
        self.await_reply(expected, after_sequence).await
    }

    async fn read_wallet(
        &mut self,
        body: &[u8],
        permit: Option<crate::accounts::SendPermit>,
        source: AssetRead,
    ) -> Result<Packet, Failure> {
        let sent = Box::pin(self.send_inner(10300, body, source)).await;
        drop(permit);
        sent?;
        self.await_reply(10302, None).await
    }

    async fn perform_with_account_permit(
        &mut self,
        command: u16,
        body: &[u8],
        expected: u16,
        after_sequence: Option<u64>,
        permit: Option<crate::accounts::SendPermit>,
    ) -> Result<Packet, Failure> {
        let sent = self.send(command, body).await;
        drop(permit);
        sent?;
        self.await_reply(expected, after_sequence).await
    }

    async fn await_reply(
        &mut self,
        expected: u16,
        after_sequence: Option<u64>,
    ) -> Result<Packet, Failure> {
        self.trace.stage(CloseStage::AwaitingReply);
        if let Some(sequence) = after_sequence {
            if let Some(packet) = self
                .cache
                .iter()
                .rev()
                .find(|p| p.sequence > sequence && p.command == expected)
            {
                // 31500 has an owning local native schema in public_profile. Its exact
                // body is validated there; the unrelated bundled codec cannot project it.
                if packet.data.is_none() && expected!=31500 {
                    return Err(Failure::invalid(
                        FaultKind::ExpectedDecode,
                        self.buffer.len(),
                    ));
                }
                return Ok(packet.clone());
            }
        }
        loop {
            let packet = self.read_actor_packet().await?;
            let matches = packet.command == expected;
            self.remember(packet.clone())?;
            if matches {
                // 31500 has an owning local native schema in public_profile. Its exact
                // body is validated there; the unrelated bundled codec cannot project it.
                if packet.data.is_none() && expected!=31500 {
                    return Err(Failure::invalid(
                        FaultKind::ExpectedDecode,
                        self.buffer.len(),
                    ));
                }
                return Ok(packet);
            }
        }
    }
    async fn collect_bag(&mut self, command: u16) -> Result<Vec<Packet>, Failure> {
        self.collect_bag_with_pass(command, None).await
    }

    async fn collect_bag_with_pass(
        &mut self,
        command: u16,
        owned: Option<&battlepass_observation::OwnedPage<'_>>,
    ) -> Result<Vec<Packet>, Failure> {
        self.collect_bag_with_hooks(
            command, owned,
            None,
        ).await
    }

    async fn collect_bag_tracked(
        &mut self,
        command: u16,
        hook: Option<dispatch_actor_read::BagHook>,
    ) -> Result<Vec<Packet>, Failure> {
        self.collect_bag_with_hooks(command, None, hook).await
    }

    async fn collect_recruit_bag(&mut self,
        admission:&crate::login::service::recruit_read_admission::ReadAdmission,
        cancel:&CancellationToken,
        reply:&mut oneshot::Sender<Result<recruit_native_read::RecruitBefore,Error>>)
        ->Result<crate::dispatch_execute::bag::Page,Error> {
        let packets=self.collect_bag_with_read_hooks(10500,None,None,
            Some(RecruitBagRead {admission,cancel,reply})).await
            .map_err(|failure|Error::after(failure.cause,Effect::ReadOnly))?;
        let mut collection=crate::dispatch_execute::bag::PageCollection::new();
        for packet in &packets {collection.push(&self.codec,packet)
            .map_err(|_|Error::after(Cause::InvalidPacket,Effect::ReadOnly))?;}
        collection.finish().map_err(|_|Error::after(Cause::InvalidPacket,Effect::ReadOnly))
    }

    // Keep the shared collector's large future out of ordinary forwarding frames.
    #[inline(never)]
    fn collect_bag_with_hooks<'a>(
        &'a mut self,
        command: u16,
        owned: Option<&'a battlepass_observation::OwnedPage<'a>>,
        hook: Option<dispatch_actor_read::BagHook>,
    ) -> std::pin::Pin<
        Box<impl std::future::Future<Output = Result<Vec<Packet>, Failure>> + Send + 'a>,
    > {
        Box::pin(self.collect_bag_with_read_hooks(command, owned, hook, None))
    }

    async fn collect_bag_with_read_hooks(&mut self,command:u16,
        owned:Option<&battlepass_observation::OwnedPage<'_>>,
        mut hook:Option<dispatch_actor_read::BagHook>,mut recruit:Option<RecruitBagRead<'_>>)
        ->Result<Vec<Packet>,Failure> {
        if hook.is_some() && (command!=10500 || owned.is_some())
            || recruit.is_some() && (command!=10500 || owned.is_some() || hook.is_some()) {
            return Err(Cause::ScopeChanged.into());
        }
        self.trace.stage(CloseStage::Encoding);
        let body=self.codec.encode(command,&json!({}))
            .map_err(|_|Failure::invalid(FaultKind::LocalEncoding,self.buffer.len()))?;
        if let Some(owned)=owned {self.pass_begin_owned_page(owned,command)?;}
        let mut original_end=None;
        if let Some(read)=&mut recruit {
            self.recruit_boundary(read.admission,read.cancel,read.reply.is_closed(),false,true)
                .map_err(Failure::from)?;
            self.recruit_bag_prepare(read.admission)?;
            original_end=Some(read.admission.deadline().map_err(Failure::from)?);
        }
        if let Some(read)=&mut recruit {
            let stop=self.stop.clone();
            let original=read.admission.cancellation().clone();
            let end=original_end.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            tokio::select! {biased;
                _=read.cancel.cancelled()=>return Err(Cause::Cancelled.into()),
                _=original.cancelled()=>return Err(Cause::Cancelled.into()),
                _=stop.cancelled()=>return Err(Cause::Disconnected.into()),
                _=read.reply.closed()=>return Err(Cause::Cancelled.into()),
                result=tokio::time::timeout_at(end,self.send(command,&body))=>match result {
                    Ok(result)=>result?,Err(_)=>return Err(Cause::ScopeChanged.into()),
                },
            }
            self.recruit_check(read.admission,read.cancel,read.reply.is_closed(),false,true)
                .map_err(Failure::from)?;
        } else {self.send(command,&body).await?;}
        if let Some(hook)=&mut hook {self.dispatch_reads.bag_sent(hook)?;}
        let supplement=match command {10500=>Some(10504),10501=>Some(10505),_=>None};
        let mut packets=vec![];
        let mut base_seen=false;
        let mut bytes=0;
        let initial_due=Instant::now()+Duration::from_secs(20);
        let mut due=original_end.map_or(initial_due,|end|end.min(initial_due));
        loop {
            if let Some(read)=&mut recruit {
                self.recruit_check(read.admission,read.cancel,read.reply.is_closed(),false,true)
                    .map_err(Failure::from)?;
            }
            self.trace.stage(if base_seen {CloseStage::BagQuietWindow} else {CloseStage::AwaitingReply});
            let packet=if let Some(read)=&mut recruit {
                let stop=self.stop.clone();
                let original=read.admission.cancellation().clone();
                let input=self.stonedun_reads.input_counter();
                let end=original_end.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
                tokio::select! {biased;
                    _=read.cancel.cancelled()=>return Err(Cause::Cancelled.into()),
                    _=original.cancelled()=>return Err(Cause::Cancelled.into()),
                    _=stop.cancelled()=>return Err(Cause::Disconnected.into()),
                    _=read.reply.closed()=>return Err(Cause::Cancelled.into()),
                    _=tokio::time::sleep_until(end)=>return Err(Cause::ScopeChanged.into()),
                    _=tokio::time::sleep_until(due)=>{
                        if !base_seen {return Err(Cause::Timeout.into());}
                        let cursor=self.sequence;
                        self.recruit_boundary(read.admission,read.cancel,read.reply.is_closed(),false,true)
                            .map_err(Failure::from)?;
                        //Ready frames cannot be silently absent from the original collector page.
                        if self.sequence!=cursor || !self.buffer.is_empty() {
                            return Err(Cause::ScopeChanged.into());
                        }
                        self.recruit_bag_finish(read.admission)?;
                        return Ok(packets);
                    },
                    result=self.read_actor_observed_packet(&input)=>result?,
                }
            } else {
                tokio::select! {biased;
                    _=tokio::time::sleep_until(due),if base_seen=>{
                        if !self.buffer.is_empty() {return Err(Failure::invalid(FaultKind::BagProtocol,self.buffer.len()));}
                        if let Some(hook)=hook.take() {self.dispatch_reads.bag_quiet(&self.codec,hook,
                            std::time::Instant::now(),self.buffer.is_empty(),self.inventory_epoch.load(Ordering::SeqCst))?;}
                        if let Some(owned)=owned {self.pass_finish_owned_page(owned,command,&packets)?;}
                        return Ok(packets);
                    },
                    result=self.read_actor_packet()=>result?,
                }
            };
            let related=packet.command==command || Some(packet.command)==supplement;
            self.remember(packet.clone())?;
            if let Some(read)=&mut recruit {
                self.recruit_check(read.admission,read.cancel,read.reply.is_closed(),false,true)
                    .map_err(Failure::from)?;
            }
            if !related {continue;}
            if packet.data.is_none() || !packet.tail.is_empty() {
                return Err(Failure::invalid(FaultKind::BagProtocol,self.buffer.len()));
            }
            if packet.command==command {
                if base_seen {return Err(Failure::invalid(FaultKind::BagProtocol,self.buffer.len()));}
                base_seen=true;
            } else if !base_seen {return Err(Failure::invalid(FaultKind::BagProtocol,self.buffer.len()));}
            bytes+=packet.body.len();
            if bytes>MAX_CACHE || packets.len()>=1024 {
                return Err(Failure::invalid(FaultKind::BagProtocol,self.buffer.len()));
            }
            if let Some(hook)=&mut hook {self.dispatch_reads.bag_related(hook,&self.codec,&packet)?;}
            packets.push(packet);
            let next=Instant::now()+Duration::from_millis(250);
            due=original_end.map_or(next,|end|end.min(next));
        }
    }


    fn remember(&mut self, packet: Packet) -> Result<(), Failure> {
        let received_at = Instant::now();
        self.remember_received_at(packet, received_at)
    }
    // A complete Packet has just returned from the native reader or decoder.
    // Arena quiet metadata uses this instant, before trace/remember/current cost.
    fn remember_received_at(&mut self, packet: Packet, received_at: Instant) -> Result<(), Failure> {
        self.boss_wallet_push.observe(&self.codec, &packet);
        if let Some(stage)=&self.festivalclaim_stage{stage.actor_observe(&self.codec,&packet).map_err(|_|Failure::from(Cause::ScopeChanged))?;}
        self.diagnostic.advance_equipment_daily_activity();
        self.trace.received(&packet);
        self.last_io = Instant::now();
        let observed_at = std::time::Instant::now();
        self.coins.remember(&self.codec, &packet, observed_at);
        self.diamonds.remember(&self.codec, &packet, observed_at);
        #[cfg(test)]
        if packet.command == 10302 {
            let snapshot = self.diamonds.snapshot();
            if snapshot
                .values()
                .is_some_and(|values| values.full_baseline().sequence() == packet.sequence)
            {
                self.diamond_full = Some(snapshot);
            }
        }
        self.donation.remember(&self.codec, &packet, observed_at);
        #[cfg(test)]
        self.equipment.remember(&self.codec, &packet, observed_at);
        self.tower.remember(&self.codec, &packet, observed_at);
        if packet.command == 10301 {
            self.role_sequence.store(packet.sequence, Ordering::SeqCst);
            self.latest_role = Some(packet.clone());
            self.latest_role_received_at = Some(received_at);
        }
        let asset_data = packet
            .tail
            .is_empty()
            .then_some(packet.data.as_ref())
            .flatten();
        if packet.command == 10302 {
            self.latest_assets = Some(crate::assets::Snapshot::full(
                packet.sequence,
                asset_data.cloned(),
            ));
            self.wallet.full(packet.sequence, asset_data, observed_at);
        }
        if packet.command == 10305 {
            if let Some(assets) = &mut self.latest_assets {
                if let Some(data) = asset_data {
                    let prev_data = assets.data.clone();
                    assets.apply(packet.sequence, Some(data));
                    if assets.data.is_none() {
                        assets.data = prev_data;
                    }
                    if let Some(map) = assets.data.as_mut().and_then(Value::as_object_mut) {
                        if let Some(rows) = data.get("assets").and_then(Value::as_array) {
                            let mut has_gold = false;
                            let mut has_red_gold = false;
                            let mut has_combined = false;
                            for row in rows {
                                match row.get("label").and_then(Value::as_u64) {
                                    Some(3) => has_gold = true,
                                    Some(4) => has_red_gold = true,
                                    Some(15) => has_combined = true,
                                    _ => {}
                                }
                            }
                            if (has_gold || has_red_gold) && !has_combined {
                                if map.contains_key("red_gold_or_gold") {
                                    if let (Some(g), Some(r)) = (
                                        map.get("gold").and_then(Value::as_u64),
                                        map.get("red_gold").and_then(Value::as_u64),
                                    ) {
                                        if let Some(sum) = g.checked_add(r) {
                                            map.insert("red_gold_or_gold".into(), Value::from(sum));
                                        }
                                    }
                                }
                            } else if has_combined && !has_gold && !has_red_gold {
                                if let (Some(total), Some(g), Some(r)) = (
                                    map.get("red_gold_or_gold").and_then(Value::as_u64),
                                    map.get("gold").and_then(Value::as_u64),
                                    map.get("red_gold").and_then(Value::as_u64),
                                ) {
                                    if let Some(current_sum) = g.checked_add(r) {
                                        if total < current_sum {
                                            let delta = current_sum - total;
                                            let red_spent = r.min(delta);
                                            let new_r = r - red_spent;
                                            let new_g = g - (delta - red_spent);
                                            map.insert("red_gold".into(), Value::from(new_r));
                                            map.insert("gold".into(), Value::from(new_g));
                                        } else if total > current_sum {
                                            let new_g = g.saturating_add(total - current_sum);
                                            map.insert("gold".into(), Value::from(new_g));
                                        }
                                    }
                                }
                            } else if has_combined && has_gold && !has_red_gold {
                                if let (Some(total), Some(g)) = (
                                    map.get("red_gold_or_gold").and_then(Value::as_u64),
                                    map.get("gold").and_then(Value::as_u64),
                                ) {
                                    map.insert("red_gold".into(), Value::from(total.saturating_sub(g)));
                                }
                            } else if has_combined && has_red_gold && !has_gold {
                                if let (Some(total), Some(r)) = (
                                    map.get("red_gold_or_gold").and_then(Value::as_u64),
                                    map.get("red_gold").and_then(Value::as_u64),
                                ) {
                                    map.insert("gold".into(), Value::from(total.saturating_sub(r)));
                                }
                            }
                        }
                    }
                } else {
                    assets.sequence = packet.sequence;
                }
            }
            self.wallet.apply(packet.sequence, asset_data, observed_at);
        }
        if packet.command == 16607 && packet.data.as_ref() == Some(&json!({"type":0})) {
            self.activity_epoch.fetch_add(1, Ordering::SeqCst);
        }
        if [10510, 10511, 10512].contains(&packet.command) {
            self.inventory_epoch.fetch_add(1, Ordering::SeqCst);
        }
        {
            let epoch = self.inventory_epoch.load(Ordering::SeqCst);
            #[cfg(test)]
            let _ = self.dispatch_bags.remember(&self.codec, &packet, observed_at, epoch);
            self.dispatch_reads.remember(&packet, observed_at, epoch);
        }
        let time_key = match packet.command {
            1199 => Some("time"),
            10102 => Some("timestamp"),
            _ => None,
        };
        if time_key.is_some() {
            self.clock_sequence.store(packet.sequence, Ordering::SeqCst);
            self.native_clock = Some(NativeClock::from_packet(&self.codec, &packet));
        }
        if let Some(time) = time_key.and_then(|key| packet.data.as_ref()?.get(key)?.as_u64()) {
            if time > 0 && time <= u32::MAX as u64 {
                self.time_diff = time as i64 - epoch();
                self.server_clock = Some((time as u32, Instant::now()));
            }
        }
        self.stonedun_reads.remember(
            &self.codec, &packet, observed_at,
            self.activity_epoch.load(Ordering::SeqCst),
            self.inventory_epoch.load(Ordering::SeqCst),
            self.native_clock.as_ref(),
        );
        // Every actual frame advances read custody, including frames during a draw.
        self.recruit_reads.remember(
            &self.codec, &packet, observed_at, Instant::now(), self.native_clock.as_ref(),
        );
        if self.recruit_cleanup.is_some() {
            if let Some(cleanup)=&mut self.recruit_cleanup {
                cleanup.remember(&self.codec,&packet,Instant::now(),observed_at,&self.recruit_reads);
            }
        } else if let Some(action)=&mut self.recruit_action {
            action.remember(&self.codec,&packet,Instant::now(),observed_at);
        }
        if packet.command == 10310 {
            if let Some(arena)=&mut self.arena235 {arena.remember(&self.codec,&packet,received_at);}
        if let Some(guild)=&mut self.guildboss {guild.remember(&self.codec,&packet);}
        if let Some(gift)=&mut self.usegift {gift.remember(&self.codec,&packet);}
        if let Some(helper)=&mut self.helper {helper.remember(&self.codec,&packet);}
        if let Some(heaven)=&mut self.heaven {heaven.remember(&self.codec,&packet);}
        if let Some(bossrealm)=&mut self.bossrealm {bossrealm.remember(&self.codec,&packet,received_at);}
        if let Some(guildsecret)=&mut self.guildsecret {guildsecret.remember(&self.codec,&packet,received_at);}
        if let Some(labyrinth)=&mut self.labyrinth {labyrinth.remember(&self.codec,&packet,received_at);}
        if let Some(endless2)=&mut self.endless2 {endless2.remember(&self.codec,&packet);}
        if let Some(guildbox)=&mut self.guildbox {guildbox.remember(&self.codec,&packet);}
        if let Some(element)=&mut self.element {element.remember(&self.codec,&packet);}
        if let Some(sweep)=&mut self.story_sweep {sweep.remember(&self.codec,&packet);}
        if let Some(pyramid)=&mut self.pyramid {pyramid.remember(&self.codec,&packet);}
        if let Some(blackshop)=&mut self.blackshop {blackshop.remember(&self.codec,&packet,received_at);}
        if let Some(shop_purchase)=&mut self.shop_purchase {shop_purchase.remember(&self.codec,&packet,received_at);}
        if let Some(home)=&mut self.guild_modes {home.remember(&self.codec,&packet,received_at);}
        if let Some(home)=&mut self.home_progression {home.remember(&self.codec,&packet,received_at);}
        if let Some(interstellar)=&mut self.interstellar {interstellar.remember(&self.codec,&packet,received_at);}
        if let Some(crossarena)=&mut self.crossarena {crossarena.remember(&self.codec,&packet,received_at);}
        if let Some(crossladder)=&mut self.crossladder {crossladder.remember(&self.codec,&packet,received_at);}
        if let Some(elitematch)=&mut self.elitematch {elitematch.remember(&self.codec,&packet,received_at);}
        if let Some(stargod_draw)=&mut self.stargod_draw {stargod_draw.remember(&self.codec,&packet,received_at);}
        if let Some(tutorial)=&mut self.trial_training{tutorial.remember(&self.codec,&packet,received_at);}
        if let Some(duel)=&mut self.practise_primus{duel.remember(&self.codec,&packet,received_at);}
        if let Some(duel)=&mut self.additional_play{duel.remember(&self.codec,&packet,received_at);}
        if let Some(duel)=&mut self.gemrealm{duel.remember(&self.codec,&packet,received_at);}
        if let Some(tutorial)=&mut self.arena_team{tutorial.remember(&self.codec,&packet,received_at);}
            self.pass_read.refuse(Cause::Disconnected);
            self.pass_receipt_remember(&packet, observed_at);
            return Err(Failure::server_closed());
        }
        self.pass_remember(&packet, observed_at);
        if let Some(arena)=&mut self.arena235 {arena.remember(&self.codec,&packet,received_at);}
        if let Some(guild)=&mut self.guildboss {guild.remember(&self.codec,&packet);}
        if let Some(gift)=&mut self.usegift {gift.remember(&self.codec,&packet);}
        if let Some(helper)=&mut self.helper {helper.remember(&self.codec,&packet);}
        if let Some(heaven)=&mut self.heaven {heaven.remember(&self.codec,&packet);}
        if let Some(bossrealm)=&mut self.bossrealm {bossrealm.remember(&self.codec,&packet,received_at);}
        if let Some(guildsecret)=&mut self.guildsecret {guildsecret.remember(&self.codec,&packet,received_at);}
        if let Some(labyrinth)=&mut self.labyrinth {labyrinth.remember(&self.codec,&packet,received_at);}
        if let Some(endless2)=&mut self.endless2 {endless2.remember(&self.codec,&packet);}
        if let Some(guildbox)=&mut self.guildbox {guildbox.remember(&self.codec,&packet);}
        if let Some(element)=&mut self.element {element.remember(&self.codec,&packet);}
        if let Some(sweep)=&mut self.story_sweep {sweep.remember(&self.codec,&packet);}
        if let Some(pyramid)=&mut self.pyramid {pyramid.remember(&self.codec,&packet);}
        if let Some(blackshop)=&mut self.blackshop {blackshop.remember(&self.codec,&packet,received_at);}
        if let Some(shop_purchase)=&mut self.shop_purchase {shop_purchase.remember(&self.codec,&packet,received_at);}
        if let Some(home)=&mut self.guild_modes {home.remember(&self.codec,&packet,received_at);}
        if let Some(home)=&mut self.home_progression {home.remember(&self.codec,&packet,received_at);}
        if let Some(interstellar)=&mut self.interstellar {interstellar.remember(&self.codec,&packet,received_at);}
        if let Some(crossarena)=&mut self.crossarena {crossarena.remember(&self.codec,&packet,received_at);}
        if let Some(crossladder)=&mut self.crossladder {crossladder.remember(&self.codec,&packet,received_at);}
        if let Some(elitematch)=&mut self.elitematch {elitematch.remember(&self.codec,&packet,received_at);}
        if let Some(stargod_draw)=&mut self.stargod_draw {stargod_draw.remember(&self.codec,&packet,received_at);}
        if let Some(tutorial)=&mut self.trial_training{tutorial.remember(&self.codec,&packet,received_at);}
        if let Some(duel)=&mut self.practise_primus{duel.remember(&self.codec,&packet,received_at);}
        if let Some(duel)=&mut self.additional_play{duel.remember(&self.codec,&packet,received_at);}
        if let Some(duel)=&mut self.gemrealm{duel.remember(&self.codec,&packet,received_at);}
        if let Some(tutorial)=&mut self.arena_team{tutorial.remember(&self.codec,&packet,received_at);}
        self.pass_receipt_remember(&packet, observed_at);
        self.stonedun_remember(&packet);
        self.cache_bytes += packet.body.len();
        self.cache.push_back(packet);
        while self.cache.len() > 128 || self.cache_bytes > MAX_CACHE {
            if let Some(packet) = self.cache.pop_front() {
                self.cache_bytes -= packet.body.len();
            }
        }
        Ok(())
    }
}

fn epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod guildwar_box;

#[cfg(all(test, debug_assertions))]
#[path = "transport/clock_control_tests.rs"]
mod clock_control_tests;

#[cfg(test)]
#[path = "transport/native_clock_tests.rs"]
mod native_clock_tests;

#[cfg(test)]
#[path = "transport/coin_observation_tests.rs"]
mod coin_observation_tests;

#[cfg(test)]
#[path = "transport/donation_observation_tests.rs"]
mod donation_observation_tests;

#[cfg(test)]
#[path = "transport/donation_send_tests.rs"]
mod donation_send_tests;

#[cfg(all(test, windows))]
#[path = "transport/donation_engine_tests.rs"]
mod donation_engine_tests;

#[cfg(test)]
#[path = "transport/close_diagnostic_tests.rs"]
mod close_diagnostic_tests;

#[cfg(test)]
#[path = "transport/session_actor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "diamond_observation_tests.rs"]
mod diamond_observation_tests;

#[cfg(test)]
#[path = "transport/tower_actor_tests.rs"]
mod tower_actor_tests;

#[cfg(test)]
#[path = "transport/tower_first_buy_tests.rs"]
pub(crate) mod tower_first_buy_tests;

#[path = "transport_tower_sweep.rs"]
mod tower_sweep;
#[cfg(test)]
pub(crate) use tower_sweep::tests as tower_sweep_tests;
pub(crate) use tower_sweep::{TowerReadSet, TowerSweepReceipt};

#[cfg(test)]
#[path = "tower_reservation04_testing.rs"]
#[rustfmt::skip]
pub(crate) mod reservation04_testing;

#[path = "transport/hotel_date.rs"]
pub(crate) mod hotel_date;

#[cfg(test)]
#[path = "transport/equipment_actor_observation.rs"]
#[rustfmt::skip]
mod equipment_actor_observation;

#[cfg(test)]
pub(crate) use equipment_actor_observation::EquipmentObservation;

#[cfg(test)]
#[path = "transport/wallet_packet_time_tests.rs"]
#[rustfmt::skip]
mod wallet_packet_time_tests;
#[cfg(all(test, windows))]
#[path = "transport/caretaker32_native_tests.rs"]
mod caretaker32_native_tests;
#[cfg(all(test, windows))]
#[path = "transport/caretaker32_stage_tests.rs"]
mod caretaker32_stage_tests;
#[path = "transport/dispatch_claim.rs"]
pub(crate) mod dispatch_claim;
#[path = "transport/account_stage.rs"]
mod account_stage;

#[path = "transport/dispatch_bag_native.rs"]
pub(crate) mod dispatch_bag_native;

#[path = "transport/dispatch_actor_read.rs"]
pub(crate) mod dispatch_actor_read;

pub(crate) mod quickbattle;

#[cfg(test)]
mod packet_future_layout_tests {
    use super::*;

    fn future_size<F, Fut>(_: F) -> usize
    where
        F: FnOnce(
            &'static mut TcpStream,
            &'static mut Vec<u8>,
            &'static Codec,
            &'static mut u64,
        ) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    #[test]
    fn packet_read_future_does_not_embed_receive_slab() {
        let bytes = future_size(read_packet);
        eprintln!("PACKET_READ_FUTURE_BYTES={bytes}");
        assert!(
            bytes < 16 * 1024,
            "packet read future embeds a receive-sized slab: {bytes} bytes",
        );
    }
}

#[path="transport/daily_initial_read.rs"]
mod daily_initial;

pub(crate) use battlepass_executor::{DailyBattlepassFactsV8,DailyBattlepassRunV8};

#[cfg(all(test,windows))]
#[path="transport/helper_current_sql_fixture.rs"]
pub(crate) mod helper_current_sql_fixture;

#[path="transport/guildsecret_native.rs"]
pub(crate) mod guildsecret_native;

#[path="transport/crossarena_native.rs"]pub(crate) mod crossarena_native;
#[path="transport/labyrinth_native.rs"]pub(crate) mod labyrinth_native;
#[path="transport/crossladder_native.rs"]pub(crate) mod crossladder_native;

#[path="transport/trial_training_native.rs"]pub(crate) mod trial_training_native;

#[path="transport/stargod_draw_native.rs"]pub(crate) mod stargod_draw_native;
#[path="transport/shop_purchase_native.rs"]pub(crate) mod shop_purchase_native;

#[path="transport/arena_team_native.rs"]pub(crate) mod arena_team_native;
#[path="transport/practise_primus_native.rs"]pub(crate) mod practise_primus_native;

#[path="transport/gemrealm_native.rs"]pub(crate) mod gemrealm_native;
#[path="transport/elitematch_native.rs"]pub(crate) mod elitematch_native;

#[path="transport/home_progression_native.rs"]pub(crate) mod home_progression_native;
#[path="transport/additional_play_native.rs"]pub(crate) mod additional_play_native;

#[path="transport/guild_modes_native.rs"]pub(crate) mod guild_modes_native;
#[path="transport/actchain_scope.rs"]pub(crate) mod actchain_scope;
#[path="transport/complete_four_scope.rs"]mod complete_four_scope;

#[cfg(test)]
#[path="transport/actor_heap_startup_tests.rs"]
mod actor_heap_startup_tests;

#[path="transport/shop_read_boundary.rs"]
mod shop_read_boundary;
