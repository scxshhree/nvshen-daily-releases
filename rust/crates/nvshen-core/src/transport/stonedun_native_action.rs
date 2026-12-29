//! One original Actor owns BEFORE, SQL, wire, playback, post-reads and settlement.
use super::*;
use crate::{
    economic::{stonedun::{StonedunPermit, StonedunTerminalKind}, Journal},
    economic_callers::stonedun_origin06::{StonedunFundingSpec, StonedunSourceContext},
    run_scope::{stonedun_clock::StonedunControlGuard, NativeClockUse},
    stonedun::{StonedunAck, StonedunBattle, StonedunCommand, StonedunProposal},
};
use std::sync::{atomic::AtomicU8, Mutex, OnceLock};

#[path = "stonedun_native_action_reads.rs"]
mod reads;
#[path = "stonedun_reply_life.rs"]
mod reply_life;
use reply_life::ReplyLife;
#[path = "stonedun_native_invocation.rs"]
pub(crate) mod looping;
use looping::{LoopContinuation, StepDisposition, StepFacts};
#[path = "stonedun_single_owned.rs"]
mod single_owned;

struct Progress {
    round: u8,
    index: usize,
    stopped: bool,
}

struct Run {
    id: uuid::Uuid,
    admission: ReadAdmission,
    source: StonedunSourceContext,
    funding: OnceLock<Result<Arc<StonedunFundingSpec>, String>>,
    progress: Mutex<Progress>,
    busy: AtomicBool,
    loop_claimed: AtomicBool,
}

#[derive(Clone)]
pub(crate) struct Invocation(Arc<Run>);

impl Invocation {
    #[cfg(test)]
    fn diagnose_phase40<T>(
        &self, phase: &'static str, started: Instant, result: &Result<T, Error>,
    ) {
        let now = Instant::now();
        let progress = self.0.progress.lock().ok().map(|value| (value.round, value.index));
        let deadline = self.0.admission.deadline().ok();
        eprintln!(
            "[stonedun-phase40] phase={phase} run={} progress={progress:?} elapsed_ms={} deadline_remaining_ms={:?} deadline_overrun_ms={:?} error={:?}",
            self.0.id, now.saturating_duration_since(started).as_millis(),
            deadline.and_then(|end| end.checked_duration_since(now)).map(|value| value.as_millis()),
            deadline.and_then(|end| now.checked_duration_since(end)).map(|value| value.as_millis()),
            result.as_ref().err(),
        );
    }

    fn original_funding(&self) -> Result<Arc<StonedunFundingSpec>, String> {
        self.0.admission.check_live()?;
        self.0.admission.require_source(&self.0.source)?;
        let funding = self.0.funding.get_or_init(|| {
            self.0.source.funding_current().map(Arc::new)
        }).as_ref().map_err(Clone::clone)?;
        self.0.admission.require_funding(funding)?;
        // Reuse only immutable capture; every use still reads CURRENT.
        funding.check_current()?;
        self.0.admission.check_live()?;
        Ok(Arc::clone(funding))
    }
}

struct Busy(Arc<Run>);
impl Drop for Busy {
    fn drop(&mut self) { self.0.busy.store(false, Ordering::SeqCst); }
}

struct PublicationGuard {
    current: Current,
    guard: StonedunResultGuard,
    wallet_at: Instant,
    final_at: Instant,
}

struct ActionOrigin {
    invocation: Invocation,
    before: BeforeRead,
    proposal: StonedunProposal,
    control: StonedunControlGuard,
    funding: Option<Arc<StonedunFundingSpec>>,
    attempt: uuid::Uuid,
    handed: AtomicBool,
    // 0: untouched original write boundary, 1: entered, 2: write_all succeeded.
    wire: AtomicU8,
    publication: Mutex<Option<PublicationGuard>>,
    completed: Mutex<Option<(crate::stonedun::StonedunState, u64)>>,
}

