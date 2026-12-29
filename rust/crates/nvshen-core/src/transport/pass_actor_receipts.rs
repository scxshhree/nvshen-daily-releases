//! Attach as a child of transport::battlepass_observation. No mutation sender.
use super::*;
use crate::{
    economic::battlepass::PassWireOwner,
    economic_callers::battlepass::PassAdmission,
    inventory::battlepass::{
        observe_activation_debit, observe_final_delivery,
        receipt_record::{expected_from_tracks, ResourceRecord},
        ObservedActivationDebit,
    },
    pass_receipt_model::{
        self as stored, Frame, Intent, NativeCloseEvidence, NativeMoment, Progress, Recipe,
        StateFact, Step, StoredTarget, Terminal, Wire,
    },
};

#[derive(Clone)]
pub(crate) struct NativeTarget {
    owner: Arc<()>,
    admission: PassAdmission,
    actor: Arc<CloseState>,
    initial: Arc<PassObservation>,
    stored: StoredTarget,
    at: std::time::Instant,
    gate: Option<crate::spending::Gate>,
}
impl NativeTarget {
    pub(crate) fn stored(&self) -> &StoredTarget {
        &self.stored
    }
    pub(crate) fn admission(&self) -> &PassAdmission {
        &self.admission
    }
    pub(crate) fn gate(&self) -> Option<&crate::spending::Gate> {
        self.gate.as_ref()
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && self.admission.same(&other.admission)
            && Arc::ptr_eq(&self.actor, &other.actor)
            && self.stored == other.stored
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        stored::origin_refusal_r3!("native-target.admission",self.admission.recheck())?;
        if stored::origin_refusal_r3!("native-target.match.clause-0" => self.stored.identity != self.admission.identity())
            || stored::origin_refusal_r3!("native-target.match.clause-1" => self.stored.run_id != self.admission.run_id())
            || stored::origin_refusal_r3!("native-target.match.clause-2" => self.stored.options != stored::option_value(self.admission.options()))
            || stored::origin_refusal_r3!("native-target.match.clause-3" => self.stored.origin["original"] != stored::origin_refusal_r3!("native-target.admission-evidence",self.admission.evidence())?)
        {
            return stored::origin_refusal_r3!("native-target.identity-options-origin",Err(stored::invalid()));
        }
        stored::origin_refusal_r3!("native-target.stored",self.stored.validate())
    }
}

#[derive(Clone)]
pub(crate) struct NativeStep {
    target: NativeTarget,
    observation: Arc<PassObservation>,
    index: usize,
    before: StateObservation,
    fact: StateFact,
}
impl NativeStep {
    pub(crate) fn index(&self) -> usize {
        self.index
    }
    pub(crate) fn fact(&self) -> &StateFact {
        &self.fact
    }
    pub(crate) fn matches(&self, target: &NativeTarget) -> bool {
        self.target.same(target)
    }
}

pub(crate) struct NativeWire {
    target: NativeTarget,
    index: usize,
    before: StateFact,
    stored: Wire,
}
impl NativeWire {
    pub(crate) fn stored(&self) -> &Wire {
        &self.stored
    }
    pub(crate) fn matches(&self, target: &NativeTarget, index: usize, before: &StateFact) -> bool {
        self.target.same(target) && self.index == index && self.before == *before
    }
}

pub(crate) struct AckProof {
    target: NativeTarget,
    receipt: String,
    index: usize,
    wire: Wire,
    ack: Frame,
}
impl AckProof {
    pub(crate) fn matches(
        &self,
        target: &NativeTarget,
        id: &str,
        index: usize,
        wire: &Wire,
    ) -> bool {
        self.target.same(target) && self.receipt == id && self.index == index && self.wire == *wire
    }
    pub(crate) fn ack(&self) -> &Frame {
        &self.ack
    }
}

pub(crate) struct StateProof {
    target: NativeTarget,
    receipt: String,
    index: usize,
    wire: Wire,
    ack: Frame,
    after: StateFact,
}
impl StateProof {
    pub(crate) fn matches(
        &self,
        target: &NativeTarget,
        id: &str,
        index: usize,
        wire: &Wire,
    ) -> bool {
        self.target.same(target) && self.receipt == id && self.index == index && self.wire == *wire
    }
    pub(crate) fn ack(&self) -> &Frame {
        &self.ack
    }
    pub(crate) fn after(&self) -> &StateFact {
        &self.after
    }
}

pub(crate) struct DebitProof {
    target: NativeTarget,
    receipt: String,
    wire: u64,
    resources: ResourceRecord,
    native: ObservedActivationDebit,
}
impl DebitProof {
    pub(crate) fn matches(&self, target: &NativeTarget, id: &str, wire: u64) -> bool {
        self.target.same(target) && self.receipt == id && self.wire == wire
    }
    pub(crate) fn resources(&self) -> &ResourceRecord {
        &self.resources
    }
}

pub(crate) struct Completion {
    target: NativeTarget,
    receipt: String,
    progress_sha256: String,
    terminal: Terminal,
}
impl Completion {
    pub(crate) fn matches(&self, target: &NativeTarget, id: &str, progress: &Progress) -> bool {
        self.target.same(target)
            && self.receipt == id
            && stored::encode(progress)
                .map(|raw| stored::hash(raw.as_bytes()))
                .ok()
                == Some(self.progress_sha256.clone())
    }
    pub(crate) fn terminal(&self) -> &Terminal {
        &self.terminal
    }
}

