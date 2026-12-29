//! A bounded original-Actor loop; every consumed slot reuses the original executor.
use super::*;
use crate::stonedun::{StonedunBlock, StonedunIdle, StonedunState, StonedunStats};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StepDisposition {
    NonConsuming,
    Filtered,
    NotUnlocked,
    RoundCap,
    QuotaUsed,
    NoEligibleStage,
    NeedNativeIdle,
    InCombat,
    Reserved,
    Confirmed,
    ReservationPending,
    ReservationInvalid,
    ReservationChanged,
    ReservationStorage,
}

impl StepDisposition {
    pub(super) fn from_next(next: &StonedunNext) -> Self {
        match next {
            StonedunNext::Idle(StonedunIdle::NonConsuming) => Self::NonConsuming,
            StonedunNext::Idle(StonedunIdle::Filtered) => Self::Filtered,
            StonedunNext::Idle(StonedunIdle::NotUnlocked) => Self::NotUnlocked,
            StonedunNext::Idle(StonedunIdle::RoundCap) => Self::RoundCap,
            StonedunNext::Idle(StonedunIdle::QuotaUsed) => Self::QuotaUsed,
            StonedunNext::Blocked(StonedunBlock::NoEligibleStage) => Self::NoEligibleStage,
            StonedunNext::Blocked(StonedunBlock::NeedNativeIdle) => Self::NeedNativeIdle,
            StonedunNext::Blocked(StonedunBlock::InCombat) => Self::InCombat,
            StonedunNext::Proposal(_) => Self::Reserved,
        }
    }

    pub(super) fn from_reservation(error: crate::economic::Error) -> Self {
        use crate::economic::Error as E;
        match error {
            E::Pending => Self::ReservationPending,
            E::Invalid => Self::ReservationInvalid,
            E::Storage => Self::ReservationStorage,
            E::Changed | E::Proof | E::Confirmed => Self::ReservationChanged,
        }
    }
}

#[derive(Clone)]
pub(super) struct StepFacts {
    state: StonedunState,
    stats: StonedunStats,
    ceiling: u8,
    limits: BTreeMap<u8, u8>,
}

#[derive(Clone)]
pub(super) struct LoopContinuation {
    state: StonedunState,
    level: u32,
    vip: u32,
    ceiling: u8,
    limits: BTreeMap<u8, u8>,
}

impl StepFacts {
    pub(super) fn capture(
        invocation: &Invocation, before: &BeforeRead,
        previous: Option<&LoopContinuation>,
    ) -> Result<Self, Error> {
        if !before.0.admission.same(&invocation.0.admission) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let rules = StonedunRules::bundled().map_err(|_| Error::before(Cause::InvalidPacket))?;
        let options = invocation.0.admission.options();
        let planner = StonedunPlanner::new(rules.clone(), options.clone());
        let ceiling = planner.round_limit(before.stats())
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let mut limits = BTreeMap::new();
        for kind in options.selected_kinds() {
            if before.stats().level() >= rules.activation_level(kind)
                .map_err(|_| Error::before(Cause::InvalidPacket))?
            {
                limits.insert(kind, rules.attempt_limit(kind, before.stats().vip(), options.star_full())
                    .map_err(|_| Error::before(Cause::InvalidPacket))?);
            }
        }
        if let Some(previous) = previous {
            if !before.state().same_state(&previous.state)
                || before.stats().vip() != previous.vip
                || before.stats().level() < previous.level
                || ceiling != previous.ceiling
                || previous.limits.iter().any(|(kind, limit)| limits.get(kind) != Some(limit))
            {
                return Err(Error::before(Cause::ScopeChanged));
            }
        }
        Ok(Self { state:before.state().clone(), stats:before.stats().clone(), ceiling, limits })
    }

