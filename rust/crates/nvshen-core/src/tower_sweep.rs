//! Fixed11324 capability; only the socket actor can create a live receipt.
use super::super::ProposedOutcome;
use super::*;
use crate::{
    assets::{
        diamond_history::{DiamondProof, DiamondProofKind, DiamondTracker},
        WalletTracker,
    },
    economic_callers::TowerRunAdmission,
    run_scope::{Constraints, NativeTime, RunScope, SendGuard},
    transport::{Cause, Error, Outcome, Session, TowerObservation},
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use tokio_util::sync::CancellationToken;

fn refused() -> Error {
    Error {
        cause: Cause::ScopeChanged,
        outcome: Outcome::NotSent,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SweepFrame {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
}
impl SweepFrame {
    fn captured(packet: &Packet) -> Self {
        Self {
            sequence: packet.sequence,
            command: packet.command,
            body: packet.body.to_vec(),
        }
    }
    fn packet(&self, codec: &Codec, sequence: u64) -> Result<Packet, NativeError> {
        if self.sequence == 0 || self.body.len() > FACT_BYTES {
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
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredSweep {
    rid: u32,
    server: String,
    name: String,
    day: i64,
    time: i64,
    contract: String,
    settings: Option<String>,
    source: String,
    run: String,
    options: Value,
    floor: u32,
    daily_before: u8,
    before_cursor: u64,
    seed: Vec<SweepFrame>,
}
impl StoredSweep {
    pub(crate) fn day(&self) -> i64 {
        self.day
    }
    pub(crate) fn daily_before(&self) -> u8 {
        self.daily_before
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
    fn replay(&self, codec: &Codec) -> Result<(Replay, OriginalSweep), NativeError> {
        let hex =
            |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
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
            || !hex(&self.source)
            || self.settings.as_ref().is_some_and(|value| !hex(value))
            || self.run.len() != 32
            || !self
                .run
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || self.daily_before > 31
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
        if original.inspection.server_time != self.time
            || original.inspection.sweep_cycle(&options)? != self.daily_before
        {
            return Err(NativeError::Facts);
        }
        let NativeNext::Sweep(planned) = original.plan(rules, options)? else {
            return Err(NativeError::Facts);
        };
        if planned.planned.action.floor != self.floor {
            return Err(NativeError::Facts);
        }
        Ok((replay, planned))
    }
    pub(crate) fn validate(&self) -> Result<(), crate::economic::Error> {
        let codec = Codec::bundled().map_err(|_| crate::economic::Error::Invalid)?;
        self.replay(codec)
            .map_err(|_| crate::economic::Error::Proof)?;
        Ok(())
    }
}

// Replay checks persisted semantics; it cannot create any live actor capability.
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
    fn push(&mut self, codec: &Codec, frame: &SweepFrame) -> Result<Packet, NativeError> {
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
pub(crate) struct StoredSweepTerminal {
    handoff_cursor: u64,
    after_cursor: u64,
    ack: SweepFrame,
    events: Vec<SweepFrame>,
}

pub(crate) struct SweepTerminalProof {
    stored: StoredSweepTerminal,
    evidence: Value,
}
impl SweepTerminalProof {
    pub(crate) fn into_parts(self) -> (StoredSweepTerminal, Value) {
        (self.stored, self.evidence)
    }
}
impl StoredSweepTerminal {
    pub(crate) fn validate(&self, quote: &StoredSweep) -> Result<bool, crate::economic::Error> {
        self.checked(quote)
            .map_err(|_| crate::economic::Error::Proof)
    }
    fn checked(&self, quote: &StoredSweep) -> Result<bool, NativeError> {
        if self.events.is_empty()
            || self.events.len() > 128
            || self.handoff_cursor < quote.before_cursor
            || self.handoff_cursor >= self.ack.sequence
            || self.ack.sequence >= self.after_cursor
            || self.ack.command != 11324
            || self
                .events
                .last()
                .is_none_or(|frame| frame.sequence != self.after_cursor)
            || self.events.iter().enumerate().any(|(index, frame)| {
                quote.before_cursor.checked_add(index as u64 + 1) != Some(frame.sequence)
            })
        {
            return Err(NativeError::Window);
        }
        let codec = Codec::bundled().map_err(|_| NativeError::Facts)?;
        let (mut replay, planned) = quote.replay(codec)?;
        let before = replay.tower.snapshot();
        let before_wallet = replay.wallet.snapshot();
        let before_diamonds = replay.diamonds.snapshot();
        let mut handoff = (self.handoff_cursor == quote.before_cursor)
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
        let window = replay.tower.snapshot().sweep_window(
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
        DiamondProof::unchanged_sweep(&before_diamonds, ack.sequence, &replay.diamonds.snapshot())
            .map_err(|_| NativeError::Wallet)?;
        match window.proposal.outcome {
            ProposedOutcome::SweepObserved => Ok(true),
            ProposedOutcome::RejectionObserved => Ok(false),
            _ => Err(NativeError::Window),
        }
    }
}

pub(crate) struct TowerSweep {
    admission: TowerRunAdmission,
    predicate: Arc<Predicate>,
    scope: RunScope,
    reserved_clock: Option<NativeTime>,
}
struct Predicate {
    before: TowerObservation,
    planned: OriginalSweep,
    stored: StoredSweep,
    admission: TowerRunAdmission,
}
impl TowerSweep {
    pub(crate) fn capture(
        codec: &Codec,
        session: &Session,
        before: TowerObservation,
        scope: RunScope,
        admission: TowerRunAdmission,
    ) -> Result<Self, crate::economic::Error> {
        use crate::economic::Error as E;
        admission.recheck().map_err(|_| E::Changed)?;
        let role = admission.role();
        if before.wallet().session_nonce() != session.scope_nonce() {
            return Err(E::Changed);
        }
        let started = scope
            .selected_start(session, role)
            .map_err(|_| E::Changed)?;
        let day = crate::spending::server_day(started).map_err(|_| E::Changed)?;
        let original = before.inspection(codec, role, day).map_err(|_| E::Proof)?;
        let NativeNext::Sweep(planned) = original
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
        .map(|slot| {
            let retained = slot.as_ref().ok_or(E::Proof)?;
            if retained.observed_at() > snapshot.observed_at.ok_or(E::Proof)? {
                return Err(E::Proof);
            }
            Ok(SweepFrame::captured(retained.packet()))
        })
        .collect::<Result<Vec<_>, E>>()?;
        for event in snapshot
            .history
            .iter()
            .filter(|event| event.sequence() > planned.original.inspection.clock.sequence)
        {
            if event.invalidation().is_some() {
                return Err(E::Proof);
            }
            seed.push(event.retained.as_ref().map_or(
                SweepFrame {
                    sequence: event.sequence(),
                    command: 0,
                    body: vec![],
                },
                |retained| SweepFrame::captured(retained.packet()),
            ));
        }
        seed.sort_by_key(|frame| frame.sequence);
        seed.dedup_by_key(|frame| frame.sequence);
        let stored = StoredSweep {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            day,
            time: planned.original.inspection.server_time,
            contract: planned.planned.action.revision.clone(),
            settings: admission.revision().map(str::to_owned),
            source: admission.source_hash().into(),
            run: admission.stamp().simple().to_string(),
            options: admission.options().saved_values(),
            floor: planned.planned.action.floor,
            daily_before: planned.original.inspection
                .sweep_cycle(admission.options()).map_err(|_| E::Proof)?,
            before_cursor: before.cursor(),
            seed,
        };
        stored.validate()?;
        Ok(Self {
            admission: admission.clone(),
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
    pub(crate) fn stored(&self) -> &StoredSweep {
        &self.predicate.stored
    }
    pub(crate) fn bind_reserved_clock(
        mut self,
        clock: &NativeTime,
    ) -> Result<Self, crate::economic::Error> {
        if self.reserved_clock.is_some() {
            return Err(crate::economic::Error::Changed);
        }
        self.reserved_clock = Some(clock.clone());
        Ok(self)
    }
    pub(crate) fn admission(&self) -> &TowerRunAdmission {
        &self.admission
    }
    pub(crate) fn before(&self) -> &TowerObservation {
        &self.predicate.before
    }
    pub(crate) fn recheck(&self) -> Result<(), crate::economic::Error> {
        self.admission
            .recheck()
            .map_err(|_| crate::economic::Error::Changed)
    }
    pub(crate) async fn prepare(
        &self,
        session: &Session,
        cancel: &CancellationToken,
    ) -> Result<SweepGuard, Error> {
        self.recheck().map_err(|_| refused())?;
        session
            .prepare_tower_sweep(
                SweepPreparation {
                    scope: self.scope.clone(),
                    predicate: Arc::clone(&self.predicate),
                    constraints: Constraints::role_day(),
                    reserved_clock: self.reserved_clock.clone(),
                },
                cancel,
            )
            .await
    }
    pub(crate) async fn publication<'a>(
        &self,
        session: &'a Session,
        clock: &'a NativeTime,
        cancel: &'a CancellationToken,
    ) -> Result<TowerPublication<'a>, crate::economic::Error> {
        self.recheck()?;
        TowerPublication::prepare(
            &self.scope,
            self.admission.stamp(),
            self.stored().digest()?,
            session,
            clock,
            cancel,
        )
        .await
    }
}

pub(crate) struct TowerPublication<'a> {
    run: Uuid,
    quote: String,
    native: SendGuard,
    session: &'a Session,
    clock: &'a NativeTime,
    cancel: &'a CancellationToken,
}
impl<'a> TowerPublication<'a> {
    pub(in crate::tower::native) async fn prepare(
        scope: &RunScope,
        run: Uuid,
        quote: String,
        session: &'a Session,
        clock: &'a NativeTime,
        cancel: &'a CancellationToken,
    ) -> Result<Self, crate::economic::Error> {
        let native = scope
            .prepare(session, &Constraints::role_day(), cancel)
            .await
            .map_err(|_| crate::economic::Error::Changed)?;
        let publication = Self {
            run,
            quote,
            native,
            session,
            clock,
            cancel,
        };
        publication.check(run, &publication.quote)?;
        Ok(publication)
    }
    pub(crate) fn check(&self, run: Uuid, quote: &str) -> Result<(), crate::economic::Error> {
        if self.run != run || self.quote != quote || !self.session.is_connected() {
            return Err(crate::economic::Error::Changed);
        }
        self.native
            .publication_time(self.session, self.clock, self.cancel)
            .map_err(|_| crate::economic::Error::Changed)?;
        Ok(())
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

pub(crate) struct SweepPreparation {
    scope: RunScope,
    constraints: Constraints,
    predicate: Arc<Predicate>,
    reserved_clock: Option<NativeTime>,
}
impl SweepPreparation {
    pub(crate) fn reserved_clock(&self) -> Option<&NativeTime> {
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
    pub(crate) fn keep_reserved_clock(&mut self, clock: NativeTime) -> Result<(), Cause> {
        let original = self.reserved_clock.as_ref().ok_or(Cause::ScopeChanged)?;
        self.reserved_clock = Some(clock.continue_from(original)?);
        Ok(())
    }
    pub(crate) fn recheck_admission(&self) -> Result<(), Cause> {
        self.predicate
            .admission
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
    ) -> Result<SweepGuard, Cause> {
        self.predicate.check(codec, paired)?;
        if native.service_day() != self.predicate.stored.day
            || native.server_time() < self.predicate.stored.time
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(SweepGuard {
            native,
            predicate: self.predicate,
            wire: Arc::new(OnceLock::new()),
            reserved_clock: self.reserved_clock,
        })
    }
}

#[derive(Clone)]
pub(crate) struct SweepGuard {
    native: SendGuard,
    predicate: Arc<Predicate>,
    wire: Arc<OnceLock<TowerObservation>>,
    reserved_clock: Option<NativeTime>,
}
impl SweepGuard {
    pub(crate) fn reserved_clock(&self) -> Option<&NativeTime> {
        self.reserved_clock.as_ref()
    }
    pub(crate) fn is_original(&self, original: &TowerSweep) -> bool {
        Arc::ptr_eq(&self.predicate, &original.predicate)
    }
    pub(crate) fn recheck_admission(&self) -> Result<(), Cause> {
        self.predicate
            .admission
            .recheck()
            .map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn native(&self) -> &SendGuard {
        &self.native
    }
    pub(crate) fn values(&self) -> Value {
        json!({"tower": self.predicate.stored.floor})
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
    ) -> Result<SweepTerminalProof, crate::economic::Error> {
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
            .sweep_window(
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
        let positive = match window.proposal.outcome {
            ProposedOutcome::SweepObserved => true,
            ProposedOutcome::RejectionObserved => false,
            _ => return Err(E::Proof),
        };
        let diamonds =
            DiamondProof::unchanged_sweep(before.diamonds(), ack.sequence, after.diamonds())
                .map_err(|_| E::Proof)?;
        let before_values = before.wallet().values().ok_or(E::Proof)?;
        let after_values = after.wallet().values().ok_or(E::Proof)?;
        if diamonds.kind() != DiamondProofKind::UnchangedSweep
            || diamonds.session_nonce() != before.wallet().session_nonce()
            || diamonds.before_cursor() != before.cursor()
            || diamonds.ack_cursor() != ack.sequence
            || diamonds.after_cursor() != after.cursor()
            || diamonds.original_baseline() != before_values.full_baseline()
            || diamonds.after_baseline() != after_values.full_baseline()
            || diamonds.before().gold() != before_values.gold().value()
            || diamonds.before().red_gold() != before_values.red_gold().value()
            || diamonds.after().gold() != after_values.gold().value()
            || diamonds.after().red_gold() != after_values.red_gold().value()
            || diamonds.changes().gold_decrease() != 0
            || diamonds.changes().gold_increase() != 0
            || diamonds.changes().red_gold_decrease() != 0
            || diamonds.changes().red_gold_increase() != 0
        {
            return Err(E::Proof);
        }
        let events = after
            .tower()
            .history_since(before.tower())
            .map_err(|_| E::Proof)?;
        let terminal = StoredSweepTerminal {
            handoff_cursor: wire.cursor(),
            after_cursor: after.cursor(),
            ack: SweepFrame::captured(ack),
            events: events
                .iter()
                .map(|event| {
                    event.retained.as_ref().map_or(
                        SweepFrame {
                            sequence: event.sequence,
                            command: 0,
                            body: vec![],
                        },
                        |retained| SweepFrame::captured(&retained.packet),
                    )
                })
                .collect(),
        };
        if terminal.validate(&self.predicate.stored)? != positive {
            return Err(E::Proof);
        }
        Ok(SweepTerminalProof {
            stored: terminal,
            evidence: json!({
                "kind":"closed-live-tower-sweep-proof",
                "nativeWindow":window.evidence(),
                "beforeCursor":diamonds.before_cursor(),"ackCursor":diamonds.ack_cursor(),
                "afterCursor":diamonds.after_cursor(),
                "goldBefore":diamonds.before().gold(),"goldAfter":diamonds.after().gold(),
                "redGoldBefore":diamonds.before().red_gold(),"redGoldAfter":diamonds.after().red_gold(),
                "grossGoldDecrease":diamonds.changes().gold_decrease(),
                "grossGoldIncrease":diamonds.changes().gold_increase(),
                "grossRedGoldDecrease":diamonds.changes().red_gold_decrease(),
                "grossRedGoldIncrease":diamonds.changes().red_gold_increase(),
                "retainedDiamondHistoryBefore":before.diamonds().history().len(),
                "retainedDiamondHistoryAfter":after.diamonds().history().len(),
                "priorDiamondInvalidation":before.diamonds().last_invalidation().is_some(),
                "priorTowerInvalidation":before.tower().last_invalidation()
                    .map(|value| format!("{value:?}")),
                "exactItemLootEstablished":false,
            }),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObservedSweep {
    quote_hash: String,
    after: Vec<SweepFrame>,
}
impl ObservedSweep {
    pub(crate) fn capture(quote:&StoredSweep, observation:&TowerObservation)->Result<Self,crate::economic::Error> {
        use crate::economic::Error as E;
        let codec=Codec::bundled().map_err(|_|E::Proof)?;
        observation.inspection(codec,&quote.role(),quote.day()).map_err(|_|E::Proof)?;
        let s=&observation.tower().slots;
        let after=[&s.role,&s.quota,&s.daily,&s.combat,&s.wallet,&s.clock].into_iter()
            .map(|slot|slot.as_ref().map(|p|SweepFrame::captured(&p.packet)).ok_or(E::Proof))
            .collect::<Result<Vec<_>,_>>()?;
        let proof=Self{quote_hash:quote.digest()?,after};
        proof.validate(quote)?;
        Ok(proof)
    }
    pub(crate) fn validate(&self,quote:&StoredSweep)->Result<(),crate::economic::Error> {
        use crate::economic::Error as E;
        let codec=Codec::bundled().map_err(|_|E::Proof)?;
        if self.quote_hash!=quote.digest()? || quote.daily_before()>2
            || self.after.iter().map(|p|p.command).ne([10301,11320,10400,20030,10302,1199])
            || self.after.windows(2).any(|p|p[0].sequence>=p[1].sequence) {return Err(E::Proof);}
        let (_,original)=quote.replay(codec).map_err(|_|E::Proof)?;
        let before=&original.original.inspection;
        let mut replay=Replay::new();
        for frame in &self.after {replay.push(codec,frame).map_err(|_|E::Proof)?;}
        let current=replay.tower.snapshot().inspection(codec,&quote.role(),quote.day(),&replay.wallet.snapshot()).map_err(|_|E::Proof)?;
        let after=current.inspection();
        let done=quote.daily_before();
        if done<2 {
            if before.daily.pending_value()!=Some(done) || after.daily.pending_value()!=Some(done+1)
                || before.quota.count.checked_sub(1)!=Some(after.quota.count)
                || before.quota.buy_count!=after.quota.buy_count || !before.quota.same_protected(&after.quota)
                || !after.combat.idle || after.server_time<=before.server_time
                || before.gold!=after.gold || before.red_gold!=after.red_gold {return Err(E::Proof);}
            return Ok(());
        }
        if before.quota.count!=1 || before.quota.buy_count!=1 || !before.quota.same_protected(&after.quota)
            || after.quota.count!=0 || after.quota.buy_count!=1 || !after.combat.idle
            || before.daily.pending_value()!=Some(2) || !matches!(after.daily.objective.finish,1|2)
            || after.daily.objective.progress.first().is_some_and(|p|p.value!=3)
            || after.server_time<=before.server_time {return Err(E::Proof);}
        Ok(())
    }
}