pub(crate) struct NativeClose {
    target: NativeTarget,
    evidence: NativeCloseEvidence,
}
impl NativeClose {
    pub(crate) fn matches(&self, target: &NativeTarget, id: &str, progress: &Progress) -> bool {
        self.target.same(target)
            && self.evidence.receipt == id
            && stored::encode(progress)
                .map(|raw| stored::hash(raw.as_bytes()))
                .ok()
                == Some(self.evidence.progress_sha256.clone())
    }
    pub(crate) fn evidence(&self) -> &NativeCloseEvidence {
        &self.evidence
    }
    pub(crate) fn committed_matches(
        &self,
        target: &NativeTarget,
        id: &str,
        progress: &Progress,
    ) -> bool {
        let mut before = progress.clone();
        before.native_close = None;
        before.awaiting_native_close = true;
        progress.awaiting_native_close
            && progress.native_close.as_ref() == Some(&self.evidence)
            && self.matches(target, id, &before)
    }
}

#[path="pass_shared_heaven25231.rs"]
pub(in crate::transport) mod shared25231;

struct Flight {
    wire: PassWireOwner,
    shared25231:Option<shared25231::Shared25231>,
    cancel:CancellationToken,
    target: NativeTarget,
    step: NativeStep,
    ack: Option<Packet>,
    state: Option<RetainedState>,
    invalid: bool,
}
struct RetainedState {
    packet: Packet,
    at: std::time::Instant,
    stamp: ActorStamp,
}
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::transport) enum FinalDrain {
    ManagedCompletion,
    Close,
    ManagedObservation,
    CloseObservation,
}
#[cfg(test)]
struct TestFinalDrain {
    checkpoint: FinalDrain,
    bytes: Vec<u8>,
}
#[cfg(test)]
struct TestStateShutdown {
    cancel: CancellationToken,
    stop: bool,
}
pub(in crate::transport) struct ReceiptState {
    flight: Option<Flight>,
    pub(in crate::transport) daily_v8:Option<Arc<crate::daily_complete::DailyStep>>,
    #[cfg(test)]
    final_drain: Option<TestFinalDrain>,
    #[cfg(test)]
    state_shutdown: Option<TestStateShutdown>,
}
impl ReceiptState {
    pub(in crate::transport) fn composite_account_permit(&self,codec:&Codec,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,String>{
        let Some(flight)=self.flight.as_ref()else{return Ok(None);};let Some(stage)=flight.target.admission().composite_stage()else{return Ok(None);};
        let action=flight.target.stored().target_for(flight.step.fact(),flight.step.index())?;
        if command!=action.command(){return Ok(None);}
        if command!=29333||flight.invalid||flight.ack.is_some()||body!=codec.encode(command,action.values()).map_err(|error|error.to_string())?{return Err("复合战令不是原已handoff的免费领取请求".into());}
        stage.account_send_permit().map(Some)
    }
    pub(in crate::transport) fn new() -> Self {
        Self {
            flight: None,daily_v8:None,
            #[cfg(test)]
            final_drain: None,
            #[cfg(test)]
            state_shutdown: None,
        }
    }
    fn remember(
        &mut self,
        codec: &Codec,
        packet: &Packet,
        at: std::time::Instant,
        stamp: ActorStamp,
    ) {
        let Some(flight) = &mut self.flight else {
            return;
        };
        if packet.command == 10310
            || packet.command == 16607
                && complete_native_packet(codec, packet).map_or(true, |value| value["type"] == 0)
        {
            flight.invalid = true;
        }
        if packet.command == flight.target.stored.query
            && packet.sequence > flight.wire.wire().cursor
        {
            flight.state = Some(RetainedState {
                packet: packet.clone(),
                at,
                stamp,
            });
        }
        if ![24953, 29332, 29333, 29621, 29622, 25231].contains(&packet.command) {
            return;
        }
        let expected = flight.target.stored.recipe.actions[flight.step.index].command;
        if packet.command != expected
            || packet.sequence <= flight.wire.wire().cursor
            || flight.ack.is_some()
            || complete_native_packet(codec, packet).is_err()
        {
            flight.invalid = true;
        } else {
            flight.ack = Some(packet.clone());
        }
    }
}

impl Actor {
    #[cfg(test)]
    pub(in crate::transport) fn pass_receipt_test_shutdown_after_state(
        &mut self,
        cancel: CancellationToken,
        stop: bool,
    ) {
        assert!(self.pass_receipts.state_shutdown.is_none());
        self.pass_receipts.state_shutdown = Some(TestStateShutdown { cancel, stop });
    }

    #[cfg(test)]
    fn pass_receipt_test_state_received(&mut self) {
        if let Some(shutdown) = self.pass_receipts.state_shutdown.take() {
            if shutdown.stop {
                self.stop.cancel();
            } else {
                shutdown.cancel.cancel();
            }
        }
    }

    #[cfg(test)]
    pub(in crate::transport) fn pass_receipt_test_stage_final_drain(
        &mut self,
        checkpoint: FinalDrain,
        bytes: Vec<u8>,
    ) {
        assert!(!bytes.is_empty());
        assert!(self.pass_receipts.final_drain.is_none());
        self.pass_receipts.final_drain = Some(TestFinalDrain { checkpoint, bytes });
    }

    #[cfg(test)]
    fn pass_receipt_test_enqueue_final_drain(&mut self, checkpoint: FinalDrain) {
        if self
            .pass_receipts
            .final_drain
            .as_ref()
            .is_some_and(|staged| staged.checkpoint == checkpoint)
        {
            let staged = self.pass_receipts.final_drain.take().unwrap();
            // Only raw loopback input is deferred; the original drain decodes and remembers it.
            self.buffer.extend_from_slice(&staged.bytes);
        }
    }

