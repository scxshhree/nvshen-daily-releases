//! Fixed first purchase; live receipts are constructed only by the socket actor.
use super::super::ProposedOutcome;
use super::*;
use crate::{
    assets::{
        diamond_history::{DiamondProof, DiamondTracker},
        WalletTracker,
    },
    economic_callers::TowerFundingAdmission,
    run_scope::{Constraints, RunScope, SendGuard},
    transport::{Cause, Error, Outcome, Session, TowerObservation},
};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tokio_util::sync::CancellationToken;

fn refused() -> Error {
    Error {
        cause: Cause::ScopeChanged,
        outcome: Outcome::NotSent,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredFrame {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
}

impl StoredFrame {
    fn packet(&self, codec: &Codec, sequence: u64) -> Result<Packet, NativeError> {
        if self.body.len() > FACT_BYTES || self.sequence == 0 {
            return Err(NativeError::Facts);
        }
        let data = if self.command == 0 {
            if !self.body.is_empty() {
                return Err(NativeError::Facts);
            }
            None
        } else {
            let decoded = codec
                .decode(self.command, &self.body)
                .map_err(|_| NativeError::Facts)?;
            if !decoded.tail.is_empty() {
                return Err(NativeError::Facts);
            }
            Some(decoded.data)
        };
        Ok(Packet {
            sequence,
            command: self.command,
            body: self.body.clone().into(),
            data,
            tail: vec![].into(),
        })
    }
    fn captured(packet: &Packet) -> Self {
        Self {
            sequence: packet.sequence,
            command: packet.command,
            body: packet.body.to_vec(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredBuy {
    rid: u32,
    server: String,
    name: String,
    day: i64,
    time: i64,
    contract: String,
    settings: Option<String>,
    policy: String,
    options: Value,
    before_cursor: u64,
    seed: Vec<StoredFrame>,
}

impl StoredBuy {
    pub(crate) fn pre_purchase_packets(&self)->Result<Vec<Packet>,crate::economic::Error>{
        use crate::economic::Error as E;
        self.validate()?;
        let codec=Codec::bundled().map_err(|_|E::Proof)?;
        [10301,10400,10302,1199].into_iter().map(|command|{
            let frame=self.seed.iter().rev().find(|v|v.command==command).ok_or(E::Proof)?;
            frame.packet(codec,frame.sequence).map_err(|_|E::Proof)
        }).collect()
    }
    pub(crate) fn day(&self) -> i64 {
        self.day
    }
    pub(crate) fn time(&self) -> i64 {
        self.time
    }
    pub(crate) fn policy(&self) -> &str {
        &self.policy
    }
    pub(crate) fn digest(&self) -> Result<String, crate::economic::Error> {
        Ok(digest(
            &serde_json::to_vec(self).map_err(|_| crate::economic::Error::Invalid)?,
        ))
    }
    pub(crate) fn role(&self) -> Role {
        Role {
            rid: self.rid,
            server_id: self.server.clone(),
            name: self.name.clone(),
            level: 0,
        }
    }
    fn replay(&self, codec: &Codec) -> Result<(Replay, OriginalBuy), NativeError> {
        if self.seed.len() < 6
            || self.seed.len() > 134
            || self
                .seed
                .windows(2)
                .any(|pair| pair[0].sequence >= pair[1].sequence)
            || self
                .seed
                .last()
                .is_none_or(|frame| frame.sequence != self.before_cursor)
            || self.policy.len() != 64
            || !self.policy.bytes().all(|byte| byte.is_ascii_hexdigit())
            || self.settings.as_ref().is_some_and(|value| {
                value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(NativeError::Facts);
        }
        let rules = TowerRules::bundled()?;
        if rules.revision() != self.contract {
            return Err(NativeError::Facts);
        }
        let options = TowerOptions::parse(Some(&self.options))?;
        let mut replay = Replay::new();
        for frame in &self.seed {
            replay.push(codec, frame)?;
        }
        let original = replay.tower.snapshot().inspection(
            codec,
            &self.role(),
            self.day,
            &replay.wallet.snapshot(),
        )?;
        if original.inspection.server_time != self.time {
            return Err(NativeError::Facts);
        }
        let NativeNext::BuyFirst(planned) = original.plan(rules, options)? else {
            return Err(NativeError::Facts);
        };
        Ok((replay, planned))
    }
    pub(crate) fn validate(&self) -> Result<u32, crate::economic::Error> {
        let codec = Codec::bundled().map_err(|_| crate::economic::Error::Invalid)?;
        let (_, planned) = self
            .replay(codec)
            .map_err(|_| crate::economic::Error::Proof)?;
        planned
            .original
            .inspection
            .gold
            .checked_add(planned.original.inspection.red_gold)
            .ok_or(crate::economic::Error::Invalid)
    }
}

/// A separate login may prove an already purchased first attempt. It cannot
/// reconstruct a lost acknowledgement or authorize another purchase.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObservedFirstBuy {
    quote_hash:String,
    after:Vec<StoredFrame>,
}
impl ObservedFirstBuy {
    pub(crate) fn capture(quote:&StoredBuy, observation:&TowerObservation)->Result<Self,crate::economic::Error>{
        use crate::economic::Error as E;
        let codec=Codec::bundled().map_err(|_|E::Proof)?;
        observation.inspection(codec,&quote.role(),quote.day()).map_err(|_|E::Proof)?;
        let s=&observation.tower().slots;
        let after=[&s.role,&s.quota,&s.daily,&s.combat,&s.wallet,&s.clock].into_iter()
            .map(|slot|slot.as_ref().map(|p|StoredFrame::captured(&p.packet)).ok_or(E::Proof))
            .collect::<Result<Vec<_>,_>>()?;
        let proof=Self{quote_hash:quote.digest()?,after};
        proof.validate(quote)?;
        Ok(proof)
    }
    pub(crate) fn validate(&self,quote:&StoredBuy)->Result<(),crate::economic::Error>{
        use crate::economic::Error as E;
        let codec=Codec::bundled().map_err(|_|E::Proof)?;
        if self.quote_hash!=quote.digest()? || self.after.iter().map(|p|p.command).ne([10301,11320,10400,20030,10302,1199])
            || self.after.windows(2).any(|p|p[0].sequence>=p[1].sequence) {return Err(E::Proof);}
        let (_,original)=quote.replay(codec).map_err(|_|E::Proof)?;
        let before=&original.original.inspection;
        let mut replay=Replay::new();
        for frame in &self.after {replay.push(codec,frame).map_err(|_|E::Proof)?;}
        let current=replay.tower.snapshot().inspection(codec,&quote.role(),quote.day(),&replay.wallet.snapshot())
            .map_err(|_|E::Proof)?;
        let after=current.inspection();
        if before.quota.count!=0 || before.quota.buy_count!=0 || !before.quota.same_protected(&after.quota)
            || after.quota.count!=1 || after.quota.buy_count!=1 || !after.combat.idle
            || !before.daily.same_state(&after.daily) || before.daily.pending_value()!=Some(2)
            || before.gold.checked_sub(20)!=Some(after.gold) || before.red_gold!=after.red_gold
            || after.server_time<=before.server_time || after.server_time-before.server_time>3600 {
            return Err(E::Proof);
        }
        Ok(())
    }
}

// Stored raw frames are replayed only to validate persisted semantics, never to
// create a live actor receipt. Sequence rank preserves their original order.
struct Replay {
    tower: TowerTracker,
    diamonds: DiamondTracker,
    wallet: WalletTracker,
    sequence: u64,
}
impl Replay {
    fn new() -> Self {
        let nonce = SessionNonce::generate();
        Self {
            tower: TowerTracker::new(nonce),
            diamonds: DiamondTracker::new(nonce),
            wallet: WalletTracker::new(nonce),
            sequence: 0,
        }
    }
    fn push(&mut self, codec: &Codec, frame: &StoredFrame) -> Result<Packet, NativeError> {
        self.sequence = self.sequence.checked_add(1).ok_or(NativeError::Facts)?;
        let packet = frame.packet(codec, self.sequence)?;
        let at = Instant::now();
        self.tower.remember(codec, &packet, at);
        self.diamonds.remember(codec, &packet, at);
        match packet.command {
            10302 => self.wallet.full(packet.sequence, packet.data.as_ref(), at),
            10305 => self.wallet.apply(packet.sequence, packet.data.as_ref(), at),
            _ => {}
        }
        Ok(packet)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredTerminal {
    handoff_cursor: u64,
    after_cursor: u64,
    ack: StoredFrame,
    events: Vec<StoredFrame>,
}
impl StoredTerminal {
    pub(crate) fn validate(&self, buy: &StoredBuy) -> Result<bool, crate::economic::Error> {
        self.checked(buy).map_err(|_| crate::economic::Error::Proof)
    }
    fn checked(&self, buy: &StoredBuy) -> Result<bool, NativeError> {
        if self.events.is_empty()
            || self.events.len() > 128
            || self.handoff_cursor < buy.before_cursor
            || self.handoff_cursor >= self.ack.sequence
            || self.ack.sequence >= self.after_cursor
            || self.ack.command != 11321
            || self
                .events
                .last()
                .is_none_or(|frame| frame.sequence != self.after_cursor)
            || self.events.iter().enumerate().any(|(index, frame)| {
                buy.before_cursor.checked_add(index as u64 + 1) != Some(frame.sequence)
            })
        {
            return Err(NativeError::Window);
        }
        let codec = Codec::bundled().map_err(|_| NativeError::Facts)?;
        let (mut replay, planned) = buy.replay(codec)?;
        let before = replay.tower.snapshot();
        let before_wallet = replay.wallet.snapshot();
        let before_diamonds = replay.diamonds.snapshot();
        let mut handoff = (self.handoff_cursor == buy.before_cursor)
            .then(|| (before.clone(), before_wallet.clone()));
        let mut ack = None;
        for frame in &self.events {
            let packet = replay.push(codec, frame)?;
            if frame.sequence == self.handoff_cursor {
                handoff = Some((replay.tower.snapshot(), replay.wallet.snapshot()));
            }
            if frame.sequence == self.ack.sequence {
                if frame != &self.ack {
                    return Err(NativeError::Window);
                }
                ack = Some(packet);
            }
        }
        let ack = ack.ok_or(NativeError::Window)?;
        let (handoff, handoff_wallet) = handoff.ok_or(NativeError::Window)?;
        let request = planned.request_preview(codec)?;
        let after_wallet = replay.wallet.snapshot();
        let window = replay.tower.snapshot().first_buy_window(
            codec,
            &planned,
            WindowInputs {
                before: &before,
                handoff: &handoff,
                before_wallet: &before_wallet,
                handoff_wallet: &handoff_wallet,
                after_wallet: &after_wallet,
                request: &request,
                ack: &ack,
            },
        )?;
        let positive = matches!(
            window.proposal.outcome,
            ProposedOutcome::FirstPurchaseObserved
        );
        let diamonds = replay.diamonds.snapshot();
        if positive {
            DiamondProof::first_tower_buy(&before_diamonds, ack.sequence, &diamonds)
        } else {
            DiamondProof::rejected_tower_buy(&before_diamonds, ack.sequence, &diamonds)
        }
        .map_err(|_| NativeError::Wallet)?;
        Ok(positive)
    }
}

pub(crate) struct TowerFirstBuy {
    admission: Arc<Mutex<TowerFundingAdmission>>,
    predicate: Arc<Predicate>,
    scope: RunScope,
    reserved_clock: Option<crate::run_scope::NativeTime>,
}
struct Predicate {
    before: TowerObservation,
    planned: OriginalBuy,
    stored: StoredBuy,
    admission: Arc<Mutex<TowerFundingAdmission>>,
}

impl TowerFirstBuy {
    pub(crate) fn capture(
        codec: &Codec,
        session: &Session,
        before: TowerObservation,
        role: &Role,
        scope: RunScope,
        admission: TowerFundingAdmission,
    ) -> Result<Self, crate::economic::Error> {
        use crate::economic::Error as E;
        admission.recheck().map_err(|_| E::Changed)?;
        if role.rid != admission.role().rid
            || role.server_id != admission.role().server_id
            || role.name != admission.role().name
            || before.wallet().session_nonce() != session.scope_nonce()
        {
            return Err(E::Changed);
        }
        let started = scope
            .selected_start(session, role)
            .map_err(|_| E::Changed)?;
        let day = crate::spending::server_day(started).map_err(|_| E::Changed)?;
        let original = before.inspection(codec, role, day).map_err(|_| E::Proof)?;
        let NativeNext::BuyFirst(planned) = original
            .plan(
                TowerRules::bundled().map_err(|_| E::Invalid)?,
                admission.options().clone(),
            )
            .map_err(|_| E::Proof)?
        else {
            return Err(E::Invalid);
        };
        let snapshot = before.tower();
        let mut seed: Vec<_> = [
            &snapshot.slots.role,
            &snapshot.slots.quota,
            &snapshot.slots.daily,
            &snapshot.slots.combat,
            &snapshot.slots.wallet,
            &snapshot.slots.clock,
        ]
        .into_iter()
        .map(|slot| StoredFrame::captured(&slot.as_ref().expect("validated native slot").packet))
        .collect();
        for event in snapshot
            .history
            .iter()
            .filter(|event| event.sequence > planned.original.inspection.clock.sequence)
        {
            if event.invalidation.is_some() {
                return Err(E::Proof);
            }
            seed.push(event.retained.as_ref().map_or(
                StoredFrame {
                    sequence: event.sequence,
                    command: 0,
                    body: vec![],
                },
                |retained| StoredFrame::captured(&retained.packet),
            ));
        }
        seed.sort_by_key(|frame| frame.sequence);
        seed.dedup_by_key(|frame| frame.sequence);
        let stored = StoredBuy {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            day,
            time: planned.original.inspection.server_time,
            contract: planned.planned.action.revision.clone(),
            settings: admission.revision().map(str::to_owned),
            policy: admission.policy_hash().into(),
            options: admission.options().saved_values(),
            before_cursor: before.cursor(),
            seed,
        };
        stored.validate()?;
        let admission = Arc::new(Mutex::new(admission));
        Ok(Self {
            admission: Arc::clone(&admission),
            scope,
            reserved_clock: None,
            predicate: Arc::new(Predicate {
                before,
                planned,
                stored,
                admission,
            }),
        })
    }
    pub(crate) fn stored(&self) -> &StoredBuy {
        &self.predicate.stored
    }
    pub(crate) fn bind_reserved_clock(
        mut self,
        clock: &crate::run_scope::NativeTime,
    ) -> Result<Self, crate::economic::Error> {
        if self.reserved_clock.is_some() {
            return Err(crate::economic::Error::Changed);
        }
        self.reserved_clock = Some(clock.clone());
        Ok(self)
    }
    pub(crate) fn before(&self) -> &TowerObservation {
        &self.predicate.before
    }
    pub(crate) async fn publication<'a>(
        &self,
        session: &'a Session,
        clock: &'a crate::run_scope::NativeTime,
        cancel: &'a CancellationToken,
    ) -> Result<super::sweep::TowerPublication<'a>, crate::economic::Error> {
        self.recheck()?;
        let run = self.admission()?.run().stamp();
        super::sweep::TowerPublication::prepare(
            &self.scope,
            run,
            self.stored().digest()?,
            session,
            clock,
            cancel,
        )
        .await
    }
    pub(crate) fn admission(
        &self,
    ) -> Result<MutexGuard<'_, TowerFundingAdmission>, crate::economic::Error> {
        self.admission
            .lock()
            .map_err(|_| crate::economic::Error::Changed)
    }
    pub(crate) fn recheck(&self) -> Result<(), crate::economic::Error> {
        self.admission()?
            .recheck()
            .map_err(|_| crate::economic::Error::Changed)
    }
    pub(crate) async fn prepare(
        &self,
        session: &Session,
        cancel: &CancellationToken,
    ) -> Result<FirstBuyGuard, Error> {
        self.recheck().map_err(|_| refused())?;
        session
            .prepare_first_tower_buy(
                FirstBuyPreparation {
                    scope: self.scope.clone(),
                    predicate: Arc::clone(&self.predicate),
                    constraints: Constraints::role_day(),
                    reserved_clock: self.reserved_clock.clone(),
                },
                cancel,
            )
            .await
    }
}

impl Predicate {
    fn check(&self, codec: &Codec, current: &TowerObservation) -> Result<(), Cause> {
        if !current.same_actor(&self.before) {
            return Err(Cause::ScopeChanged);
        }
        self.before
            .tower()
            .check_coherence(codec, &self.planned.original)
            .map_err(|_| Cause::ScopeChanged)?;
        let original = &self.planned.original.inspection;
        let observed = current
            .inspection(codec, &self.stored.role(), self.stored.day)
            .map_err(|_| Cause::ScopeChanged)?;
        let observed = &observed.inspection;
        if !original.same_origin(observed)
            || !original.quota.same_state(&observed.quota)
            || !original.daily.same_state(&observed.daily)
            || !observed.combat.idle
            || original.gold != observed.gold
            || original.red_gold != observed.red_gold
        {
            return Err(Cause::ScopeChanged);
        }
        for event in current
            .tower()
            .history_since(self.before.tower())
            .map_err(|_| Cause::ScopeChanged)?
        {
            unchanged_event(codec, &event, original).map_err(|_| Cause::ScopeChanged)?;
        }
        Ok(())
    }
}

pub(crate) struct FirstBuyPreparation {
    scope: RunScope,
    constraints: Constraints,
    predicate: Arc<Predicate>,
    reserved_clock: Option<crate::run_scope::NativeTime>,
}
impl FirstBuyPreparation {
    pub(crate) fn reserved_clock(&self) -> Option<&crate::run_scope::NativeTime> {
        self.reserved_clock.as_ref()
    }
    pub(crate) fn reserved_time(&self) -> (i64, i64) {
        (self.predicate.stored.day, self.predicate.stored.time)
    }
    pub(crate) fn check_reserved_observation(
        &self,
        codec: &Codec,
        current: &TowerObservation,
    ) -> Result<(), Cause> {
        self.predicate.check(codec, current)
    }
    pub(crate) fn keep_reserved_clock(
        &mut self,
        clock: crate::run_scope::NativeTime,
    ) -> Result<(), Cause> {
        let original = self.reserved_clock.as_ref().ok_or(Cause::ScopeChanged)?;
        self.reserved_clock = Some(clock.continue_from(original)?);
        Ok(())
    }
    pub(crate) fn recheck_admission(&self) -> Result<(), Cause> {
        self.predicate
            .admission
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .recheck()
            .map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn scope(&self) -> &RunScope {
        &self.scope
    }
    pub(crate) fn constraints(&self) -> &Constraints {
        &self.constraints
    }
    pub(crate) fn finish(
        self,
        codec: &Codec,
        native: SendGuard,
        paired: &TowerObservation,
    ) -> Result<FirstBuyGuard, Cause> {
        self.predicate.check(codec, paired)?;
        if native.service_day() != self.predicate.stored.day
            || native.server_time() < self.predicate.stored.time
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(FirstBuyGuard {
            native,
            predicate: self.predicate,
            wire: Arc::new(OnceLock::new()),
            reserved_clock: self.reserved_clock,
        })
    }
}

#[derive(Clone)]
pub(crate) struct FirstBuyGuard {
    native: SendGuard,
    predicate: Arc<Predicate>,
    wire: Arc<OnceLock<TowerObservation>>,
    reserved_clock: Option<crate::run_scope::NativeTime>,
}
impl FirstBuyGuard {
    pub(crate) fn reserved_clock(&self) -> Option<&crate::run_scope::NativeTime> {
        self.reserved_clock.as_ref()
    }
    pub(crate) fn is_original(&self, original: &TowerFirstBuy) -> bool {
        Arc::ptr_eq(&self.predicate, &original.predicate)
    }
    pub(crate) fn recheck_admission(&self) -> Result<(), Cause> {
        self.predicate
            .admission
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .recheck()
            .map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn native(&self) -> &SendGuard {
        &self.native
    }
    pub(crate) fn quote_hash(&self) -> Result<String, crate::economic::Error> {
        self.predicate.stored.digest()
    }
    pub(crate) fn check(
        &self,
        codec: &Codec,
        native: &SendGuard,
        paired: &TowerObservation,
    ) -> Result<(), Cause> {
        if self.wire.get().is_some()
            || native.service_day() != self.predicate.stored.day
            || native.server_time() < self.predicate.stored.time
        {
            return Err(Cause::ScopeChanged);
        }
        self.predicate.check(codec, paired)
    }
    pub(crate) fn record_wire(
        &self,
        paired: TowerObservation,
        native: &SendGuard,
    ) -> Result<(), Cause> {
        let original = self.native.wire_assets().ok_or(Cause::ScopeChanged)?;
        let checked = native.wire_assets().ok_or(Cause::ScopeChanged)?;
        if !std::ptr::eq(original, checked)
            || checked.sequence() != paired.cursor()
            || !paired.same_actor(&self.predicate.before)
        {
            return Err(Cause::ScopeChanged);
        }
        self.wire.set(paired).map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn post(
        &self,
        codec: &Codec,
        ack: &Packet,
        after: &TowerObservation,
    ) -> Result<StoredTerminal, crate::economic::Error> {
        use crate::economic::Error as E;
        let wire = self.wire.get().ok_or(E::Proof)?;
        let before = &self.predicate.before;
        if !before.same_actor(wire) || !before.same_actor(after) {
            return Err(E::Proof);
        }
        let request = self
            .predicate
            .planned
            .request_preview(codec)
            .map_err(|_| E::Proof)?;
        let window = after
            .tower()
            .first_buy_window(
                codec,
                &self.predicate.planned,
                WindowInputs {
                    before: before.tower(),
                    handoff: wire.tower(),
                    before_wallet: before.wallet(),
                    handoff_wallet: wire.wallet(),
                    after_wallet: after.wallet(),
                    request: &request,
                    ack,
                },
            )
            .map_err(|_| E::Proof)?;
        let positive = matches!(
            window.proposal.outcome,
            ProposedOutcome::FirstPurchaseObserved
        );
        if positive {
            DiamondProof::first_tower_buy(before.diamonds(), ack.sequence, after.diamonds())
        } else {
            DiamondProof::rejected_tower_buy(before.diamonds(), ack.sequence, after.diamonds())
        }
        .map_err(|_| E::Proof)?;
        let events = after
            .tower()
            .history_since(before.tower())
            .map_err(|_| E::Proof)?;
        let terminal = StoredTerminal {
            handoff_cursor: wire.cursor(),
            after_cursor: after.cursor(),
            ack: StoredFrame::captured(ack),
            events: events
                .iter()
                .map(|event| {
                    event.retained.as_ref().map_or(
                        StoredFrame {
                            sequence: event.sequence,
                            command: 0,
                            body: vec![],
                        },
                        |retained| StoredFrame::captured(&retained.packet),
                    )
                })
                .collect(),
        };
        if terminal.validate(&self.predicate.stored)? != positive {
            return Err(E::Proof);
        }
        Ok(terminal)
    }
}