/// Fields and construction are private to the original Actor implementation.
#[derive(Clone)]
pub(crate) struct ActionOwner(Arc<ActionOrigin>);

impl ActionOwner {
    pub(super) fn write_started(&self) -> bool {
        self.0.wire.load(Ordering::SeqCst) != 0
    }
    pub(crate) fn same(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub(crate) fn nonce(&self) -> crate::assets::SessionNonce {
        self.0.before.0.current.origin.nonce
    }
    pub(crate) fn run_id(&self) -> uuid::Uuid { self.0.invocation.0.id }
    pub(crate) fn attempt_id(&self) -> uuid::Uuid { self.0.attempt }
    pub(crate) fn source(&self) -> &StonedunSourceContext { &self.0.invocation.0.source }
    pub(crate) fn funding(&self) -> Option<&StonedunFundingSpec> { self.0.funding.as_deref() }
    pub(crate) fn proposal(&self) -> &StonedunProposal { &self.0.proposal }
    pub(crate) fn wallet_packet(&self) -> &Packet { &self.0.before.0.wallet.baseline }
    pub(crate) fn clock_packet(&self) -> &Packet { &self.0.before.0.final_clock_packet }
    pub(crate) fn timestamp(&self) -> i64 { self.0.before.native_timestamp() }
    pub(crate) fn day(&self) -> Result<i64, String> {
        self.0.invocation.0.admission.day().map_err(|error| error.to_string())
    }
    pub(crate) fn journal_path(&self) -> std::path::PathBuf {
        self.source().journal_path()
    }
    pub(crate) fn check_original(&self) -> Result<(), String> {
        let admission = &self.0.invocation.0.admission;
        admission.require_source(self.source())?;
        self.source().admission().check_workspace_journal()?;
        if let Some(funding) = self.funding() {
            admission.require_funding(funding)?;
            if funding.journal_path() != self.journal_path()
                || self.proposal().required_gold() != 100
                || self.proposal().stage().kind() != 6
                || self.proposal().command() != StonedunCommand::Sweep
            {
                return Err("Original stonedun paid selection changed".into());
            }
        } else if self.proposal().required_gold() != 0 {
            return Err("A source-only owner cannot fund a stonedun action".into());
        }
        if self.run_id().is_nil() || self.attempt_id().is_nil()
            || !self.0.before.0.admission.same(admission)
        {
            return Err("Original stonedun action owner changed".into());
        }
        Ok(())
    }
    pub(crate) fn check_current(&self) -> Result<(), String> {
        self.check_original()?;
        self.0.invocation.0.admission.recheck()?;
        self.check_native_current()
    }

    fn check_native_current(&self) -> Result<(), String> {
        self.check_original()?;
        if self.0.wire.load(Ordering::SeqCst) != 0 || self.0.before.0.cancel.is_cancelled() {
            return Err("The original stonedun write boundary was already entered".into());
        }
        self.0.invocation.0.admission.check_live()?;
        self.0.before.0.current.check_sealed().map_err(|error| error.to_string())?;
        self.0.control.server_time().map_err(|error| {
            #[cfg(test)]
            eprintln!("stonedun original control refused at before-sample age {:?}: {error}",
                Instant::now().checked_duration_since(self.0.before.0.clock.original_sampled_at()));
            error.to_string()
        })?;
        self.0.before.0.current.check_sealed().map_err(|error| error.to_string())
    }
    pub(crate) fn check_publication(&self) -> Result<(), String> {
        self.check_original()?;
        if self.0.before.0.cancel.is_cancelled() {
            return Err("Original stonedun publication was cancelled".into());
        }
        self.0.invocation.0.admission.check_result_live()?;
        let locked = self.0.publication.lock()
            .map_err(|_| "Original publication guard is unavailable")?;
        let publication = locked.as_ref().ok_or("Original final resources are missing")?;
        publication.current.check_sealed().map_err(|error| error.to_string())?;
        publication.guard.server_time().map_err(|error| error.to_string())?;
        let now = Instant::now();
        if publication.final_at < publication.wallet_at
            || now.checked_duration_since(publication.wallet_at)
                .is_none_or(|age| age >= crate::run_scope::live_window(9, 45))
            || now.checked_duration_since(publication.final_at)
                .is_none_or(|age| age >= crate::run_scope::live_window(9, 45))
        {
            return Err("Original stonedun resource samples expired".into());
        }
        publication.current.check_sealed().map_err(|error| error.to_string())
    }
}

pub(crate) struct ActionCheck<'a> {
    actor: &'a mut Actor,
    owner: ActionOwner,
}
impl ActionCheck<'_> {
    pub(crate) fn owner(&self) -> &ActionOwner { &self.owner }
    pub(crate) fn recheck(&mut self) -> Result<(), String> {
        self.owner.check_current()?;
        self.actor.drain_scope_input().map_err(|error| error.cause.to_string())?;
        if !self.actor.buffer.is_empty()
            || !Arc::ptr_eq(&self.actor.stonedun_reads.origin, &self.owner.0.before.0.current.origin)
            || self.actor.sequence != self.owner.0.before.0.cursor
            || self.actor.session_nonce != self.owner.nonce()
            || self.actor.stop.is_cancelled()
        {
            return Err("Original Actor input changed around stonedun SQL".into());
        }
        self.actor.stonedun_reads.action_history(&self.owner)
            .map_err(|error| error.to_string())?;
        self.owner.0.invocation.0.admission.check_control_actor(
            &self.actor.codec, self.actor.session_nonce, self.actor.latest_role.as_ref(),
            self.actor.native_clock.as_ref(), self.actor.activity_epoch.load(Ordering::SeqCst),
        ).map_err(|error| error.to_string())?;
        // The SAME control call just completed full CURRENT. No I/O follows
        // it before these remaining original lifecycle, time and seal checks.
        self.owner.check_native_current()
    }
}