    #[cfg(test)]
    pub(in crate::transport) fn pass_receipt_test_final_drain_pending(&self) -> bool {
        self.pass_receipts.final_drain.is_some()
    }

    #[cfg(test)]
    pub(in crate::transport) fn pass_receipt_test_has_flight(&self) -> bool {
        self.pass_receipts.flight.is_some()
    }

    /// The original receive hook calls this once, before cache eviction.
    pub(in crate::transport) fn pass_receipt_remember(
        &mut self,
        packet: &Packet,
        observed_at: std::time::Instant,
    ) {
        let stamp = self.pass_stamp();
        self.pass_receipts
            .remember(&self.codec, packet, observed_at, stamp);
    }

    fn pass_receipt_guard(
        &mut self,
        target: &NativeTarget,
        cancel: &CancellationToken,
    ) -> Result<SendGuard, String> {
        if cancel.is_cancelled()
            || self.stop.is_cancelled()
            || !Arc::ptr_eq(&target.actor, &self.diagnostic)
        {
            return Err(stored::invalid());
        }
        self.drain_scope_input()
            .map_err(|failure| format!("{:?}", failure.cause))?;
        self.pass_receipt_current_guard(target, cancel)
    }

    fn pass_receipt_current_guard(
        &self,
        target: &NativeTarget,
        cancel: &CancellationToken,
    ) -> Result<SendGuard, String> {
        if cancel.is_cancelled()
            || self.stop.is_cancelled()
            || !Arc::ptr_eq(&target.actor, &self.diagnostic)
        {
            return Err(stored::invalid());
        }
        target.admission.actor_guard(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )
    }

    /// Validate a captured ACK/state without consuming additional input.
    ///
    /// This is intentionally separate from `pass_receipt_guard`: after a
    /// native ACK/state packet has crossed the receive boundary,
    /// shutdown must not discard that fact merely because a later save is
    /// being attempted. The admission guard still checks session, role,
    /// clock, epoch and scope continuity; it refuses an incomplete buffer.
    fn pass_receipt_evidence_guard(&self, target: &NativeTarget) -> Result<SendGuard, String> {
        let flight = self.pass_receipt_evidence_flight(target)?;
        let context = &flight.step.observation.context;
        if !Arc::ptr_eq(&target.actor, &self.diagnostic)
            || !self.buffer.is_empty()
            || self.role_sequence.load(Ordering::SeqCst) != context.role.sequence
            || self.activity_epoch.load(Ordering::SeqCst) != context.activity_epoch
            || self
                .latest_role
                .as_ref()
                .is_none_or(|role| !same_packet(role, &context.role))
        {
            return Err(stored::invalid());
        }
        target.admission.actor_guard(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )
    }

    fn pass_receipt_evidence_flight(&self, target: &NativeTarget) -> Result<&Flight, String> {
        let flight = self
            .pass_receipts
            .flight
            .as_ref()
            .ok_or_else(stored::invalid)?;
        if flight.invalid || !flight.target.same(target) {
            return Err(stored::invalid());
        }
        Ok(flight)
    }

    pub(in crate::transport) fn pass_receipt_moment(
        &mut self,
        target: &NativeTarget,
        cancel: &CancellationToken,
    ) -> Result<NativeMoment, String> {
        self.pass_receipt_guard(target, cancel)?;
        self.pass_receipt_current_moment(target, cancel)
    }

    // Used after the final full observation drain; no further input may be consumed here.
    fn pass_receipt_current_moment(
        &self,
        target: &NativeTarget,
        cancel: &CancellationToken,
    ) -> Result<NativeMoment, String> {
        let guard = self.pass_receipt_current_guard(target, cancel)?;
        let elapsed = std::time::Instant::now()
            .checked_duration_since(target.at)
            .ok_or_else(stored::invalid)?;
        let moment = NativeMoment {
            now: guard.server_time(),
            at_ms: u64::try_from(elapsed.as_millis()).map_err(|_| stored::invalid())?,
            scope: guard.evidence(),
        };
        moment.validate(&target.stored)?;
        Ok(moment)
    }

    /// The observer attaches this before/after every fixed read and owned page.
    pub(in crate::transport) fn pass_receipt_active_read_guard(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let target = self
            .pass_receipts
            .flight
            .as_ref()
            .map(|flight| flight.target.clone());
        if let Some(target) = target {
            self.pass_receipt_moment(&target, cancel)?;
        }
        Ok(())
    }

    /// The quiet-window finish runs before observer02's post-read clock refresh.
    pub(in crate::transport) fn pass_receipt_elapsed_read_guard(&self) -> Result<(), String> {
        if let Some(flight) = self.pass_receipts.flight.as_ref() {
            let elapsed = std::time::Instant::now()
                .checked_duration_since(flight.target.at)
                .ok_or_else(stored::invalid)?;
            flight.target.stored.check_deadline(
                flight.target.stored.initial.now,
                u64::try_from(elapsed.as_millis()).map_err(|_| stored::invalid())?,
            )?;
        }
        Ok(())
    }

