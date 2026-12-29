//! Sole-Actor fixed read workflow. No Session message, mutation or task entry.
use super::battlepass_state::{
    ActorStamp, CollectionOwner, ObservationError, PassActorState, ResourceObservation,
    StateObservation,
};
use super::*;
use crate::{battlepass::Rules, economic_resources::complete_native_packet};
use sha2::{Digest, Sha256};

const RULES_SHA256: &str = "CA58690EADEB122AAE97055B7D3410F05B022219D33433D108544654A26C2DB5";
const ALL_QUERIES: &[u16] = &[24952, 29331, 29620, 25219];
const MEME_QUERY: &[u16] = &[29620];

pub(super) struct PassReadState {
    tracker: Option<PassActorState>,
    refusal: Option<Cause>,
}

impl PassReadState {
    pub(super) fn new(nonce: crate::assets::SessionNonce) -> Self {
        match crate::embedded_json::battlepass_rules_bytes() {
            Ok(bytes) => Self::from_rule_bytes(nonce, bytes),
            Err(_) => Self {
                tracker: None,
                refusal: Some(Cause::InvalidPacket),
            },
        }
    }

    fn from_rule_bytes(nonce: crate::assets::SessionNonce, bytes: &[u8]) -> Self {
        let parsed = (|| {
            if format!("{:X}", Sha256::digest(bytes)) != RULES_SHA256 {
                return Err(Cause::InvalidPacket);
            }
            let raw = serde_json::from_slice::<Value>(bytes).map_err(|_| Cause::InvalidPacket)?;
            Rules::parse(&raw).map_err(|_| Cause::InvalidPacket)
        })();
        match parsed {
            Ok(rules) => Self {
                tracker: Some(PassActorState::new(nonce, rules)),
                refusal: None,
            },
            Err(cause) => Self {
                tracker: None,
                refusal: Some(cause),
            },
        }
    }

    pub(super) fn pyramid_holiday(&self,nonce:crate::assets::SessionNonce,cursor:u64)->Result<Vec<Packet>,Cause>{
        self.check()?;self.tracker.as_ref().ok_or(Cause::InvalidPacket)?.pyramid_holiday(nonce,cursor).map_err(|e|observation_cause(&e))
    }

    fn check(&self) -> Result<(), Cause> {
        self.refusal.map_or_else(
            || {
                if self.tracker.is_some() {
                    Ok(())
                } else {
                    Err(Cause::InvalidPacket)
                }
            },
            Err,
        )
    }

    fn tracker(&mut self) -> Result<&mut PassActorState, Cause> {
        self.check()?;
        self.tracker.as_mut().ok_or(Cause::InvalidPacket)
    }

    pub(super) fn refuse(&mut self, cause: Cause) {
        self.refusal.get_or_insert(cause);
        if let Some(tracker) = &mut self.tracker {
            let _ = tracker.invalidate_input();
        }
    }

    fn remember(
        &mut self,
        codec: &Codec,
        packet: &Packet,
        at: std::time::Instant,
        stamp: ActorStamp,
    ) {
        if self.check().is_err() {
            return;
        }
        // An undecodable refresh cannot be interpreted as a harmless nonzero type.
        if packet.command == 16607 && complete_native_packet(codec, packet).is_err() {
            self.refuse(Cause::InvalidPacket);
            return;
        }
        if let Some(tracker) = &mut self.tracker {
            if let Err(error) = tracker.remember(codec, packet, at, stamp) {
                let recoverable_current = matches!(
                    packet.command,
                    10302 | 10305 | 24952 | 29331 | 29620 | 25219
                ) && matches!(
                    &error,
                    ObservationError::Packet | ObservationError::Assets | ObservationError::State
                );
                if !recoverable_current {
                    self.refusal.get_or_insert(observation_cause(&error));
                }
            }
        }
    }