    fn continuation(&self) -> LoopContinuation {
        LoopContinuation {
            state:self.state.clone(), level:self.stats.level(), vip:self.stats.vip(),
            ceiling:self.ceiling, limits:self.limits.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum InvocationEnd {
    Preview,
    NoWork,
    ConfiguredLimit,
    NativeQuotaUsed,
    Blocked,
    ReservationBlocked,
    Loss0,
    Loss2,
    Refused,
    Pending,
    Cancelled,
    Failed,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AttemptEvidence {
    pub(super) run_owner: uuid::Uuid,
    pub(super) attempt_owner: uuid::Uuid,
    pub(super) command: u16,
    pub(super) attempt_index: u8,
    pub(super) before_sequence: u64,
    pub(super) after_sequence: Option<u64>,
}

pub(crate) struct InvocationReport {
    admission:ReadAdmission,native_at:i64,
    run: uuid::Uuid,
    steps: Vec<ActionReport>,
    end: InvocationEnd,
    detail: Option<String>,
    failure: Option<Error>,
    unresolved: bool,
    confirmed: u32,
    swept: u32,
    battles: u32,
    paid: u32,
    spent: u32,
    per_kind: BTreeMap<u8, u32>,
    blocked: BTreeSet<u8>,
    remaining: BTreeSet<u8>,
    round: u8,
    index: usize,
    preview: Option<Value>,
}

impl InvocationReport {
    fn new(invocation: &Invocation) -> Self {
        Self {
            admission:invocation.0.admission.clone(),native_at:0,run:invocation.0.id, steps:Vec::new(), end:InvocationEnd::NoWork,
            detail:None, failure:None, unresolved:false,
            confirmed:0, swept:0, battles:0, paid:0, spent:0,
            per_kind:BTreeMap::new(), blocked:BTreeSet::new(), remaining:BTreeSet::new(),
            round:0, index:0, preview:None,
        }
    }
    pub(crate) fn confirmed_count(&self) -> u32 { self.confirmed }
    pub(crate) fn unresolved(&self) -> bool { self.unresolved }
    pub(crate) fn end(&self) -> InvocationEnd { self.end }
    pub(crate) fn halts_batch_tail(&self) -> bool {
        self.unresolved || matches!(
            self.end,
            InvocationEnd::Blocked | InvocationEnd::ReservationBlocked
                | InvocationEnd::Loss0 | InvocationEnd::Loss2
                | InvocationEnd::Refused | InvocationEnd::Pending | InvocationEnd::Cancelled
                | InvocationEnd::Failed
        )
    }
    pub(crate) fn has_remaining(&self) -> bool { !self.remaining.is_empty() }
    pub(crate) fn quota_already_used(&self) -> bool {
        if self.end != InvocationEnd::NoWork || self.unresolved || self.has_remaining()
            || !self.blocked.is_empty() || self.confirmed != 0 || self.failure.is_some()
            || self.steps.iter().any(|s| s.wire_started || s.receipt_pending || s.failure.is_some())
        {
            return false;
        }
        let Some(facts) = self.steps.first().and_then(|s| s.facts.as_ref()) else {return false};
        facts.ceiling > 0 && !facts.limits.is_empty() && facts.limits.iter().all(|(&kind,&limit)| {
            limit > 0 && facts.state.used(kind).is_some_and(|used| used >= limit)
        })
    }
    pub(crate) fn daily_quota_satisfied(&self) -> bool {
        self.admission.complete_daily_step().is_some() && self.quota_already_used()
    }
    pub(crate) fn detail(&self) -> String {
        self.detail.clone().unwrap_or_else(|| format!(
            "Daily dungeons: {} confirmed, {} paid, {} diamonds; {:?}",
            self.confirmed, self.paid, self.spent, self.end,
        ))
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"stonedun-original-full-invocation","runOwner":self.run,
            "end":self.end,"confirmed":self.confirmed,"swept":self.swept,
            "battles":self.battles,"paid":self.paid,"spentGold":self.spent,
            "perKind":self.per_kind,"blocked":self.blocked,"remainingKinds":self.remaining,
            "round":self.round,"index":self.index,"unresolved":self.unresolved,
            "failure":self.failure.as_ref().map(ToString::to_string),
            "detail":self.detail,"preview":self.preview,
            "steps":self.steps.iter().map(ActionReport::evidence).collect::<Vec<_>>(),
            "grantsReplay":false,"resumableOwnerEstablished":false,
        })
    }
    fn fail(&mut self, error: Error) {
        self.end = if error.cause == Cause::Cancelled {
            InvocationEnd::Cancelled
        } else if error.outcome == Outcome::UnknownWrite {
            self.unresolved = true;
            InvocationEnd::Pending
        } else { InvocationEnd::Failed };
        self.detail = Some(error.to_string());
        self.failure = Some(error);
    }
    fn retain(&mut self, action: ActionReport) -> Result<(), Error> {
        self.unresolved |= action.receipt_pending || action.wire_started && !action.confirmed;
        let retained = (|| {
            if action.confirmed {
                self.confirmed = self.confirmed.checked_add(1)
                    .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
                let kind = action.selected_kind.ok_or_else(|| Error::before(Cause::ScopeChanged))?;
                let outcome = action.outcome.ok_or_else(|| Error::before(Cause::ScopeChanged))?;
                *self.per_kind.entry(kind).or_default() += 1;
                match outcome {
                    StonedunTerminalKind::Sweep => self.swept += 1,
                    StonedunTerminalKind::Win | StonedunTerminalKind::Loss0
                        | StonedunTerminalKind::Loss2 => self.battles += 1,
                }
                if action.required_gold != 0 {
                    if action.required_gold != 100 || kind != 6 || outcome != StonedunTerminalKind::Sweep {
                        return Err(Error::before(Cause::ScopeChanged));
                    }
                    self.paid += 1;
                    self.spent = self.spent.checked_add(action.required_gold)
                        .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
                }
            }
            Ok(())
        })();
        // An adapter failure must not discard an already-held original result.
        self.steps.push(action);
        retained
    }
    fn fatal(&self) -> bool {
        self.steps.iter().any(|step| step.wire_started && !step.confirmed)
            || self.failure.as_ref().is_some_and(|error| error.outcome != Outcome::NotSent)
    }
}

pub(in crate::transport) struct InvocationMessage {
    invocation: Invocation,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<InvocationReport, Error>>,
}
impl InvocationMessage {
    pub(in crate::transport) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

impl Session {
    pub(crate) async fn run_stonedun_invocation(
        &self, invocation: Invocation, cancel: &CancellationToken,
    ) -> Result<InvocationReport, Error> {
        if invocation.0.loop_claimed.load(Ordering::SeqCst) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        invocation.0.admission.check_session(self).map_err(|_| Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled() { return Err(Error::before(Cause::Cancelled)); }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            _ = self.stop.cancelled() => return Err(Error::before(Cause::Disconnected)),
            sent = self.messages.send(Message::StonedunInvocation(Box::new(InvocationMessage {
                invocation, cancel:cancel.clone(), reply,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive.await.unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}

impl Actor {
    pub(in crate::transport) async fn stonedun_invocation_message(
        &mut self, message: InvocationMessage,
    ) -> bool {
        let InvocationMessage { invocation, cancel, mut reply } = message;
        let result = self.stonedun_invocation_in_actor(invocation, &cancel, &mut reply).await;
        let fatal = match &result {
            Ok(report) => report.fatal(),
            Err(error) => error.outcome != Outcome::NotSent,
        };
        let _ = reply.send(result);
        fatal
    }

    pub(super) async fn stonedun_invocation_in_actor(
        &mut self, invocation: Invocation, cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<InvocationReport, Error>>,
    ) -> Result<InvocationReport, Error> {
        if invocation.0.loop_claimed.compare_exchange(
            false, true, Ordering::SeqCst, Ordering::SeqCst,
        ).is_err() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        {
            let progress = invocation.0.progress.lock().map_err(|_| Error::before(Cause::ScopeChanged))?;
            if progress.round != 0 || progress.index != 0 || progress.stopped {
                return Err(Error::before(Cause::ScopeChanged));
            }
        }
        let mut report = InvocationReport::new(&invocation);
        let result = Box::pin(self.stonedun_invocation_rounds(
            &invocation, cancel, reply, &mut report,
        )).await;
        if let Err(error) = result { report.fail(error); }
        if let Ok(mut progress) = invocation.0.progress.lock() {
            report.round = progress.round;
            report.index = progress.index;
            progress.stopped = true;
        } else {
            report.fail(Error::before(Cause::ScopeChanged));
        }
        report.native_at=self.native_clock.as_ref().and_then(|clock|clock.server_time()).unwrap_or(0);
        Ok(report)
    }

    fn stonedun_loop_check(
        &self, invocation: &Invocation, cancel: &CancellationToken, closed: bool,
    ) -> Result<(), Error> {
        if cancel.is_cancelled() || closed || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        #[cfg(test)]
        let started = Instant::now();
        let current = invocation.0.admission.recheck().map_err(|_| Error::before(Cause::ScopeChanged));
        #[cfg(test)]
        invocation.diagnose_phase40("loop-current", started, &current);
        current?;
        self.stonedun_loop_owner(invocation)
    }

    fn stonedun_loop_owner(&self, invocation: &Invocation) -> Result<(), Error> {
        #[cfg(test)]
        let started = Instant::now();
        let source = invocation.0.admission.require_source(&invocation.0.source)
            .map_err(|_| Error::before(Cause::ScopeChanged));
        #[cfg(test)]
        invocation.diagnose_phase40("loop-source", started, &source);
        source?;
        if self.session_nonce != invocation.0.admission.nonce() {
            let refusal = Err(Error::before(Cause::ScopeChanged));
            #[cfg(test)]
            invocation.diagnose_phase40::<()>("loop-nonce", Instant::now(), &refusal);
            return refusal;
        }
        if Instant::now() >= invocation.0.admission.deadline().map_err(Error::before)? {
            let refusal = Err(Error::before(Cause::ScopeChanged));
            #[cfg(test)]
            invocation.diagnose_phase40::<()>("loop-deadline", Instant::now(), &refusal);
            return refusal;
        }
        Ok(())
    }

    async fn stonedun_invocation_rounds(
        &mut self, invocation: &Invocation, cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<InvocationReport, Error>>,
        report: &mut InvocationReport,
    ) -> Result<(), Error> {
        self.stonedun_loop_check(invocation, cancel, reply.is_closed())?;
        let options = invocation.0.admission.options().clone();
        let kinds = options.selected_kinds();
        report.remaining.extend(kinds.iter().copied());
        if options.non_consuming() {
            let (mut before_reply, _receive) = oneshot::channel();
            let before = tokio::select! {
                biased;
                _ = reply.closed() => return Err(Error::before(Cause::Cancelled)),
                observed = Box::pin(self.stonedun_before(
                    invocation.0.admission.clone(), cancel, &mut before_reply,
                )) => observed?,
            };
            report.preview = Some(before.evidence());
            report.remaining.clear();
            report.end = InvocationEnd::Preview;
            return Ok(());
        }
        let mut continuation: Option<LoopContinuation> = None;
        let mut visited = 0u16;
        let mut round_confirmed = 0u32;
        loop {
            // Routing only moves a private cursor. A consuming step reopens its
            // original settings and account in stonedun_single_for_invocation.
            if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
                return Err(Error::before(Cause::Cancelled));
            }
            invocation.0.admission.check_live().map_err(|_| Error::before(Cause::ScopeChanged))?;
            self.stonedun_loop_owner(invocation)?;
            let (kind, round) = {
                let progress = invocation.0.progress.lock().map_err(|_| Error::before(Cause::ScopeChanged))?;
                if progress.stopped {
                    return Err(Error::before(Cause::ScopeChanged));
                }
                (*kinds.get(progress.index).ok_or_else(|| Error::before(Cause::ScopeChanged))?, progress.round)
            };
            if let Some(previous) = &continuation {
                if round >= previous.ceiling {
                    report.end = if report.blocked.is_empty() {
                        if report.confirmed == 0 { InvocationEnd::NoWork }
                        else { InvocationEnd::ConfiguredLimit }
                    } else { InvocationEnd::Blocked };
                    break;
                }
            }
            if visited >= 72 { return Err(Error::before(Cause::ScopeChanged)); }
            visited += 1;
            let skip = continuation.as_ref().and_then(|previous| {
                if !previous.limits.contains_key(&kind) { Some(StepDisposition::NotUnlocked) }
                else if report.blocked.contains(&kind) { Some(StepDisposition::NoEligibleStage) }
                else if round >= options.max_sweep() && !(kind == 6 && options.star_full()) {
                    Some(StepDisposition::RoundCap)
                } else if previous.state.used(kind).is_some_and(|used| {
                    previous.limits.get(&kind).is_some_and(|limit| used >= *limit)
                }) { Some(StepDisposition::QuotaUsed) }
                else { None }
            });
            let action = if let Some(disposition) = skip {
                self.stonedun_advance(invocation, false)?;
                ActionReport {
                    selected_kind:Some(kind), round:Some(round),
                    disposition:Some(disposition),
                    skipped:Some(format!("{disposition:?}")),
                    ..ActionReport::default()
                }
            } else {
                Box::pin(self.stonedun_single_for_invocation(
                    invocation.clone(), cancel, reply, continuation.as_ref(),
                )).await?
            };
            if continuation.is_none() {
                continuation = action.facts.as_ref().map(StepFacts::continuation);
            }
            let completed = action.completed_state.clone();
            let disposition = action.disposition;
            let loss = action.outcome.filter(|outcome| outcome.must_stop_run());
            let failure = action.failure.clone();
            let unresolved = action.receipt_pending || action.wire_started && !action.confirmed;
            let confirmed = action.confirmed;
            report.retain(action)?;
            if confirmed {
                let after = completed
                    .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
                if let Some(previous) = &mut continuation { previous.state = after; }
                else { return Err(Error::before(Cause::ScopeChanged)); }
                round_confirmed += 1;
            }
            if loss.is_some() {
                report.end = if loss == Some(StonedunTerminalKind::Loss0) {
                    InvocationEnd::Loss0
                } else { InvocationEnd::Loss2 };
                break;
            }
            if unresolved {
                report.unresolved = true;
                report.end = InvocationEnd::Pending;
                report.detail = failure;
                break;
            }
            if let Some(detail) = failure {
                report.end = if disposition == Some(StepDisposition::ReservationInvalid) {
                    InvocationEnd::ReservationBlocked
                } else { InvocationEnd::Refused };
                report.detail = Some(detail);
                break;
            }
            if disposition == Some(StepDisposition::NoEligibleStage) {
                report.blocked.insert(kind);
            } else if matches!(disposition, Some(StepDisposition::NeedNativeIdle | StepDisposition::InCombat)) {
                report.blocked.insert(kind);
                report.end = InvocationEnd::Blocked;
                break;
            }
            let previous = continuation.as_ref().ok_or_else(|| Error::before(Cause::ScopeChanged))?;
            report.remaining = kinds.iter().copied().filter(|kind| {
                report.blocked.contains(kind) || previous.limits.get(kind).is_some_and(|limit| {
                    previous.state.used(*kind).is_none_or(|used| used < *limit)
                })
            }).collect();
            if report.remaining.is_empty() {
                report.end = if report.confirmed == 0 { InvocationEnd::NoWork }
                    else { InvocationEnd::NativeQuotaUsed };
                break;
            }
            let advanced_round = invocation.0.progress.lock()
                .map_err(|_| Error::before(Cause::ScopeChanged))?.round;
            if advanced_round != round {
                if round_confirmed == 0 {
                    report.end = if report.blocked.is_empty() { InvocationEnd::NoWork }
                        else { InvocationEnd::Blocked };
                    break;
                }
                round_confirmed = 0;
            }
            if !confirmed && continuation.as_ref().is_some_and(|previous| previous.ceiling == 0) {
                report.end = InvocationEnd::Preview;
                break;
            }
        }
        if matches!(report.end, InvocationEnd::NoWork | InvocationEnd::ConfiguredLimit | InvocationEnd::NativeQuotaUsed) {
            self.stonedun_loop_check(invocation, cancel, reply.is_closed())?;
        }
        if matches!(report.end, InvocationEnd::ConfiguredLimit | InvocationEnd::NativeQuotaUsed) {
            report.remaining = report.blocked.clone();
        }
        Ok(())
    }
}
#[path="stonedun_daily.rs"]pub(crate) mod daily;