    pub(in crate::transport) fn pass_receipt_target(
        &mut self,
        admission: PassAdmission,
        observation: PassObservation,
        query: u16,
        intent: Intent,
        remaining: u32,
        cancel: &CancellationToken,
    ) -> Result<NativeTarget, String> {
        stored::origin_refusal_r3!("construct.admission",admission.recheck())?;
        if !admission.allows(query, matches!(intent, Intent::Unlock)) {
            return stored::origin_refusal_r3!("construct.query-allowed",Err(stored::invalid()));
        }
        stored::origin_refusal_r3!("construct.observation",self.pass_check_observation(&observation, cancel)
            .map_err(|_| stored::invalid()))?;
        let guard = stored::origin_refusal_r3!("construct.actor-guard",admission.actor_guard(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        ))?;
        let before = stored::origin_refusal_r3!("construct.state",observation.state(query).map_err(|_| stored::invalid()))?;
        let age = stored::origin_refusal_r3!("construct.receive-age",std::time::Instant::now()
            .checked_duration_since(before.observed_at())
            .ok_or_else(stored::invalid))?;
        let state_now = stored::origin_refusal_r3!("construct.state-time",guard
            .server_time()
            .checked_sub(stored::origin_refusal_r3!("construct.age-range",i64::try_from(age.as_secs()).map_err(|_| stored::invalid()))?)
            .ok_or_else(stored::invalid))?;
        let fact = StateFact {
            frame: stored::origin_refusal_r3!("construct.state-frame",Frame::capture(&self.codec, before.packet()))?,
            at_ms: 0,
            now: state_now,
            actor_cursor: observation.native().actor_cursor(),
        };
        let recipe = stored::origin_refusal_r3!("construct.recipe",Recipe::derive(
            before.state(),
            &intent,
            admission.options(),
            remaining,
            state_now as u64,
        ))?;
        let gate = if recipe.cost > 0 {
            Some(stored::origin_refusal_r3!("construct.paid-gate-present",stored::origin_refusal_r3!("construct.paid-gate",admission.gate())?.ok_or_else(stored::invalid))?)
        } else {
            None
        };
        let deadline = match query {
            29331 | 29620 => Some(
                (state_now as u64)
                    .checked_add(
                        before.state().value()["end_time"]
                            .as_u64()
                            .ok_or_else(stored::invalid)?,
                    )
                    .ok_or_else(stored::invalid)?,
            ),
            24952 => before.state().value()["end_time"].as_u64(),
            25219 => None,
            _ => return Err(stored::invalid()),
        };
        if matches!(query, 29331 | 29620) {
            let claimed = stored::origin_refusal_r3!("construct.claimed-tracks",before.state().claimed_tracks())?;
            let tracks =
                stored::origin_refusal_r3!("construct.tracks-shape",crate::legacy_admission::battlepass::Tracks::new(claimed.junior, claimed.senior))?;
            stored::origin_refusal_r3!("construct.legacy-completion",admission.completion(crate::legacy_admission::battlepass::CompletionInput {
                query,
                group: recipe.actions[0].group,
                absolute_deadline: stored::origin_refusal_r3!("construct.legacy-deadline",deadline.ok_or_else(stored::invalid))?,
                junior_owned: before.state().value()["junior_status"] == 1,
                current_claimed: &tracks,
                planned_reward_ids: &recipe
                    .tracks
                    .iter()
                    .map(|track| track.reward)
                    .collect::<Vec<_>>(),
                activate_junior: recipe.cost > 0,
            }))?;
        }
        let stored = StoredTarget {
            contract: stored::CONTRACT.into(),
            rules_sha256: stored::RULES_SHA256.into(),
            identity: admission.identity().into(),
            run_id: admission.run_id().into(),
            rid: admission.role().rid,
            server: admission.role().server_id.clone(),
            name: admission.role().name.clone(),
            day: guard.service_day(),
            query,
            options: stored::option_value(admission.options()),
            remaining,
            intent,
            recipe,
            initial: fact,
            before: ResourceRecord::capture(observation.native().resources()),
            origin: json!({"original":stored::origin_refusal_r3!("construct.admission-evidence",admission.evidence())?,"scope":guard.evidence()}),
            policy: stored::origin_refusal_r3!("construct.policy",gate
                .as_ref()
                .map(|gate| gate.pass_policy_value())
                .transpose()
                .map_err(|_| stored::invalid()))?,
            deadline,
        };
        let at = before.observed_at();
        let target = NativeTarget {
            owner: Arc::new(()),
            admission,
            actor: self.diagnostic.clone(),
            initial: Arc::new(observation),
            stored,
            at,
            gate,
        };
        stored::origin_refusal_r3!("construct.target-recheck",target.recheck())?;
        stored::origin_refusal_r3!("construct.target-moment",self.pass_receipt_moment(&target, cancel))?;
        Ok(target)
    }

    pub(in crate::transport) fn pass_receipt_first(
        &mut self,
        target: &NativeTarget,
        cancel: &CancellationToken,
    ) -> Result<NativeStep, String> {
        self.pass_receipt_moment(target, cancel)?;
        self.pass_check_observation(&target.initial, cancel)
            .map_err(|_| stored::invalid())?;
        target.recheck()?;
        let before = target
            .initial
            .state(target.stored.query)
            .map_err(|_| stored::invalid())?
            .clone();
        Ok(NativeStep {
            target: target.clone(),
            observation: target.initial.clone(),
            index: 0,
            before,
            fact: target.stored.initial.clone(),
        })
    }