    fn abandon(&mut self, owner: &CollectionOwner) {
        if let Some(tracker) = &mut self.tracker {
            let _ = tracker.invalidate_input();
            let _ = tracker.abort_resources(owner);
        }
        self.refusal.get_or_insert(Cause::ScopeChanged);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadSelection {
    All,
    MemeOnly,
    NativeHoliday,
}

impl ReadSelection {
    fn queries(self) -> &'static [u16] {
        match self {
            Self::All => ALL_QUERIES,
            Self::MemeOnly => MEME_QUERY,
            Self::NativeHoliday => &[29331],
        }
    }
}

#[derive(Clone)]
struct ReadContext {
    scope: RunScope,
    constraints: Constraints,
    role: Packet,
    inventory_epoch: u64,
    activity_epoch: u64,
    day: i64,
    selected_states: Vec<(u16, u64)>,
}

pub(super) struct OwnedPage<'a> {
    context: &'a ReadContext,
    owner: &'a CollectionOwner,
    cancel: &'a CancellationToken,
}

pub(super) struct PassObservation {
    context: ReadContext,
    selection: ReadSelection,
    actor: Arc<CloseState>,
    native: ResourceObservation,
    clock: NativeTime,
    guard: SendGuard,
}

impl PassObservation {
    pub(super) fn native(&self) -> &ResourceObservation {
        &self.native
    }

    pub(super) fn state(&self, query: u16) -> Result<&StateObservation, Cause> {
        if !self.selection.queries().contains(&query) {
            return Err(Cause::ScopeChanged);
        }
        self.native
            .state(query)
            .map_err(|error| observation_cause(&error))
    }

    pub(super) fn server_time(&self) -> i64 {
        self.guard.server_time()
    }

    #[cfg(test)]
    pub(super) fn service_day(&self) -> i64 {
        self.guard.service_day()
    }

    #[cfg(test)]
    pub(super) fn clock(&self) -> &NativeTime {
        &self.clock
    }
}

impl std::fmt::Debug for PassObservation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PassObservation")
            .field("actor_cursor", &self.native.actor_cursor())
            .field("selection", &self.selection)
            .field("read_only", &true)
            .finish_non_exhaustive()
    }
}

struct OwnedRead<'a> {
    actor: &'a mut Actor,
    owner: Option<CollectionOwner>,
}

impl Drop for OwnedRead<'_> {
    fn drop(&mut self) {
        if let Some(owner) = &self.owner {
            self.actor.pass_read.abandon(owner);
        }
    }
}

impl Actor {
    fn pass_stamp(&self) -> ActorStamp {
        ActorStamp {
            nonce: self.session_nonce,
            cursor: self.sequence,
            role_sequence: self.role_sequence.load(Ordering::SeqCst),
            inventory_epoch: self.inventory_epoch.load(Ordering::SeqCst),
            activity_epoch: self.activity_epoch.load(Ordering::SeqCst),
            buffered_bytes: self.buffer.len(),
        }
    }

    /// Called once in the real parent remember, after its native role/epoch updates.
    pub(super) fn pass_remember(&mut self, packet: &Packet, at: std::time::Instant) {
        let stamp = self.pass_stamp();
        self.pass_read.remember(&self.codec, packet, at, stamp);
    }

    fn pass_identity(
        &self,
        context: &ReadContext,
        cancel: &CancellationToken,
    ) -> Result<(), Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        self.pass_read.check()?;
        if self.inventory_epoch.load(Ordering::SeqCst) != context.inventory_epoch
            || self.activity_epoch.load(Ordering::SeqCst) != context.activity_epoch
            || self.role_sequence.load(Ordering::SeqCst) != context.role.sequence
            || self
                .latest_role
                .as_ref()
                .is_none_or(|role| !same_packet(role, &context.role))
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    fn pass_guard(
        &self,
        context: &ReadContext,
        cancel: &CancellationToken,
    ) -> Result<SendGuard, Cause> {
        self.pass_identity(context, cancel)?;
        let guard = context.scope.check(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
            &context.constraints,
        )?;
        if guard.service_day() != context.day {
            return Err(Cause::ScopeChanged);
        }
        Ok(guard)
    }