pub(crate) struct NativeAck {
    owner: ActionOwner,
    outbound: Arc<OriginalSend>,
    packet: Packet,
}
impl NativeAck {
    pub(crate) fn owner(&self) -> &ActionOwner { &self.owner }
    pub(crate) fn packet(&self) -> &Packet { &self.packet }
    pub(crate) fn wire_cursor(&self) -> u64 { self.outbound.cursor }
}

pub(crate) struct NativeKnown {
    ack: Arc<NativeAck>,
    after: Packet,
    clock: Packet,
    battle: Option<Packet>,
    post_query: QueryStamp,
}
impl NativeKnown {
    pub(crate) fn owner(&self) -> &ActionOwner { self.ack.owner() }
    pub(crate) fn after(&self) -> &Packet { &self.after }
    pub(crate) fn clock(&self) -> &Packet { &self.clock }
    pub(crate) fn battle(&self) -> Option<&Packet> { self.battle.as_ref() }
}

pub(crate) struct NativeResources {
    known: Arc<NativeKnown>,
    events: Vec<Packet>,
    wallet: Packet,
    wallet_clock: Packet,
    wallet_query: QueryStamp,
}
impl NativeResources {
    pub(crate) fn owner(&self) -> &ActionOwner { self.known.owner() }
    pub(crate) fn events(&self) -> &[Packet] { &self.events }
    pub(crate) fn wallet(&self) -> &Packet { &self.wallet }
}

pub(crate) struct NativePublication {
    resources: Arc<NativeResources>,
    packets: Vec<Packet>,
    final_clock: Packet,
    final_query: QueryStamp,
}
impl NativePublication {
    pub(crate) fn owner(&self) -> &ActionOwner { self.resources.owner() }
    pub(crate) fn packets(&self) -> &[Packet] { &self.packets }
    pub(crate) fn after_wallet(&self) -> &Packet { &self.resources.wallet }
    pub(crate) fn wallet_clock(&self) -> &Packet { &self.resources.wallet_clock }
    pub(crate) fn final_clock(&self) -> &Packet { &self.final_clock }
    pub(crate) fn post_cursor(&self) -> u64 { self.resources.known.post_query.outbound.cursor }
    pub(crate) fn wallet_cursor(&self) -> u64 { self.resources.wallet_query.outbound.cursor }
    pub(crate) fn clock_cursor(&self) -> u64 { self.final_query.outbound.cursor }
}