    pub(in crate::transport) fn pass_receipt_next(
        &mut self,
        target: &NativeTarget,
        progress: &Progress,
        observation: PassObservation,
        cancel: &CancellationToken,
    ) -> Result<NativeStep, String> {
        progress.validate(&target.stored)?;
        if progress.terminal.is_some()
            || !progress.pending()
            || progress
                .steps
                .last()
                .is_none_or(|step| step.after.is_none())
        {
            return Err(stored::invalid());
        }
        self.pass_receipt_moment(target, cancel)?;
        self.pass_check_observation(&observation, cancel)
            .map_err(|_| stored::invalid())?;
        let guard = target.admission.actor_guard(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )?;
        let state = observation
            .state(target.stored.query)
            .map_err(|_| stored::invalid())?
            .clone();
        let elapsed = state
            .observed_at()
            .checked_duration_since(target.at)
            .ok_or_else(stored::invalid)?;
        let fact = StateFact {
            frame: Frame::capture(&self.codec, state.packet())?,
            at_ms: u64::try_from(elapsed.as_millis()).map_err(|_| stored::invalid())?,
            now: guard.server_time(),
            actor_cursor: observation.native().actor_cursor(),
        };
        let step = NativeStep {
            target: target.clone(),
            observation: Arc::new(observation),
            index: progress.steps.len(),
            before: state,
            fact,
        };
        let mut proposed = progress.clone();
        proposed.steps.push(Step {
            before: step.fact.clone(),
            wire: None,
            ack: None,
            after: None,
            debit: None,
        });
        proposed.validate(&target.stored)?;
        Ok(step)
    }

    pub(in crate::transport) fn pass_receipt_wire(
        &mut self,
        target: &NativeTarget,
        step: &NativeStep,
        cancel: &CancellationToken,
    ) -> Result<NativeWire, String> {
        if !step.matches(target) {
            return Err(stored::invalid());
        }
        self.pass_receipt_moment(target, cancel)?;
        self.pass_check_observation(&step.observation, cancel)
            .map_err(|_| stored::invalid())?;
        let guard = target.admission.actor_guard(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )?;
        let wire = Wire {
            cursor: self.sequence,
            now: guard.server_time(),
            scope: guard.evidence(),
        };
        wire.validate(&target.stored, &step.fact)?;
        Ok(NativeWire {
            target: target.clone(),
            index: step.index,
            before: step.fact.clone(),
            stored: wire,
        })
    }

    /// Must be called after the Journal COMMIT and immediately before the future fixed send.
    pub(in crate::transport) fn pass_receipt_begin(
        &mut self,
        wire: PassWireOwner,
        target: &NativeTarget,
        step: &NativeStep,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let actual = self.pass_receipt_wire(target, step, cancel)?;
        if !wire.matches(target, step.index, &step.fact)
            || wire.wire().cursor != actual.stored.cursor
            || actual.stored.now < wire.wire().now
            || self.pass_receipts.flight.as_ref().is_some_and(|flight| {
                !flight.target.same(target)
                    || flight.step.index >= step.index
                    || flight.invalid
                    || flight.ack.is_none()
            })
        {
            return Err(stored::invalid());
        }
        self.pass_receipts.flight = Some(Flight {
            wire,
            shared25231:None,cancel:cancel.clone(),
            target: target.clone(),
            step: step.clone(),
            ack: None,
            state: None,
            invalid: false,
        });
        Ok(())
    }