    fn pass_selected_states(&mut self, context: &ReadContext) -> Result<(), Cause> {
        let stamp = self.pass_stamp();
        let tracker = self.pass_read.tracker()?;
        for &(query, sequence) in &context.selected_states {
            if tracker
                .state(stamp, query)
                .map_err(|error| observation_cause(&error))?
                .sequence()
                != sequence
            {
                return Err(Cause::ScopeChanged);
            }
        }
        Ok(())
    }

    fn pass_context(
        &mut self,
        scope: &RunScope,
        cancel: &CancellationToken,
    ) -> Result<ReadContext, Error> {
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        self.pass_read.check().map_err(Error::before)?;
        let mut constraints = Constraints::role_day();
        constraints
            .pin_catalog(self.activity_epoch.load(Ordering::SeqCst))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        // Initial admission requires the caller's genuine, still-recent native scope.
        let guard = scope
            .check(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
                &constraints,
            )
            .map_err(Error::before)?;
        Ok(ReadContext {
            scope: scope.clone(),
            constraints,
            role: self
                .latest_role
                .clone()
                .ok_or_else(|| Error::before(Cause::ScopeChanged))?,
            inventory_epoch: self.inventory_epoch.load(Ordering::SeqCst),
            activity_epoch: self.activity_epoch.load(Ordering::SeqCst),
            day: guard.service_day(),
            selected_states: Vec::new(),
        })
    }

    async fn pass_checkpoint(
        &mut self,
        context: &ReadContext,
        cancel: &CancellationToken,
    ) -> Result<SendGuard, Error> {
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.pass_identity(context, cancel).map_err(Error::before)?;
        self.pass_receipt_elapsed_read_guard()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        // Keep the existing preparation headroom for the original-source checks below.
        self.observe_native_clock_for(cancel, NativeClockUse::MutationPreparation)
            .await?;
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.pass_selected_states(context).map_err(Error::before)?;
        self.pass_receipt_active_read_guard(cancel)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        self.pass_selected_states(context).map_err(Error::before)?;
        self.pass_guard(context, cancel).map_err(Error::before)
    }

