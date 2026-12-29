//! The original single-attempt body, shared by its old facade and the full loop.
use super::*;

impl Actor {
    pub(super) async fn stonedun_single_for_invocation(
        &mut self, invocation: Invocation, cancel: &CancellationToken,
        reply: &mut dyn ReplyLife, previous: Option<&LoopContinuation>,
    ) -> Result<ActionReport, Error> {
        if invocation.0.busy.compare_exchange(
            false, true, Ordering::SeqCst, Ordering::SeqCst,
        ).is_err() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let _busy = Busy(invocation.0.clone());
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        #[cfg(test)]
        let started = Instant::now();
        let current = invocation.0.admission.recheck().map_err(|_| Error::before(Cause::ScopeChanged));
        #[cfg(test)]
        invocation.diagnose_phase40("single-current", started, &current);
        current?;
        #[cfg(test)]
        let started = Instant::now();
        let source = invocation.0.admission.require_source(&invocation.0.source)
            .map_err(|_| Error::before(Cause::ScopeChanged));
        #[cfg(test)]
        invocation.diagnose_phase40("single-source", started, &source);
        source?;
        self.stonedun_single_owned(invocation, cancel, reply, previous).await
    }

    pub(super) async fn stonedun_single_owned(
        &mut self, invocation: Invocation, cancel: &CancellationToken,
        reply: &mut dyn ReplyLife, previous: Option<&LoopContinuation>,
    ) -> Result<ActionReport, Error> {
        let kinds = invocation.0.admission.options().selected_kinds();
        let (kind, round) = {
            let progress = invocation.0.progress.lock().map_err(|_| Error::before(Cause::ScopeChanged))?;
            if progress.stopped || kinds.is_empty() {
                return Err(Error::before(Cause::ScopeChanged));
            }
            (*kinds.get(progress.index).ok_or_else(|| Error::before(Cause::ScopeChanged))?, progress.round)
        };
        let (mut before_reply, _before_receive) = oneshot::channel();
        #[cfg(test)]
        let started = Instant::now();
        let before = tokio::select! {
            biased;
            _ = reply.closed() => return Err(Error::before(Cause::Cancelled)),
            result = Box::pin(self.stonedun_before(
                invocation.0.admission.clone(), cancel, &mut before_reply,
            )) => result,
        };
        #[cfg(test)]
        invocation.diagnose_phase40("single-before", started, &before);
        let before = before?;
        #[cfg(test)]
        let started = Instant::now();
        let facts = StepFacts::capture(&invocation, &before, previous);
        #[cfg(test)]
        invocation.diagnose_phase40("single-facts", started, &facts);
        let facts = facts?;
        let combat = before.0.combat_packet.as_ref().map(|packet| {
            StonedunCombatState::from_packet(&self.codec, packet)
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))
        }).transpose()?;
        let planner = StonedunPlanner::new(
            StonedunRules::bundled().map_err(|_| Error::before(Cause::InvalidPacket))?,
            invocation.0.admission.options().clone(),
        );
        let next = planner.plan_kind(&before.0.state, &before.0.stats, combat.as_ref(), kind, round)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        let proposal = match next {
            StonedunNext::Proposal(proposal) => *proposal,
            idle => {
                self.stonedun_advance(&invocation, false)?;
                return Ok(ActionReport {
                    selected_kind:Some(kind), round:Some(round),
                    disposition:Some(StepDisposition::from_next(&idle)), facts:Some(facts),
                    skipped:Some(format!("{idle:?}")), ..ActionReport::default()
                });
            }
        };
        self.stonedun_before_wallet_unchanged(&before)?;
        if invocation.0.admission.complete_daily_step().is_some() &&
            invocation.0.admission.deadline().map_err(Error::before)?.saturating_duration_since(Instant::now())<Duration::from_secs(15) {
            return Ok(ActionReport{selected_kind:Some(kind),round:Some(round),facts:Some(facts),
                failure:Some("副本执行时间不足以核对下一场，已保留进度".into()),..ActionReport::default()});
        }
        let funding = if proposal.required_gold() != 0 {
            #[cfg(test)]
            let started = Instant::now();
            let funding = invocation.original_funding()
                .map_err(|_| Error::before(Cause::ScopeChanged));
            #[cfg(test)]
            invocation.diagnose_phase40("single-funding", started, &funding);
            Some(funding?)
        } else { None };
        #[cfg(test)]
        let started = Instant::now();
        let control = invocation.0.admission.check_control_actor(
            &self.codec, self.session_nonce, self.latest_role.as_ref(),
            self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
        ).map_err(Error::before);
        #[cfg(test)]
        invocation.diagnose_phase40("single-control", started, &control);
        let (control, _) = control?;
        let owner = ActionOwner(Arc::new(ActionOrigin {
            invocation:invocation.clone(), before, proposal, control, funding,
            attempt:uuid::Uuid::new_v4(), handed:AtomicBool::new(false),
            wire:AtomicU8::new(0), publication:Mutex::new(None), completed:Mutex::new(None),
        }));
        #[cfg(all(test, windows))]
        tests::action_boundary(self, &owner, "owner");
        let mut report = ActionReport {
            selected_kind:Some(kind), round:Some(round),
            disposition:Some(StepDisposition::Reserved), facts:Some(facts),
            required_gold:owner.proposal().required_gold(),
            attempt:Some(looping::AttemptEvidence {
                run_owner:owner.run_id(), attempt_owner:owner.attempt_id(),
                command:owner.proposal().command().id(),
                attempt_index:owner.proposal().attempt_index(),
                before_sequence:owner.0.before.cursor(), after_sequence:None,
            }),
            ..ActionReport::default()
        };
        #[cfg(test)]
        let started = Instant::now();
        let journal = Journal::for_role(
            &owner.journal_path(), owner.source().identity(),
            owner.source().role().rid, &owner.source().role().server_id,
        ).map_err(|_| Error::before(Cause::ScopeChanged));
        #[cfg(test)]
        invocation.diagnose_phase40("single-journal", started, &journal);
        let journal = journal?;
        let mut check = ActionCheck { actor:self, owner:owner.clone() };
        #[cfg(test)]
        let reservation_started = std::time::Instant::now();
        let reservation = journal.reserve_original_stonedun(&mut check);
        #[cfg(test)]
        eprintln!("[stonedun-reservation51] run={} elapsed_us={} error={:?}",
            invocation.0.id, reservation_started.elapsed().as_micros(), reservation.as_ref().err());
        let mut permit = match reservation {
            Ok(permit) => permit,
            Err(error) => {
                report.disposition = Some(StepDisposition::from_reservation(error));
                report.failure = Some(error.to_string());
                report.receipt_pending = matches!(
                    error, crate::economic::Error::Pending | crate::economic::Error::Storage,
                ) || journal.stonedun_pending().map(|rows| !rows.is_empty()).unwrap_or(true);
                if let Ok(mut progress) = invocation.0.progress.lock() {
                    progress.stopped = true;
                }
                return Ok(report);
            }
        };
        report.receipt_pending = true;
        #[cfg(test)]
        let started = Instant::now();
        let result = self.stonedun_execute_owned(&owner, &mut permit, cancel, reply).await;
        #[cfg(test)]
        invocation.diagnose_phase40("single-execute", started, &result);
        report.wire_started = owner.0.wire.load(Ordering::SeqCst) != 0;
        match result {
            Ok(outcome) => {
                report.confirmed = true;
                report.receipt_pending = false;
                report.outcome = Some(outcome);
                report.disposition = Some(StepDisposition::Confirmed);
                let completed = owner.0.completed.lock().ok().and_then(|state| state.clone());
                if let Some((state, sequence)) = completed {
                    report.completed_state = Some(state);
                    if let Some(attempt) = &mut report.attempt {
                        attempt.after_sequence = Some(sequence);
                    }
                } else {
                    report.failure = Some("Original terminal post-state custody is unavailable".into());
                }
                if let Err(error) = self.stonedun_advance(&invocation, outcome.must_stop_run()) {
                    report.failure = Some(error.to_string());
                }
            }
            Err(error) => {
                report.failure = Some(error.to_string());
                if owner.0.handed.load(Ordering::SeqCst)
                    && owner.0.wire.load(Ordering::SeqCst) == 0
                {
                    let unsent = NativeUnsent { owner:owner.clone() };
                    if permit.finish_original_unsent(&unsent).is_ok() {
                        report.not_sent_saved = true;
                        report.receipt_pending = false;
                    }
                }
                if let Ok(mut progress) = invocation.0.progress.lock() { progress.stopped = true; }
                report.receipt_pending = permit.original_receipt_pending().unwrap_or(true);
            }
        }
        self.stonedun_reads.action = None;
        self.stonedun_release_original_collector();
        Ok(report)
    }
}
