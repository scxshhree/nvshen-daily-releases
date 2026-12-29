use super::*;
use crate::equipment_native::{
    Disposition, EquipmentReadAdmission, EquipmentTracker, NativeError, NativeSnapshot,
};

pub(super) enum Query {
    Current,
    Inspect(Box<EquipmentReadAdmission>),
}

pub(super) struct EquipmentMessage {
    query: Query,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<EquipmentObservation, Error>>,
}

impl EquipmentMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

pub(super) struct EquipmentActorState {
    tracker: EquipmentTracker,
    admission: Option<EquipmentReadAdmission>,
    reads: usize,
    last: Option<RequestSpec>,
}

impl EquipmentActorState {
    pub(super) fn new(nonce: crate::assets::SessionNonce) -> Self {
        Self {
            tracker: EquipmentTracker::new(nonce),
            admission: None,
            reads: 0,
            last: None,
        }
    }

    pub(super) fn remember(&mut self, codec: &Codec, packet: &Packet, at: std::time::Instant) {
        self.tracker.remember(codec, packet, at);
    }
}

#[derive(Clone)]
pub(crate) struct EquipmentObservation {
    pairing: Arc<CloseState>,
    native: NativeSnapshot,
    clock: Option<NativeTime>,
    admission: Option<EquipmentReadAdmission>,
    cancel: CancellationToken,
    queried: bool,
}

impl std::fmt::Debug for EquipmentObservation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EquipmentObservation")
            .field("cursor", &self.native.cursor())
            .field("read_only", &true)
            .finish_non_exhaustive()
    }
}

impl EquipmentObservation {
    pub(crate) fn evidence(&self) -> Value {
        self.native.evidence(self.admission.as_ref())
    }

    pub(crate) fn same_actor(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pairing, &other.pairing) && self.native.same_tracker(&other.native)
    }

    pub(crate) fn check_current(&self, session: &Session) -> Result<(), NativeError> {
        if !Arc::ptr_eq(&self.pairing, &session.diagnostic) {
            return Err(NativeError::Foreign);
        }
        if self.cancel.is_cancelled() || !session.is_connected() || !self.native.is_current() {
            return Err(NativeError::Invalidated);
        }
        if let Some(admission) = &self.admission {
            admission.check_session(session, self.clock.as_ref().ok_or(NativeError::Clock)?)?;
        }
        Ok(())
    }
}

impl Session {
    pub(crate) async fn observe_equipment(
        &self,
        cancel: &CancellationToken,
    ) -> Result<EquipmentObservation, Error> {
        self.query_equipment(Query::Current, cancel).await
    }

    pub(crate) async fn inspect_lowest_equipment(
        &self,
        admission: EquipmentReadAdmission,
        cancel: &CancellationToken,
    ) -> Result<EquipmentObservation, Error> {
        admission
            .check_session(self, admission.initial_clock())
            .map_err(|error| Error::before(native_cause(&error)))?;
        self.query_equipment(Query::Inspect(Box::new(admission)), cancel).await
    }

    async fn query_equipment(
        &self,
        query: Query,
        cancel: &CancellationToken,
    ) -> Result<EquipmentObservation, Error> {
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
            sent = self.messages.send(Message::EquipmentObservation(EquipmentMessage {
                query, cancel: cancel.clone(), reply,
            })) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        let observation = receive
            .await
            .unwrap_or_else(|_| Err(Error::before(Cause::Disconnected)))?;
        if cancel.is_cancelled() || !self.is_connected() {
            let cause = if cancel.is_cancelled() {
                Cause::Cancelled
            } else {
                Cause::Disconnected
            };
            return Err(if observation.queried {
                Error::after(cause, Effect::ReadOnly)
            } else {
                Error::before(cause)
            });
        }
        observation.check_current(self).map_err(|error| {
            if observation.queried {
                Error::after(native_cause(&error), Effect::ReadOnly)
            } else {
                Error::before(native_cause(&error))
            }
        })?;
        Ok(observation)
    }
}

fn native_cause(error: &NativeError) -> Cause {
    match error {
        NativeError::Packet | NativeError::Inventory | NativeError::Daily | NativeError::Wallet
        | NativeError::Preview => Cause::InvalidPacket,
        _ => Cause::ScopeChanged,
    }
}

#[derive(Clone, Copy)]
enum Read {
    Daily,
    Bag,
    Wallet,
    Clock,
    Preview(u32),
}