pub(crate) struct PublicationCheck<'a> {
    actor: &'a mut Actor,
    owner: ActionOwner,
    reply: &'a dyn ReplyLife,
}
impl PublicationCheck<'_> {
    pub(crate) fn recheck(&mut self, publication: &NativePublication) -> Result<(), String> {
        if !self.owner.same(publication.owner()) {
            return Err("Foreign stonedun final publication owner".into());
        }
        if self.reply.is_closed() {
            return Err("Original stonedun publication receiver closed".into());
        }
        self.actor.drain_scope_input().map_err(|error| error.cause.to_string())?;
        if !self.actor.buffer.is_empty() || self.actor.session_nonce != self.owner.nonce()
            || self.actor.sequence != publication.final_clock.sequence
        {
            return Err("Original Actor input changed during stonedun final SQL".into());
        }
        self.owner.check_publication()
    }
}

pub(crate) struct NativeUnsent { owner: ActionOwner }
impl NativeUnsent {
    pub(crate) fn owner(&self) -> &ActionOwner { &self.owner }
    pub(crate) fn check(&self) -> Result<(), String> {
        self.owner.check_original()?;
        if !self.owner.0.handed.load(Ordering::SeqCst)
            || self.owner.0.wire.load(Ordering::SeqCst) != 0
        {
            return Err("Original stonedun write may have been entered".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct ActionReport {
    receipt_pending: bool,
    not_sent_saved: bool,
    wire_started: bool,
    confirmed: bool,
    outcome: Option<StonedunTerminalKind>,
    selected_kind: Option<u8>,
    round: Option<u8>,
    failure: Option<String>,
    skipped: Option<String>,
    disposition: Option<StepDisposition>,
    facts: Option<StepFacts>,
    required_gold: u32,
    completed_state: Option<crate::stonedun::StonedunState>,
    attempt: Option<looping::AttemptEvidence>,
}
impl ActionReport {
    #[cfg(all(test, windows))]
    pub(crate) fn confirmed(&self) -> bool { self.confirmed }
    pub(crate) fn must_stop_run(&self) -> bool {
        self.outcome.is_some_and(StonedunTerminalKind::must_stop_run)
            || self.failure.is_some()
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"stonedun-original-actor-single-attempt",
            "receiptPending":self.receipt_pending,"notSentSaved":self.not_sent_saved,
            "wireStarted":self.wire_started,"confirmed":self.confirmed,
            "outcome":self.outcome,"selectedKind":self.selected_kind,"round":self.round,
            "failure":self.failure,"skipped":self.skipped,
            "disposition":self.disposition,"requiredGold":self.required_gold,
            "attempt":self.attempt,
            "mustStopRun":self.must_stop_run(),"grantsReplay":false
        })
    }
}

#[cfg(all(test, windows))]
pub(in crate::transport) struct ActionMessage {
    invocation: Invocation,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<ActionReport, Error>>,
}
#[cfg(all(test, windows))]
impl ActionMessage {
    pub(in crate::transport) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

impl Current {
    fn check_sealed(&self) -> Result<(), Cause> {
        if self.origin.version.load(Ordering::SeqCst) != self.version
            || self.origin.input_version.load(Ordering::SeqCst) != self.input_version
            || self.origin.closed.load(Ordering::SeqCst)
            || self.origin.diagnostic.get().is_some()
        { return Err(Cause::ScopeChanged); }
        Ok(())
    }
}

impl Session {
    pub(crate) fn begin_stonedun_invocation(
        &self, admission: ReadAdmission, cancel: &CancellationToken,
    ) -> Result<Invocation, Error> {
        if cancel.is_cancelled() { return Err(Error::before(Cause::Cancelled)); }
        admission.check_session(self).map_err(|_| Error::before(Cause::ScopeChanged))?;
        let source = admission.source_context().map_err(|_| Error::before(Cause::ScopeChanged))?;
        admission.check_session(self).map_err(|_| Error::before(Cause::ScopeChanged))?;
        Ok(Invocation(Arc::new(Run {
            id:uuid::Uuid::new_v4(), admission, source,
            funding:OnceLock::new(),
            progress:Mutex::new(Progress { round:0, index:0, stopped:false }),
            busy:AtomicBool::new(false),
            loop_claimed:AtomicBool::new(false),
        })))
    }

    #[cfg(all(test, windows))]
    pub(crate) async fn run_stonedun_single(
        &self, invocation: &Invocation, cancel: &CancellationToken,
    ) -> Result<ActionReport, Error> {
        if invocation.0.loop_claimed.load(Ordering::SeqCst) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        invocation.0.admission.check_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled() { return Err(Error::before(Cause::Cancelled)); }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            _ = self.stop.cancelled() => return Err(Error::before(Cause::Disconnected)),
            sent = self.messages.send(Message::StonedunAction(Box::new(ActionMessage {
                invocation:invocation.clone(), cancel:cancel.clone(), reply,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive.await.unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}

impl ReadState {
    pub(in crate::transport) fn action_enter_write(
        &mut self, command: u16, body: &[u8],
    ) -> Result<(), Failure> {
        let Some(owner) = &self.action else { return Ok(()) };
        if command == owner.proposal().command().id() {
            owner.check_current().map_err(|_| Failure::from(Cause::ScopeChanged))?;
            let expected = Codec::bundled().map_err(|_| Failure::from(Cause::InvalidPacket))?
                .encode(command, &owner.proposal().request_values())
                .map_err(|_| Failure::from(Cause::InvalidPacket))?;
            if body != expected || owner.0.wire.compare_exchange(
                0, 1, Ordering::SeqCst, Ordering::SeqCst,
            ).is_err() {
                return Err(Cause::ScopeChanged.into());
            }
        }
        Ok(())
    }

    pub(in crate::transport) fn action_written(&self, command: u16) -> Result<(), Failure> {
        if let Some(owner) = &self.action {
            if command == owner.proposal().command().id()
                && owner.0.wire.compare_exchange(
                    1, 2, Ordering::SeqCst, Ordering::SeqCst,
                ).is_err()
            {
                return Err(Cause::ScopeChanged.into());
            }
        }
        Ok(())
    }
}

impl Actor {
    pub(in crate::transport) fn stonedun_action_before_send(
        &mut self, command: u16, body: &[u8],
    ) -> Result<Option<crate::accounts::SendPermit>, Failure> {
        let Some(owner) = self.stonedun_reads.action.clone() else { return Ok(None) };
        let admission = &owner.0.invocation.0.admission;
        if command == owner.proposal().command().id() {
            let mut check = ActionCheck { actor:self, owner:owner.clone() };
            check.recheck().map_err(|_| Failure::from(Cause::ScopeChanged))?;
            let (_, saved, account) = admission.original_selection()
                .map_err(|_| Failure::from(Cause::ScopeChanged))?;
            let expected = self.codec.encode(command, &owner.proposal().request_values())
                .map_err(|_| Failure::from(Cause::InvalidPacket))?;
            if body != expected || saved.options().saved_values() != owner.source().options().saved_values() {
                return Err(Cause::ScopeChanged.into());
            }
            let permit = account.send_permit().map_err(|_| Failure::from(Cause::ScopeChanged))?;
            owner.check_current().map_err(|_| Failure::from(Cause::ScopeChanged))?;
            return Ok(Some(permit));
        }
        if matches!(command, 1199 | 10300 | 13030) && body.is_empty()
            && owner.0.wire.load(Ordering::SeqCst) == 2
        {
            if command == 1199 {
                admission.result_clock_precheck(&self.codec, self.session_nonce, self.latest_role.as_ref())
                    .map_err(Failure::from)?;
            } else {
                admission.check_original_result_actor(
                    &self.codec, self.session_nonce, self.latest_role.as_ref(),
                    self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
                ).map_err(Failure::from)?;
            }
            return Ok(None);
        }
        if matches!(command, 20001 | 20028 | 20019 | 20005) && body.is_empty()
            && owner.proposal().command() == StonedunCommand::Challenge
            && owner.0.wire.load(Ordering::SeqCst) == 2
        {
            admission.check_control_actor(
                &self.codec, self.session_nonce, self.latest_role.as_ref(),
                self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
            ).map_err(Failure::from)?;
            return Ok(None);
        }
        Err(Cause::ScopeChanged.into())
    }

    #[cfg(all(test, windows))]
    pub(in crate::transport) async fn stonedun_action_message(
        &mut self, message: ActionMessage,
    ) -> bool {
        let ActionMessage { invocation, cancel, mut reply } = message;
        let result = self.stonedun_single_in_actor(invocation, &cancel, &mut reply).await;
        let fatal = match &result {
            Ok(report) => report.wire_started && !report.confirmed,
            Err(error) => error.outcome != Outcome::NotSent,
        };
        let _ = reply.send(result);
        fatal
    }

    #[cfg(all(test, windows))]
    pub(in crate::transport) async fn stonedun_single_in_actor(
        &mut self, invocation: Invocation, cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ActionReport, Error>>,
    ) -> Result<ActionReport, Error> {
        if invocation.0.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let _busy = Busy(invocation.0.clone());
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        invocation.0.admission.recheck().map_err(|_| Error::before(Cause::ScopeChanged))?;
        invocation.0.source.check_current().map_err(|_| Error::before(Cause::ScopeChanged))?;
        self.stonedun_single_owned(invocation, cancel, reply, None).await
    }

    fn stonedun_advance(&self, invocation: &Invocation, stop: bool) -> Result<(), Error> {
        let mut progress = invocation.0.progress.lock().map_err(|_| Error::before(Cause::ScopeChanged))?;
        progress.stopped |= stop;
        progress.index += 1;
        if progress.index == invocation.0.admission.options().selected_kinds().len() {
            progress.index = 0;
            progress.round = progress.round.checked_add(1).ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        }
        Ok(())
    }

    fn stonedun_before_wallet_unchanged(&self, before: &BeforeRead) -> Result<(), Error> {
        let baseline = &before.0.wallet.baseline;
        let original = state::native(&self.codec, baseline).map_err(Error::before)?;
        let values = |data: &Value| -> Result<(u64,u64,u64), Error> {
            Ok((
                data["gold"].as_u64().ok_or_else(|| Error::before(Cause::InvalidPacket))?,
                data["red_gold"].as_u64().ok_or_else(|| Error::before(Cause::InvalidPacket))?,
                data["coin"].as_u64().ok_or_else(|| Error::before(Cause::InvalidPacket))?,
            ))
        };
        let expected = values(original)?;
        let mut assets = crate::assets::Snapshot::full(baseline.sequence, Some(original.clone()));
        for row in before.0.frames.iter().filter(|row| row.packet.sequence > baseline.sequence) {
            match row.packet.command {
                10302 => assets = crate::assets::Snapshot::full(
                    row.packet.sequence, Some(state::native(&self.codec, &row.packet).map_err(Error::before)?.clone()),
                ),
                10305 => assets.apply(
                    row.packet.sequence, Some(state::native(&self.codec, &row.packet).map_err(Error::before)?),
                ),
                _ => continue,
            }
            if values(assets.data.as_ref().ok_or_else(|| Error::before(Cause::InvalidPacket))?)? != expected {
                return Err(Error::before(Cause::ScopeChanged));
            }
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[path = "stonedun_native_action_tests.rs"]
pub(crate) mod tests;