    /// Fixed independent state read; publish the state proof BEFORE full-resource reads.
    pub(in crate::transport) async fn pass_receipt_confirm_state(
        &mut self,
        target: &NativeTarget,
        cancel: &CancellationToken,
    ) -> Result<StateProof, String> {
        self.pass_receipt_moment(target, cancel)?;
        let query = target.stored.query;
        let body = self
            .codec
            .encode(query, &json!({}))
            .map_err(|_| stored::invalid())?;
        let spec = RequestSpec {
            command: query,
            expected: query,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        };
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout(spec.timeout,self.perform(query,&body,query,None))=>match result {
                Ok(Ok(packet))=>Ok(packet),
                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let packet = self
            .terminal_result(ClosePhase::Request, spec, result)
            .map_err(|error| error.to_string())?;
        #[cfg(test)]
        self.pass_receipt_test_state_received();
        let guard = self.pass_receipt_evidence_guard(target)?;
        let flight = self.pass_receipt_evidence_flight(target)?;
        let state = flight.state.as_ref().ok_or_else(stored::invalid)?;
        if state.packet.sequence != packet.sequence
            || state.stamp.nonce != self.session_nonce
            || state.stamp.role_sequence != flight.step.observation.context.role.sequence
            || state.stamp.activity_epoch != flight.step.observation.context.activity_epoch
        {
            return Err(stored::invalid());
        }
        let ack = Frame::capture(
            &self.codec,
            flight.ack.as_ref().ok_or_else(stored::invalid)?,
        )?;
        let elapsed = state
            .at
            .checked_duration_since(target.at)
            .ok_or_else(stored::invalid)?;
        let after = StateFact {
            frame: Frame::capture(&self.codec, &state.packet)?,
            at_ms: u64::try_from(elapsed.as_millis()).map_err(|_| stored::invalid())?,
            now: guard.server_time(),
            actor_cursor: self.sequence,
        };
        let action = target
            .stored
            .target_for(&flight.step.fact, flight.step.index)?;
        let (rules, _) = stored::rules()?;
        let native = crate::battlepass::State::parse(query, after.frame.data.clone(), &rules)?;
        if ack.sequence <= flight.wire.wire().cursor
            || after.frame.sequence <= ack.sequence
            || ack.command != action.command()
            || after.at_ms < flight.step.fact.at_ms
            || !flight.step.before.state().confirm_after(
                &action,
                &native,
                &rules,
                (after.at_ms - flight.step.fact.at_ms) / 1000,
            )?
        {
            return Err(stored::invalid());
        }
        crate::battlepass::confirmed_ack(ack.command, &ack.data)?;
        Ok(StateProof {
            target: target.clone(),
            receipt: flight.wire.receipt_id().into(),
            index: flight.step.index,
            wire: flight.wire.wire().clone(),
            ack,
            after,
        })
    }

    pub(in crate::transport) fn pass_receipt_ack(
        &mut self,
        target: &NativeTarget,
        _cancel: &CancellationToken,
    ) -> Result<AckProof, String> {
        let _guard = self.pass_receipt_evidence_guard(target)?;
        let flight = self.pass_receipt_evidence_flight(target)?;
        let ack = Frame::capture(
            &self.codec,
            flight.ack.as_ref().ok_or_else(stored::invalid)?,
        )?;
        ack.ack_for(target.stored.recipe.actions[flight.step.index].command)?;
        Ok(AckProof {
            target: target.clone(),
            receipt: flight.wire.receipt_id().into(),
            index: flight.step.index,
            wire: flight.wire.wire().clone(),
            ack,
        })
    }

    pub(in crate::transport) fn pass_receipt_debit(
        &mut self,
        target: &NativeTarget,
        state: &StateProof,
        after: &PassObservation,
        cancel: &CancellationToken,
    ) -> Result<DebitProof, String> {
        if !state.target.same(target) || state.index != 0 || target.stored.recipe.cost == 0 {
            return Err(stored::invalid());
        }
        self.pass_receipt_guard(target, cancel)?;
        self.pass_check_observation(after, cancel)
            .map_err(|_| stored::invalid())?;
        let current = after
            .state(target.stored.query)
            .map_err(|_| stored::invalid())?;
        let before = target
            .initial
            .state(target.stored.query)
            .map_err(|_| stored::invalid())?;
        let elapsed = before
            .elapsed_to(current)
            .map_err(|_| stored::invalid())?
            .as_secs();
        let (rules, _) = stored::rules()?;
        if !before.state().confirm_after(
            &target.stored.target_for(&target.stored.initial, 0)?,
            current.state(),
            &rules,
            elapsed,
        )? {
            return Err(stored::invalid());
        }
        let native = observe_activation_debit(
            target.initial.native().resources(),
            after.native().resources(),
            state.wire.cursor,
            u64::from(target.stored.recipe.cost),
        )
        .map_err(|_| stored::invalid())?;
        let resources = ResourceRecord::capture(after.native().resources());
        if resources.cursor < state.after.frame.sequence {
            return Err(stored::invalid());
        }
        Ok(DebitProof {
            target: target.clone(),
            receipt: state.receipt.clone(),
            wire: state.wire.cursor,
            resources,
            native,
        })
    }

    pub(in crate::transport) fn pass_receipt_complete_managed(
        &mut self,
        target: &NativeTarget,
        receipt: &str,
        progress: &Progress,
        activation: Option<&DebitProof>,
        after: &PassObservation,
        cancel: &CancellationToken,
    ) -> Result<Completion, String> {
        progress.validate(&target.stored)?;
        if !matches!(target.stored.query, 29331 | 29620)
            || !progress.pending()
            || progress.terminal.is_some()
            || progress.steps.len() != target.stored.recipe.actions.len()
            || progress.steps.iter().any(|step| step.after.is_none())
        {
            return Err(stored::invalid());
        }
        self.pass_receipt_moment(target, cancel)?;
        self.pass_check_observation(after, cancel)
            .map_err(|_| stored::invalid())?;
        let (_, fields) = stored::rules()?;
        let expected = expected_from_tracks(
            fields,
            &target
                .stored
                .recipe
                .tracks
                .iter()
                .map(|track| {
                    (
                        track.reward,
                        track.junior,
                        track.senior,
                        track.items.clone(),
                    )
                })
                .collect::<Vec<_>>(),
        )?;
        let activation = match (target.stored.recipe.cost, activation) {
            (0, None) => None,
            (cost, Some(proof))
                if cost > 0
                    && proof.matches(
                        target,
                        receipt,
                        progress.steps[0]
                            .wire
                            .as_ref()
                            .ok_or_else(stored::invalid)?
                            .cursor,
                    ) =>
            {
                Some(&proof.native)
            }
            _ => return Err(stored::invalid()),
        };
        let last = progress
            .steps
            .last()
            .ok_or_else(stored::invalid)?
            .wire
            .as_ref()
            .ok_or_else(stored::invalid)?
            .cursor;
        observe_final_delivery(
            target.initial.native().resources(),
            after.native().resources(),
            last,
            activation,
            &expected,
        )
        .map_err(|_| stored::invalid())?;
        #[cfg(test)]
        self.pass_receipt_test_enqueue_final_drain(FinalDrain::ManagedCompletion);
        self.pass_receipt_moment(target, cancel)?;
        #[cfg(test)]
        self.pass_receipt_test_enqueue_final_drain(FinalDrain::ManagedObservation);
        self.pass_check_observation(after, cancel)
            .map_err(|_| stored::invalid())?;
        let published = self.pass_receipt_current_moment(target, cancel)?;
        let terminal = Terminal::ManagedDelivery {
            resources: Box::new(ResourceRecord::capture(after.native().resources())),
            final_state: {
                let state = after
                    .state(target.stored.query)
                    .map_err(|_| stored::invalid())?;
                let elapsed = state
                    .observed_at()
                    .checked_duration_since(target.at)
                    .ok_or_else(stored::invalid)?;
                StateFact {
                    frame: Frame::capture(&self.codec, state.packet())?,
                    at_ms: u64::try_from(elapsed.as_millis()).map_err(|_| stored::invalid())?,
                    now: after.server_time(),
                    actor_cursor: after.native().actor_cursor(),
                }
            },
            published,
        };
        let mut proposed = progress.clone();
        proposed.terminal = Some(terminal.clone());
        proposed.awaiting_native_close = true;
        proposed.validate(&target.stored)?;
        Ok(Completion {
            target: target.clone(),
            receipt: receipt.into(),
            progress_sha256: stored::hash(stored::encode(progress)?.as_bytes()),
            terminal,
        })
    }

    pub(in crate::transport) fn pass_receipt_complete_earned(
        &mut self,
        target: &NativeTarget,
        receipt: &str,
        progress: &Progress,
        state: &StateProof,
        cancel: &CancellationToken,
    ) -> Result<Completion, String> {
        self.pass_receipt_moment(target, cancel)?;
        progress.validate(&target.stored)?;
        if !matches!(target.stored.query, 24952 | 25219)
            || progress.terminal.is_some()
            || !state.matches(
                target,
                receipt,
                0,
                progress.steps[0]
                    .wire
                    .as_ref()
                    .ok_or_else(stored::invalid)?,
            )
            || progress.steps[0].after.as_ref() != Some(&state.after)
        {
            return Err(stored::invalid());
        }
        let terminal = Terminal::NativeStateOnly {
            state_sequence: state.after.frame.sequence,
        };
        let mut proposed = progress.clone();
        proposed.terminal = Some(terminal.clone());
        proposed.awaiting_native_close = true;
        proposed.validate(&target.stored)?;
        Ok(Completion {
            target: target.clone(),
            receipt: receipt.into(),
            progress_sha256: stored::hash(stored::encode(progress)?.as_bytes()),
            terminal,
        })
    }

    pub(in crate::transport) fn pass_receipt_close(
        &mut self,
        target: &NativeTarget,
        receipt: &str,
        progress: &Progress,
        final_observation: Option<&PassObservation>,
        cancel: &CancellationToken,
    ) -> Result<NativeClose, String> {
        self.pass_receipt_moment(target, cancel)?;
        progress.validate(&target.stored)?;
        if !progress.awaiting_native_close || progress.native_close.is_some() {
            return Err(stored::invalid());
        }
        let (sequence, managed_observation) =
            match progress.terminal.as_ref().ok_or_else(stored::invalid)? {
                Terminal::ManagedDelivery {
                    resources,
                    final_state,
                    ..
                } => {
                    let observation = final_observation.ok_or_else(stored::invalid)?;
                    self.pass_check_observation(observation, cancel)
                        .map_err(|_| stored::invalid())?;
                    if ResourceRecord::capture(observation.native().resources()) != **resources {
                        return Err(stored::invalid());
                    }
                    (final_state.frame.sequence, Some(observation))
                }
                Terminal::NativeStateOnly { state_sequence } => (*state_sequence, None),
                Terminal::NotSent { .. } => return Err(stored::invalid()),
            };
        let matches_close = |flight: &Flight, actor: &Actor| {
            if !flight.target.same(target) || flight.wire.receipt_id() != receipt || flight.invalid
            {
                return false;
            }
            flight.state.as_ref().is_some_and(|state| {
                state.packet.sequence == sequence
                    && state.stamp.nonce == actor.session_nonce
                    && state.stamp.role_sequence == actor.role_sequence.load(Ordering::SeqCst)
                    && state.stamp.activity_epoch == actor.activity_epoch.load(Ordering::SeqCst)
            })
        };
        if !self
            .pass_receipts
            .flight
            .as_ref()
            .is_some_and(|flight| matches_close(flight, self))
        {
            return Err(stored::invalid());
        }
        #[cfg(test)]
        self.pass_receipt_test_enqueue_final_drain(FinalDrain::Close);
        self.pass_receipt_moment(target, cancel)?;
        if let Some(observation) = managed_observation {
            #[cfg(test)]
            self.pass_receipt_test_enqueue_final_drain(FinalDrain::CloseObservation);
            self.pass_check_observation(observation, cancel)
                .map_err(|_| stored::invalid())?;
        }
        let moment = self.pass_receipt_current_moment(target, cancel)?;
        if !self
            .pass_receipts
            .flight
            .as_ref()
            .is_some_and(|flight| matches_close(flight, self))
        {
            return Err(stored::invalid());
        }
        self.pass_receipts.flight = None;
        Ok(NativeClose {
            target: target.clone(),
            evidence: NativeCloseEvidence {
                receipt: receipt.into(),
                progress_sha256: stored::hash(stored::encode(progress)?.as_bytes()),
                state_sequence: sequence,
                moment,
            },
        })
    }
}

impl Actor{
    pub(in crate::transport) fn pass_complete_daily_before_send_v8(&self,command:u16)->Result<Option<crate::accounts::SendPermit>,Failure>{
        let Some(step)=&self.pass_receipts.daily_v8 else{return Ok(None);};
        if step.key()!="battlepass"||!matches!(command,1199|10300|10500..=10503|24952|29331|29620|25219|24953|29332|29333|29621|29622|25231){return Err(Cause::ScopeChanged.into());}
        let packet=self.latest_role.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let data=crate::economic_resources::complete_native_packet(&self.codec,packet).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let role:crate::login::gateway::Role=serde_json::from_value(data.clone()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        if packet.command!=10301{return Err(Cause::ScopeChanged.into());}
        step.check_actor_role(self.session_nonce,role.rid,&role.server_id,&role.name,false).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        if matches!(command,24953|29332|29333|29621|29622|25231){step.account_send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))}
        else{step.account_read_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))}
    }
}