    async fn pass_fixed_read(
        &mut self,
        context: &ReadContext,
        command: u16,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        let expected = match command {
            24952 | 29331 | 29620 | 25219 => command,
            10300 => 10302,
            _ => return Err(Error::before(Cause::InvalidPacket)),
        };
        self.pass_checkpoint(context, cancel).await?;
        let body = self
            .codec
            .encode(command, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        self.pass_guard(context, cancel).map_err(Error::before)?;
        let before = self.sequence;
        let spec = RequestSpec {
            command,
            expected,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        };
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled,Effect::ReadOnly)),
            result = tokio::time::timeout(spec.timeout,self.perform(command,&body,expected,None)) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let packet = self.terminal_result(ClosePhase::Request, spec, result)?;
        if packet.sequence <= before || complete_native_packet(&self.codec, &packet).is_err() {
            return self.terminal_result(
                ClosePhase::Request,
                spec,
                Err(TerminalFailure::after(
                    Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()),
                    Effect::ReadOnly,
                )),
            );
        }
        self.pass_checkpoint(context, cancel)
            .await
            .map_err(after_read)?;
        Ok(packet)
    }

    /// Parent collect_bag calls this after encoding and immediately before its actual send.
    pub(super) fn pass_begin_owned_page(
        &mut self,
        owned: &OwnedPage<'_>,
        command: u16,
    ) -> Result<(), Failure> {
        self.drain_scope_input()?;
        self.pass_guard(owned.context, owned.cancel)
            .map_err(Failure::from)?;
        self.pass_selected_states(owned.context)
            .map_err(Failure::from)?;
        self.pass_receipt_active_read_guard(owned.cancel)
            .map_err(|_| Failure::from(Cause::ScopeChanged))?;
        self.pass_selected_states(owned.context)
            .map_err(Failure::from)?;
        let stamp = self.pass_stamp();
        self.pass_read
            .tracker()
            .map_err(Failure::from)?
            .begin_page(owned.owner, stamp, command, std::time::Instant::now())
            .map_err(|error| Failure::from(observation_cause(&error)))
    }

    /// Parent calls only from its genuine successful quiet branch with an empty buffer.
    pub(super) fn pass_finish_owned_page(
        &mut self,
        owned: &OwnedPage<'_>,
        command: u16,
        packets: &[Packet],
    ) -> Result<(), Failure> {
        self.pass_receipt_elapsed_read_guard()
            .map_err(|_| Failure::from(Cause::ScopeChanged))?;
        self.pass_identity(owned.context, owned.cancel)
            .map_err(Failure::from)?;
        self.pass_selected_states(owned.context)
            .map_err(Failure::from)?;
        let stamp = self.pass_stamp();
        self.pass_read
            .tracker()
            .map_err(Failure::from)?
            .finish_page(
                owned.owner,
                stamp,
                command,
                packets,
                std::time::Instant::now(),
            )
            .map_err(|error| Failure::from(observation_cause(&error)))
    }

    async fn pass_owned_bag(
        &mut self,
        context: &ReadContext,
        owner: &CollectionOwner,
        command: u16,
        cancel: &CancellationToken,
    ) -> Result<(), Error> {
        self.pass_checkpoint(context, cancel).await?;
        let spec = RequestSpec {
            command,
            expected: command,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(20),
        };
        self.trace
            .begin(ClosePhase::BagCollection, CloseStage::Draining);
        let stop = self.stop.clone();
        let owned = OwnedPage {
            context,
            owner,
            cancel,
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled,Effect::ReadOnly)),
            result = tokio::time::timeout(spec.timeout,self.collect_bag_with_pass(command,Some(&owned))) => match result {
                Ok(Ok(packets)) => Ok(packets),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        self.terminal_result(ClosePhase::BagCollection, spec, result)?;
        self.pass_checkpoint(context, cancel)
            .await
            .map_err(after_read)?;
        Ok(())
    }

    async fn pass_observe_inner(
        &mut self,
        mut context: ReadContext,
        selection: ReadSelection,
        cancel: &CancellationToken,
    ) -> Result<PassObservation, Error> {
        for &query in selection.queries() {
            let packet = self.pass_fixed_read(&context, query, cancel).await?;
            let stamp = self.pass_stamp();
            let sequence = self
                .pass_read
                .tracker()
                .map_err(Error::before)?
                .state(stamp, query)
                .map_err(|error| Error::before(observation_cause(&error)))?
                .sequence();
            if sequence != packet.sequence {
                return Err(Error::before(Cause::ScopeChanged));
            }
            context.selected_states.push((query, sequence));
        }
        self.pass_fixed_read(&context, 10300, cancel).await?;
        self.pass_checkpoint(&context, cancel).await?;
        let stamp = self.pass_stamp();
        let owner = self
            .pass_read
            .tracker()
            .map_err(Error::before)?
            .begin_resources(stamp)
            .map_err(|error| Error::before(observation_cause(&error)))?;
        let read = OwnedRead {
            actor: self,
            owner: Some(owner),
        };
        let mut read = read;
        for command in 10500..=10503 {
            read.actor
                .pass_owned_bag(&context, read.owner.as_ref().unwrap(), command, cancel)
                .await?;
        }
        let guard = read
            .actor
            .pass_checkpoint(&context, cancel)
            .await
            .map_err(after_read)?;
        let stamp = read.actor.pass_stamp();
        let codec = read.actor.codec.clone();
        let native = read
            .actor
            .pass_read
            .tracker()
            .map_err(Error::before)?
            .finish_resources(&codec, read.owner.as_ref().unwrap(), stamp)
            .map_err(|error| Error::after(observation_cause(&error), Effect::ReadOnly))?;
        let clock = read
            .actor
            .native_clock
            .as_ref()
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?
            .observation(read.actor.session_nonce)
            .map_err(after_cause)?;
        for &query in selection.queries() {
            native
                .state(query)
                .map_err(|error| after_cause(observation_cause(&error)))?;
        }
        let mut observation = PassObservation {
            context,
            selection,
            actor: read.actor.diagnostic.clone(),
            native,
            clock,
            guard,
        };
        read.actor
            .pass_check_observation(&observation, cancel)
            .map_err(after_cause)?;
        observation.guard = read
            .actor
            .pass_guard(&observation.context, cancel)
            .map_err(after_cause)?;
        observation.clock = read
            .actor
            .native_clock
            .as_ref()
            .ok_or_else(|| after_cause(Cause::ScopeChanged))?
            .observation(read.actor.session_nonce)
            .map_err(after_cause)?;
        read.actor
            .pass_receipt_active_read_guard(cancel)
            .map_err(|_| after_cause(Cause::ScopeChanged))?;
        read.actor
            .pass_check_observation(&observation, cancel)
            .map_err(after_cause)?;
        read.owner = None;
        Ok(observation)
    }

    pub(super) async fn observe_battlepass(
        &mut self,
        scope: &RunScope,
        selection: ReadSelection,
        cancel: &CancellationToken,
    ) -> Result<PassObservation, Error> {
        let context = self.pass_context(scope, cancel)?;
        let result = self.pass_observe_inner(context, selection, cancel).await;
        if let Err(error) = &result {
            self.pass_read.refuse(error.cause);
        }
        result
    }

    pub(super) fn pass_check_observation(
        &mut self,
        observation: &PassObservation,
        cancel: &CancellationToken,
    ) -> Result<(), Cause> {
        self.drain_scope_input().map_err(|failure| failure.cause)?;
        if !Arc::ptr_eq(&self.diagnostic, &observation.actor) {
            return Err(Cause::ScopeChanged);
        }
        self.pass_guard(&observation.context, cancel)?;
        self.pass_selected_states(&observation.context)?;
        let stamp = self.pass_stamp();
        self.pass_read
            .tracker()?
            .check_observation(stamp, &observation.native)
            .map_err(|error| observation_cause(&error))
    }
}