impl Read {
    fn spec(self) -> RequestSpec {
        let (command, expected) = match self {
            Self::Daily => (10400, 10400),
            Self::Bag => (10501, 10501),
            Self::Wallet => (10300, 10302),
            Self::Clock => (1199, 1199),
            Self::Preview(_) => (11079, 11079),
        };
        RequestSpec {
            command,
            expected,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        }
    }

    fn values(self) -> Value {
        match self {
            Self::Preview(root) => json!({"base_id":root,"num":1}),
            _ => json!({}),
        }
    }
}

impl Actor {
    pub(super) async fn equipment_message(&mut self, message: EquipmentMessage) -> bool {
        let EquipmentMessage { query, cancel, reply } = message;
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
            let _ = reply.send(Err(Error::before(Cause::Cancelled)));
            return false;
        }
        let result = match query {
            Query::Current => self.equipment_current(&cancel).await,
            Query::Inspect(admission) => self.equipment_inspect(*admission, &cancel, &reply).await,
        };
        let result = match (result,self.equipment.last) {
            (Err(error),Some(spec)) if error.outcome == Outcome::UnconfirmedRead
                && self.diagnostic.get().is_none() => {
                    self.terminal_result(
                        ClosePhase::Request,
                        spec,
                        Err(TerminalFailure::after(error.cause.into(),Effect::ReadOnly)),
                    )
                }
            (result,_) => result,
        };
        let fatal = matches!(&result, Err(error) if
            error.outcome != Outcome::NotSent
            || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected));
        let _ = reply.send(result);
        fatal
    }

    fn equipment_context(
        &self,
        admission: &EquipmentReadAdmission,
        cancel: &CancellationToken,
        closed: bool,
    ) -> Result<NativeTime, Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() || closed {
            return Err(Cause::Cancelled);
        }
        crate::login::legacy_process::ensure_absent().map_err(|_| Cause::ScopeChanged)?;
        self.equipment.tracker.check().map_err(|error| native_cause(&error))?;
        admission
            .check_actor(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
            )
            .map_err(|error| native_cause(&error))
    }

    fn equipment_capture(
        &self,
        cancel: &CancellationToken,
    ) -> Result<EquipmentObservation, Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        let native = self
            .equipment
            .tracker
            .snapshot(self.coins.snapshot(), self.wallet.snapshot())
            .map_err(|error| native_cause(&error))?;
        if native.cursor() != self.sequence {
            return Err(Cause::InvalidPacket);
        }
        let clock = self
            .native_clock
            .as_ref()
            .and_then(|clock| clock.observation(self.session_nonce).ok());
        if let Some(admission) = &self.equipment.admission {
            self.equipment_context(admission, cancel, false)?;
        }
        Ok(EquipmentObservation {
            pairing: self.diagnostic.clone(),
            native,
            clock,
            admission: self.equipment.admission.clone(),
            cancel: cancel.clone(),
            queried: self.equipment.reads > 0,
        })
    }

    async fn equipment_current(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<EquipmentObservation, Error> {
        if let Err(error) = self.observe_coin(CoinQuery::Snapshot, cancel).await {
            self.equipment.tracker.invalidate_input();
            return Err(error);
        }
        self.equipment_capture(cancel).map_err(Error::before)
    }

    fn equipment_finish(
        &mut self,
        disposition: Disposition,
        cancel: &CancellationToken,
    ) -> Result<EquipmentObservation, Error> {
        let result = self
            .equipment
            .tracker
            .finish(disposition)
            .map_err(|error| native_cause(&error))
            .and_then(|_| self.equipment_capture(cancel));
        match self.equipment.last {
            None => result.map_err(Error::before),
            Some(spec) => self.terminal_result(
                ClosePhase::Request,
                spec,
                result.map_err(|cause| TerminalFailure::after(cause.into(), Effect::ReadOnly)),
            ),
        }
    }

    async fn equipment_inspect(
        &mut self,
        admission: EquipmentReadAdmission,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<EquipmentObservation, Error>>,
    ) -> Result<EquipmentObservation, Error> {
        if let Err(error) = self.observe_coin(CoinQuery::Snapshot, cancel).await {
            self.equipment.tracker.invalidate_input();
            return Err(error);
        }
        self.equipment_context(&admission, cancel, reply.is_closed())
            .map_err(Error::before)?;
        self.equipment.tracker.begin(&admission).map_err(|error| Error::before(native_cause(&error)))?;
        self.equipment.admission = Some(admission.clone());
        self.equipment.reads = 0;
        self.equipment.last = None;
        if admission.disabled() {
            return self.equipment_finish(Disposition::Disabled, cancel);
        }
        let level = crate::equipment_planner::NativeLevel::parse(
            &self.codec,
            self.latest_role.as_ref().ok_or_else(|| Error::before(Cause::ScopeChanged))?,
            admission.role(),
        )
        .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let contract = crate::equipment_planner::EquipmentContract::bundled()
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if level.level() < contract.forge_level() || level.level() < contract.quest_level() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        self.equipment_read(Read::Daily, &admission, cancel, reply).await?;
        let ready = self.equipment.tracker.daily_ready(&self.codec)
            .map_err(|error| Error::after(native_cause(&error), Effect::ReadOnly))?;
        if ready && admission.execution_profile() {
            return self.equipment_finish(Disposition::DailyReady, cancel);
        }
        self.equipment_read(Read::Bag, &admission, cancel, reply).await?;
        self.equipment_read(Read::Wallet, &admission, cancel, reply).await?;
        self.equipment_read(Read::Clock, &admission, cancel, reply).await?;
        self.equipment.tracker
            .freeze_bag(self.inventory_epoch.load(Ordering::SeqCst))
            .map_err(|error| Error::after(native_cause(&error), Effect::ReadOnly))?;
        let snapshot = self.equipment.tracker
            .snapshot(self.coins.snapshot(), self.wallet.snapshot())
            .map_err(|error| Error::after(native_cause(&error), Effect::ReadOnly))?;
        let coin = snapshot.validate_wallet(&self.codec)
            .map_err(|error| Error::after(native_cause(&error), Effect::ReadOnly))?;
        if coin < 1056 {
            return self.equipment_finish(Disposition::CoinUnavailable, cancel);
        }
        while let Some(root) = self.equipment.tracker.next_root()
            .map_err(|error| Error::after(native_cause(&error), Effect::ReadOnly))?
        {
            self.equipment_read(Read::Preview(root), &admission, cancel, reply).await?;
        }
        self.equipment_context(&admission, cancel, reply.is_closed())
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        self.equipment_finish(Disposition::Observed, cancel)
    }

    async fn equipment_read(
        &mut self,
        read: Read,
        admission: &EquipmentReadAdmission,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<EquipmentObservation, Error>>,
    ) -> Result<Packet, Error> {
        let spec = read.spec();
        self.trace.begin(ClosePhase::Request, CloseStage::Draining);
        if let Err(failure) = self.drain_scope_input() {
            self.equipment.tracker.invalidate_input();
            let error = Error::before(failure.cause);
            if matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected) {
                let mut context = CloseContext::passive(
                    ClosePhase::Request, failure.reason(), failure.cause, failure.wire_fault,
                );
                context.outcome = Some(Outcome::NotSent);
                self.record_close(context);
            }
            return Err(error);
        }
        self.equipment_context(admission, cancel, reply.is_closed()).map_err(Error::before)?;
        match read {
            Read::Bag => self.equipment.tracker
                .begin_bag(self.inventory_epoch.load(Ordering::SeqCst)),
            Read::Preview(root) => self.equipment.tracker.issue_ticket(root),
            _ => Ok(()),
        }.map_err(|error| Error::before(native_cause(&error)))?;
        let body = self.codec.encode(spec.command, &read.values())
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        self.equipment.reads += 1;
        self.equipment.last = Some(spec);
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(), Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled, Effect::ReadOnly)),
            result = tokio::time::timeout(spec.timeout,
                self.perform(spec.command, &body, spec.expected, None)) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let result = result.and_then(|packet| {
            if crate::economic_resources::complete_native_packet(&self.codec, &packet).is_err() {
                return Err(TerminalFailure::after(
                    Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()), Effect::ReadOnly,
                ));
            }
            if let Err(failure) = self.drain_scope_input() {
                self.equipment.tracker.invalidate_input();
                return Err(TerminalFailure::after(failure,Effect::ReadOnly));
            }
            self.equipment_context(admission, cancel, reply.is_closed())
                .map_err(|cause| {
                    if cause == Cause::Cancelled {
                        TerminalFailure::cancelled(
                            if self.stop.is_cancelled() { self.diagnostic.stop_reason() }
                            else { CloseReason::RequestCancelled },
                            Effect::ReadOnly,
                        )
                    } else {
                        TerminalFailure::after(cause.into(), Effect::ReadOnly)
                    }
                })?;
            Ok(packet)
        });
        self.terminal_result(ClosePhase::Request, spec, result)
    }
}

#[cfg(test)]
#[path = "equipment_actor_tests.rs"]
mod tests;