pub(in crate::transport) struct PassDailySocketLeaseV8 {
    _account:crate::accounts::SendPermit,
    _database:Option<crate::economic::battlepass::PassSocketGuardV8>,
}
impl Actor{
 pub(in crate::transport) fn pass_complete_daily_socket_entering_v8(&mut self,command:u16,body:&[u8])->Result<Option<PassDailySocketLeaseV8>,Failure>{
  let composite=self.pass_receipts.flight.as_ref().and_then(|flight|flight.target.admission().composite_stage()).cloned();
  if composite.is_some()&&!matches!(command,24953|29332|29333|29621|29622|25231){return Ok(None);}
  if self.pass_receipts.daily_v8.is_none()&&composite.is_none(){return Ok(None);}
  #[cfg(all(test,windows))]
  crate::economic::battlepass::review_v8::point("socket");
  #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("v8-final-before-drain",body);}
  self.drain_scope_input()?;
  #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("v8-final-after-drain",body);}
  if !self.buffer.is_empty(){return Err(Cause::ScopeChanged.into());}
  let mut database=None;
  if matches!(command,24953|29332|29333|29621|29622|25231){
   let flight=self.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
   if flight.invalid||flight.ack.is_some()||flight.state.is_some()||flight.wire.wire().cursor!=self.sequence{return Err(Cause::ScopeChanged.into());}
   let action=flight.target.stored().target_for(flight.step.fact(),flight.step.index()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
   if action.command()!=command||self.codec.encode(command,action.values()).map_err(|_|Failure::from(Cause::InvalidPacket))?!=body{return Err(Cause::ScopeChanged.into());}
   flight.target.admission().actor_guard(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
   database=Some(flight.wire.socket_guard_v8().map_err(|_|Failure::from(Cause::ScopeChanged))?);
   #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("v8-final-original-sql-held",body);}
   // SQL lock acquisition may wait. Re-drain and validate the same original
   // native Flight/clock/action after that wait, under the held database lock.
   self.drain_scope_input()?;
   #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("v8-final-held-after-drain",body);}
   if !self.buffer.is_empty(){return Err(Cause::ScopeChanged.into());}
   let flight=self.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
   if flight.invalid||flight.ack.is_some()||flight.state.is_some()||flight.wire.wire().cursor!=self.sequence{return Err(Cause::ScopeChanged.into());}
   let action=flight.target.stored().target_for(flight.step.fact(),flight.step.index()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
   if action.command()!=command||self.codec.encode(command,action.values()).map_err(|_|Failure::from(Cause::InvalidPacket))?!=body{return Err(Cause::ScopeChanged.into());}
   flight.target.admission().actor_guard(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
  }
  // The same Step checks original operation cancellation, native role,
  // source/account custody and Started ownership again at the final edge.
  let account=if let Some(stage)=composite{stage.account_send_permit().map_err(|_|Failure::from(Cause::ScopeChanged))?}
    else{self.pass_complete_daily_before_send_v8(command)?.ok_or_else(||Failure::from(Cause::ScopeChanged))?};
  if command==25231{self.pass_shared_heaven_final25231(body)?;}
  Ok(Some(PassDailySocketLeaseV8{_account:account,_database:database}))
 }
}

impl Actor {
    pub(in crate::transport) fn pass_native_active(&self)->bool {self.pass_receipts.flight.is_some()||self.pass_receipts.daily_v8.is_some()}
}

impl Actor{pub(in crate::transport) fn festivalclaim_pass_active(&self)->bool{self.pass_receipts.flight.is_some()||self.pass_receipts.daily_v8.is_some()}}

// Canonical non-DAILY Pass keeps its original target/wire and one original SQL
// connection. Shared25231 and DAILY/composite retain their existing own leases.
impl Actor{
 pub(in crate::transport) fn pass_canonical_socket_lease(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::battlepass::PassSocketGuardV8>,Failure>{
  if !matches!(command,24953|29332|29333|29621|29622){return Ok(None);}
  let Some(flight)=self.pass_receipts.flight.as_ref()else{return Ok(None);};
  if self.pass_receipts.daily_v8.is_some()||flight.target.admission().composite_stage().is_some(){return Ok(None);}
  self.drain_scope_input()?;if !self.buffer.is_empty(){return Err(Cause::ScopeChanged.into());}
  let check=|actor:&Actor|->Result<(),Failure>{
   let flight=actor.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
   if flight.invalid||flight.ack.is_some()||flight.state.is_some()||flight.wire.wire().cursor!=actor.sequence{return Err(Cause::ScopeChanged.into());}
   let action=flight.target.stored().target_for(flight.step.fact(),flight.step.index()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
   if action.command()!=command||actor.codec.encode(command,action.values()).map_err(|_|Failure::from(Cause::InvalidPacket))?!=body{return Err(Cause::ScopeChanged.into());}
   flight.target.admission().actor_guard(&actor.codec,actor.session_nonce,actor.latest_role.as_ref(),actor.native_clock.as_ref(),actor.activity_epoch.load(Ordering::SeqCst)).map_err(|_|Failure::from(Cause::ScopeChanged))?;Ok(())
  };check(self)?;
  let lease=self.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.wire.socket_guard_v8().map_err(|_|Failure::from(Cause::ScopeChanged))?;
  self.drain_scope_input()?;if !self.buffer.is_empty(){return Err(Cause::ScopeChanged.into());}check(self)?;Ok(Some(lease))
 }
}