fn observation_cause(error: &ObservationError) -> Cause {
    match error {
        ObservationError::Packet
        | ObservationError::HolidayIdentity
        | ObservationError::Limit
        | ObservationError::Resource(_) => Cause::InvalidPacket,
        _ => Cause::ScopeChanged,
    }
}

fn same_packet(left: &Packet, right: &Packet) -> bool {
    left.sequence == right.sequence
        && left.command == right.command
        && left.body == right.body
        && left.data == right.data
        && left.tail == right.tail
}

fn after_cause(cause: Cause) -> Error {
    Error::after(cause, Effect::ReadOnly)
}

fn after_read(error: Error) -> Error {
    after_cause(error.cause)
}

#[path = "pass_actor_receipts.rs"]
pub(super) mod receipts;

#[cfg(test)]
#[path = "pass_actor_observation_tests.rs"]
pub(crate) mod tests;

#[path="battlepass_read_fact_v8.rs"]
mod daily_v8;
pub(crate) use daily_v8::DailyPassReadFactV8;

impl Actor{
    pub(super) async fn observe_battlepass_complete_v8(
        &mut self,
        scope: &RunScope,
        selection: ReadSelection,
        cancel: &CancellationToken,
        step:Arc<crate::daily_complete::DailyStep>,
    ) -> Result<PassObservation, Error> {
        step.read_current(self.session_nonce).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let context=self.pass_context(scope,cancel)?;context.constraints.hold_complete_daily(step).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let result = self.pass_observe_inner(context, selection, cancel).await;
        if let Err(error) = &result {
            self.pass_read.refuse(error.cause);
        }
        result
    }


}

impl PassReadState{
    pub(super) fn festivalclaim_holiday(&self,nonce:crate::assets::SessionNonce,cursor:u64)->Result<Vec<Packet>,Cause>{
        self.check()?;self.tracker.as_ref().ok_or(Cause::InvalidPacket)?.festivalclaim_holiday(nonce,cursor).map_err(|error|observation_cause(&error))
    }
}
