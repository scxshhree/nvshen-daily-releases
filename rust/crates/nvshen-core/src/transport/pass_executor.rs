//! One exclusive Actor message owns the complete bounded four-family run.
use super::battlepass_observation::{PassObservation, ReadSelection};
use super::*;
use crate::{
    battlepass,
    economic::battlepass::PassPermit,
    economic_callers::battlepass::executor::RunAdmission,
    free_rewards::{Kind, Observation, ObservationState, ResultSummary},
    pass_receipt_model::{self as stored, Identity, Intent},
    transport::pass_receipts::{DebitProof, NativeStep, NativeTarget, StateProof},
};

pub(super) struct PassMessage {
    admission: RunAdmission,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<ResultSummary, Error>>,
    daily_reply:Option<oneshot::Sender<Result<DailyBattlepassRunV8,Error>>>,
    composite_reply:Option<oneshot::Sender<CompositePassRun>>,
}

impl PassMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

struct RunError {
    transport: Error,
    detail: String,
}

impl RunError {
    fn local(detail: impl ToString, handed: bool) -> Self {
        Self {
            transport: if handed {
                Error::after(Cause::ScopeChanged, Effect::Mutation)
            } else {
                Error::before(Cause::ScopeChanged)
            },
            detail: detail.to_string(),
        }
    }
}

impl From<Error> for RunError {
    fn from(transport: Error) -> Self {
        Self {
            detail: transport.to_string(),
            transport,
        }
    }
}

#[derive(Default)]
struct Counts {
    composite_closed:Vec<crate::economic::battlepass::CompositePassTerminal>,
    composite_remaining:usize,
    unlocks: usize,
    spent: u64,
    income: u64,
    handed: usize,
    pending: bool,
    daily:Option<daily_v8::DailyPassProgressV8>,
}

impl Session {
    pub(crate) async fn run_battlepass(
        &self,
        admission: RunAdmission,
        cancel: &CancellationToken,
    ) -> Result<ResultSummary, String> {
        admission.recheck()?;
        admission.queries()?;
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled).to_string());
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected).to_string());
        }
        let effect = if admission.options().preview() {
            Effect::ReadOnly
        } else {
            Effect::Mutation
        };
        let (reply, received) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled).to_string()),
            sent = self.messages.send(Message::Battlepass(Box::new(PassMessage {
                admission, cancel: cancel.clone(), reply,daily_reply:None,composite_reply:None,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected).to_string())?,
        }
        // After queue acceptance, the Actor must finish custody of every already-known fact.
        received
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, effect)))
            .map_err(|error| error.to_string())
    }
}

impl Actor {
    fn pass_run_check(
        &mut self,
        admission: &RunAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<(), RunError> {
        if cancel.is_cancelled() || self.stop.is_cancelled() || abandoned {
            return Err(Error::before(Cause::Cancelled).into());
        }
        self.drain_scope_input()
            .map_err(|failure| RunError::from(Error::before(failure.cause)))?;
        admission
            .actor_guard(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
            )
            .map_err(|detail| RunError::local(detail, false))?;
        Ok(())
    }

    async fn pass_run_observe(
        &mut self,
        admission: &RunAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<PassObservation, RunError> {
        self.pass_run_check(admission, cancel, abandoned)?;
        let selection = match admission
            .queries()
            .map_err(|detail| RunError::local(detail, false))?
        {
            [29620] => ReadSelection::MemeOnly,
            [29331] => ReadSelection::NativeHoliday,
            [24952, 29331, 29620, 25219] => ReadSelection::All,
            _ => {
                return Err(RunError::local(
                    "Unsupported original pass read scope",
                    false,
                ))
            }
        };
        if let Some(step)=admission.daily_v8(){self.observe_battlepass_complete_v8(admission.scope(),selection,cancel,step.clone()).await.map_err(Into::into)}
        else{self.observe_battlepass(admission.scope(),selection,cancel).await.map_err(Into::into)}
    }

    #[allow(clippy::too_many_arguments)]
    async fn pass_run_step(
        &mut self,
        target: &NativeTarget,
        permit: &mut PassPermit,
        step: &NativeStep,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<ResultSummary, Error>>,
        result: &mut ResultSummary,
        counts: &mut Counts,
    ) -> Result<StateProof, RunError> {
        if reply.is_closed() {
            return Err(Error::before(Cause::Cancelled).into());
        }
        let action = target
            .stored()
            .target_for(step.fact(), step.index())
            .map_err(|detail| RunError::local(detail, false))?;
        let command = action.command();
        let body = self
            .codec
            .encode(command, action.values())
            .map_err(|_| RunError::from(Error::before(Cause::InvalidPacket)))?;
        #[cfg(all(test, windows))]
        tests::checkpoint(self, tests::Checkpoint::BeforeWire, cancel);
        // A still-valid reservation may refresh its clock before wire custody.
        // Expired context, original deadlines and already-handed work cannot renew.
        self.pass_receipt_moment(target, cancel)
            .map_err(|detail| RunError::local(detail, false))?;
        self.observe_native_clock_with_reuse(cancel, NativeClockUse::MutationPreparation, false)
            .await?;
        let wire = self
            .pass_receipt_wire(target, step, cancel)
            .map_err(|detail| RunError::local(detail, false))?;
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("executor-before-handoff",&body);}
        let owner = permit
            .handoff(wire)
            .map_err(|error| RunError::local(error, true))?;
        counts.handed += 1;
        #[cfg(all(test, windows))]
        tests::checkpoint(self, tests::Checkpoint::AfterHandoff, cancel);
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("executor-before-receipt-begin",&body);}
        self.pass_receipt_begin(owner, target, step, cancel)
            .map_err(|detail| RunError::local(detail, true))?;
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("executor-after-receipt-begin",&body);}
        let spec = RequestSpec {
            command,
            expected: command,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        let stop = self.stop.clone();
        let sent = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(), Effect::Mutation,
            )),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled, Effect::Mutation,
            )),
            outcome = tokio::time::timeout(
                spec.timeout, self.perform(command, &body, command, None),
            ) => match outcome {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::Mutation)),
                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        #[cfg(all(test,windows))]if command==25231{self.pass_boundary_diag_r2("executor-perform-returned",&body);if let Err(ref failure)=sent{eprintln!("PASS_BOUNDARY_R2 perform_failure={failure:?}");}}
        let sent = self.terminal_result(ClosePhase::GuardedRequest, spec, sent);
        #[cfg(all(test, windows))]
        if sent.is_ok() {
            tests::checkpoint(self, tests::Checkpoint::AfterAckReceive, cancel);
        }
        // Extract and save even if a later cancellation won the transport result.
        let known = self.pass_receipt_ack(target, cancel);
        let ack = match known {
            Ok(proof) => {
                permit
                    .record_ack(&proof)
                    .map_err(|error| RunError::local(error, true))?;
                #[cfg(all(test, windows))]
                tests::checkpoint(self, tests::Checkpoint::AfterAck, cancel);
                proof
            }
            Err(detail) => {
                return match sent {
                    Err(error) => Err(error.into()),
                    Ok(_) => Err(RunError::local(detail, true)),
                };
            }
        };
        let packet = sent.map_err(RunError::from)?;
        if packet.sequence != ack.ack().sequence || packet.command != command {
            return Err(RunError::local(
                "Native ACK did not match the retained receipt",
                true,
            ));
        }
        battlepass::confirmed_ack(command, &ack.ack().data)
            .map_err(|detail| RunError::local(detail, true))?;
        // This method alone starts the independent fixed state read.
        let state = self
            .pass_receipt_confirm_state(target, cancel)
            .await
            .map_err(|detail| RunError::local(detail, true))?;
        let previous_confirmed=permit.progress().confirmed_claims(target.stored());
        if let Err(error)=permit.record_state(&state){
            if let Some(step)=target.admission().daily_v8(){
                if let Ok(confirmed)=permit.confirmed_daily_prefix_v8(step){if let Some(delta)=confirmed.checked_sub(previous_confirmed){result.done=result.done.checked_add(delta).ok_or_else(||RunError::local("Confirmed pass count overflow",true))?;}}
            }return Err(RunError::local(error,true));
        }
        if !matches!(command, 29332 | 29621) {
            result.done = result
                .done
                .checked_add(1)
                .ok_or_else(|| RunError::local("Confirmed pass count overflow", true))?;
        }
        result.evidence.push(json!({
            "passStepConfirmed": true, "query": target.stored().query,
            "command": command, "step": step.index(), "receipt": permit.evidence(),
        }));
        #[cfg(all(test, windows))]
        tests::checkpoint(self, tests::Checkpoint::AfterState, cancel);
        Ok(state)
    }

    #[allow(clippy::too_many_arguments)]
    async fn pass_run_recipe(
        &mut self,
        admission: &RunAdmission,
        target: &NativeTarget,
        permit: &mut PassPermit,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<ResultSummary, Error>>,
        result: &mut ResultSummary,
        counts: &mut Counts,
    ) -> Result<(), RunError> {
        let mut step = self
            .pass_receipt_first(target, cancel)
            .map_err(|detail| RunError::local(detail, false))?;
        let mut debit: Option<DebitProof> = None;
        loop {
            let state = self
                .pass_run_step(target, permit, &step, cancel, reply, result, counts)
                .await?;
            let needs_debit = target.stored().recipe.cost > 0 && step.index() == 0;
            let has_next = step.index() + 1 < target.stored().recipe.actions.len();
            let managed = matches!(target.stored().query, 29331 | 29620);
            if !managed {
                let complete = self
                    .pass_receipt_complete_earned(
                        target,
                        permit.id(),
                        permit.progress(),
                        &state,
                        cancel,
                    )
                    .map_err(|detail| RunError::local(detail, true))?;
                permit
                    .complete(&complete)
                    .map_err(|error| RunError::local(error, true))?;
                #[cfg(all(test, windows))]
                tests::checkpoint(self, tests::Checkpoint::BeforeClose, cancel);
                let close = self
                    .pass_receipt_close(target, permit.id(), permit.progress(), None, cancel)
                    .map_err(|detail| RunError::local(detail, true))?;
                permit
                    .close_after_native_check(close)
                    .map_err(|error| RunError::local(error, true))?;
                if target.admission().composite_stage().is_some(){counts.composite_closed.push(permit.composite_terminal().map_err(|error|RunError::local(error,true))?);}
                #[cfg(all(test, windows))]
                tests::checkpoint(self, tests::Checkpoint::AfterClose, cancel);
                return Ok(());
            }
            let observed = self
                .pass_run_observe(admission, cancel, reply.is_closed())
                .await?;
            if needs_debit {
                let proof = self
                    .pass_receipt_debit(target, &state, &observed, cancel)
                    .map_err(|detail| RunError::local(detail, true))?;
                permit
                    .record_debit(&proof)
                    .map_err(|error| RunError::local(error, true))?;
                counts.unlocks += 1;
                counts.spent = counts
                    .spent
                    .checked_add(u64::from(target.stored().recipe.cost))
                    .ok_or_else(|| RunError::local("Confirmed pass spending overflow", true))?;
                debit = Some(proof);
                result
                    .evidence
                    .push(json!({"passDebitConfirmed": permit.evidence()}));
            }
            if has_next {
                // The next step binds the state received after the previous ACK/resource reads.
                step = self
                    .pass_receipt_next(target, permit.progress(), observed, cancel)
                    .map_err(|detail| RunError::local(detail, true))?;
                permit
                    .reserve_next(&step)
                    .map_err(|error| RunError::local(error, true))?;
                continue;
            }
            let complete = self
                .pass_receipt_complete_managed(
                    target,
                    permit.id(),
                    permit.progress(),
                    debit.as_ref(),
                    &observed,
                    cancel,
                )
                .map_err(|detail| RunError::local(detail, true))?;
            permit
                .complete(&complete)
                .map_err(|error| RunError::local(error, true))?;
            counts.income = counts
                .income
                .checked_add(permit.progress().income(target.stored()))
                .ok_or_else(|| RunError::local("Confirmed pass return overflow", true))?;
            result
                .evidence
                .push(json!({"passDeliveryConfirmed": permit.evidence()}));
            #[cfg(all(test, windows))]
            tests::checkpoint(self, tests::Checkpoint::BeforeClose, cancel);
            let close = self
                .pass_receipt_close(
                    target,
                    permit.id(),
                    permit.progress(),
                    Some(&observed),
                    cancel,
                )
                .map_err(|detail| RunError::local(detail, true))?;
            permit
                .close_after_native_check(close)
                .map_err(|error| RunError::local(error, true))?;
            if target.admission().composite_stage().is_some(){counts.composite_closed.push(permit.composite_terminal().map_err(|error|RunError::local(error,true))?);}
            #[cfg(all(test, windows))]
            tests::checkpoint(self, tests::Checkpoint::AfterClose, cancel);
            return Ok(());
        }
    }

    async fn pass_run(
        &mut self,
        admission: &RunAdmission,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<ResultSummary, Error>>,
        result: &mut ResultSummary,
        counts: &mut Counts,
    ) -> Result<(), RunError> {
        let options = admission.options().clone();
        let queries = admission
            .queries()
            .map_err(|detail| RunError::local(detail, false))?;
        let (rules, _) = stored::rules().map_err(|detail| RunError::local(detail, false))?;
        result.evidence.push(json!({
            "kind": "battlepass", "checkedQueries": queries,
            "previewOnly": options.preview(), "original": admission.evidence()
                .map_err(|detail| RunError::local(detail, false))?,
        }));
        let mut observed_once = false;
        for &query in queries {
            for iteration in 0..=50 {
                // No prior reservation is open at this outer observation boundary.
                if observed_once {
                    if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                        return Err(Error::before(Cause::Cancelled).into());
                    }
                    admission
                        .recheck()
                        .map_err(|detail| RunError::local(detail, false))?;
                    crate::login::legacy_process::ensure_absent()
                        .map_err(|detail| RunError::local(detail, false))?;
                    self.observe_native_clock_for(
                        cancel,
                        crate::run_scope::NativeClockUse::MutationPreparation,
                    )
                    .await?;
                }
                let observed = self
                    .pass_run_observe(admission, cancel, reply.is_closed())
                    .await?;
                observed_once = true;
                counts.observe_daily_v8(&observed,query).map_err(|detail|RunError::local(detail,false))?;
                let native = observed
                    .state(query)
                    .map_err(|cause| RunError::from(Error::before(cause)))?;
                let now = u64::try_from(observed.server_time())
                    .map_err(|_| RunError::local("Invalid native pass time", false))?;
                let ready = native
                    .state()
                    .ready(&rules, now)
                    .map_err(|detail| RunError::local(detail, false))?;
                let remaining = options.max_claim.saturating_sub(
                    u32::try_from(result.done)
                        .map_err(|_| RunError::local("Invalid pass count", false))?,
                );
                let can_unlock = matches!(query, 29331 | 29620) && admission.allows(query, true);
                let unlock = if can_unlock {
                    battlepass::plan_unlock(native.state(), &rules, &options, remaining, now)
                        .map_err(|detail| RunError::local(detail, false))?
                } else {
                    None
                };
                if options.preview() {
                    let mut pending = ready.iter().map(Identity::from_target).collect::<Vec<_>>();
                    if let Some(plan) = &unlock {
                        for &reward in &plan.reward_ids {
                            if !pending.iter().any(|identity| identity.reward == reward) {
                                pending.push(Identity {
                                    query,
                                    command: if query == 29331 { 29333 } else { 29622 },
                                    group: plan.group,
                                    reward,
                                    prayer_count: None,
                                });
                            }
                        }
                    }
                    counts.end_daily_query_v8(query,pending.len()).map_err(|detail|RunError::local(detail,false))?;
                    result.remaining_rewards += pending.len();counts.composite_remaining+=pending.len();
                    result.evidence.push(json!({
                        "query": query, "nativeState": native.state().value(),
                        "ready": pending, "hypotheticalUnlockCost": unlock.as_ref().map(|plan| plan.cost),
                        "previewOnly": true,
                    }));
                    break;
                }
                let funds = observed
                    .native()
                    .resources()
                    .assets()
                    .total_diamonds()
                    .map_err(|error| RunError::local(error, false))?;
                let intent = if unlock
                    .as_ref()
                    .is_some_and(|plan| funds >= u64::from(plan.cost))
                {
                    Some(Intent::Unlock)
                } else {
                    ready
                        .first()
                        .map(|action| Intent::Claim(Identity::from_target(action)))
                };
                if remaining == 0 || intent.is_none() {
                    counts.end_daily_query_v8(query,ready.len()).map_err(|detail|RunError::local(detail,false))?;
                    result.remaining_rewards += ready.len();counts.composite_remaining+=ready.len();
                    result.evidence.push(json!({
                        "query": query, "remainingClaims": ready.len(), "maximumReached": remaining == 0,
                    }));
                    break;
                }
                if iteration == 50 {
                    return Err(RunError::local(
                        "The bounded native family run made no terminal progress",
                        false,
                    ));
                }
                self.pass_run_check(admission, cancel, reply.is_closed())?;
                let execute = admission
                    .execution()
                    .ok_or_else(|| RunError::local("Preview has no mutation admission", false))?;
                let target = self
                    .pass_receipt_target(
                        execute.clone(),
                        observed,
                        query,
                        intent.unwrap(),
                        remaining,
                        cancel,
                    )
                    .map_err(|detail| RunError::local(detail, false))?;
                let mut permit =
                    execute
                        .journal()
                        .reserve_pass(target.clone())
                        .map_err(|error| {
                            counts.pending = true;
                            RunError::local(error, true)
                        })?;
                let before_count = result.done;
                let attempt = self
                    .pass_run_recipe(
                        admission,
                        &target,
                        &mut permit,
                        cancel,
                        reply,
                        result,
                        counts,
                    )
                    .await;
                if let Err(error) = attempt {
                    let saved = if permit.progress().steps.len() == 1
                        && permit.progress().steps[0].wire.is_none()
                    {
                        permit.cancel_never_handed()
                    } else {
                        permit.retain_unknown(&error.detail.chars().take(1000).collect::<String>())
                    };
                    counts.pending |= permit.progress().pending() || saved.is_err();
                    result.evidence.push(json!({
                        "passRunStopped": true, "receipt": permit.evidence(),
                        "persistenceError": saved.err().map(|error| error.to_string()),
                        "transportOutcome": format!("{:?}", error.transport.outcome),
                    }));
                    return Err(error);
                }
                result
                    .evidence
                    .push(json!({"passRunClosed": permit.evidence()}));
                if result.done <= before_count {
                    return Err(RunError::local(
                        "A closed pass recipe did not confirm any claim",
                        false,
                    ));
                }
                if let Err(detail)=counts.retain_daily_terminal_v8(permit){counts.pending=true;return Err(RunError::local(detail,true));}
            }
        }
        result.kind = if options.preview() {
            Kind::Queried
        } else if result.done > 0 {
            Kind::Completed
        } else {
            Kind::Ready
        };
        result.detail = if options.preview() {
            format!(
                "Read-only native pass preview: {} earned actions; no reservation or mutation",
                result.remaining_rewards
            )
        } else {
            format!(
                "Confirmed {} native pass claims and {} junior activations",
                result.done, counts.unlocks
            )
        };
        Ok(())
    }

    pub(super) async fn battlepass_message(&mut self, message: PassMessage) -> bool {
        let PassMessage {
            admission,
            cancel,
            reply,daily_reply,composite_reply,
        } = message;
        if self.bossrealm.is_some(){let _=reply.send(Err(Error::before(Cause::ScopeChanged)));if let Some(native)=daily_reply{let _=native.send(Err(Error::before(Cause::ScopeChanged)));}return false;}
        let mut result = ResultSummary {
            task: "battlepass",
            kind: Kind::Ready,
            done: 0,
            remaining_rewards: 0,
            detail: String::new(),
            evidence: vec![],
            observations: vec![],
        };
        let mut counts = Counts::default();
        if let Some(step)=admission.daily_v8(){
            if self.pass_receipts.daily_v8.is_some(){let _=reply.send(Err(Error::before(Cause::ScopeChanged)));if let Some(native)=daily_reply{let _=native.send(Err(Error::before(Cause::ScopeChanged)));}return false;}
            self.pass_receipts.daily_v8=Some(step.clone());
        }
        if let Err(detail)=counts.bind_daily_v8(&admission){
            self.pass_receipts.daily_v8=None;
            let _=reply.send(Err(Error::before(Cause::ScopeChanged)));if let Some(native)=daily_reply{let _=native.send(Err(Error::before(Cause::ScopeChanged)));}let _=detail;return false;
        }
        let failed = self
            .pass_run(&admission, &cancel, &reply, &mut result, &mut counts)
            .await
            .err();
        let fatal = counts.pending
            || failed.as_ref().is_some_and(|error| {
                error.transport.outcome != Outcome::NotSent
                    || matches!(
                        error.transport.cause,
                        Cause::InvalidPacket | Cause::Disconnected
                    )
            });
        let failed_daily=failed.is_some();
        let native_succeeded=failed.is_none();
        if let Some(error) = failed {
            result.kind = Kind::Failed;
            result.detail = format!("{}; {}", error.detail, error.transport);
        }
        result.evidence.push(json!({
            "kind": "battlepass-summary", "confirmedClaims": result.done,
            "confirmedUnlocks": counts.unlocks, "confirmedSpending": counts.spent,
            "attributedDiamondReturn": counts.income, "durableHandoffs": counts.handed,
            "pendingReceipt": counts.pending, "previewOnly": admission.options().preview(),
            "cashPurchase": false, "levelPurchase": false, "draws": 0,
        }));
        result.observations.push(Observation {
            label: "Battlepass".into(),
            state: if result.kind == Kind::Failed {
                ObservationState::Failed
            } else {
                ObservationState::Info
            },
            detail: format!(
                "Confirmed {} claims; junior activations {}; spending {}; attributed return {}",
                result.done, counts.unlocks, counts.spent, counts.income,
            ),
        });
        self.pass_receipts.daily_v8=None;
        if let Some(composite_reply)=composite_reply{
            if daily_reply.is_some(){return true;}
            let frames=self.cache.iter().cloned().collect::<Vec<_>>();
            let facts=CompositePassFacts{admission:admission.clone(),closed:counts.composite_closed,frames,succeeded:native_succeeded,pending:counts.pending,remaining:counts.composite_remaining};
            let composite_summary=ResultSummary{task:"festivalclaim",kind:result.kind.clone(),done:facts.confirmed_count(),remaining_rewards:result.remaining_rewards,detail:result.detail.clone(),evidence:result.evidence.clone(),observations:result.observations.clone()};
            let _=composite_reply.send(CompositePassRun{summary:composite_summary,facts});
            let _=reply.send(Ok(result));
        }else if let Some(native)=daily_reply{
            let facts=counts.close_daily_v8(failed_daily).and_then(|value|value.ok_or("Original DAILY battlepass fact not retained".into()));
            drop(reply);
            let _=native.send(Ok(DailyBattlepassRunV8{summary:result,native:facts}));
        }else{let _=reply.send(Ok(result));}
        fatal
    }
}

pub(crate) struct CompositePassFacts{admission:RunAdmission,closed:Vec<crate::economic::battlepass::CompositePassTerminal>,frames:Vec<Packet>,succeeded:bool,pending:bool,remaining:usize}
pub(crate) struct CompositePassRun{pub(crate) summary:ResultSummary,pub(crate) facts:CompositePassFacts}
impl CompositePassFacts{
    pub(crate) fn require(&self,stage:&crate::login::service::festivalclaim_scope::StageScope)->Result<(),String>{
        stage.original()?;if self.admission.composite_stage().is_none_or(|original|!original.same(stage))||self.admission.queries()!=Ok(&[29331][..]){return Err("外来原生复合战令事实".into());}
        for terminal in &self.closed{terminal.require(stage)?;}
        let codec=Codec::bundled().map_err(|_|"原生协议缺失")?;let mut cursor=0;
        for packet in &self.frames{if packet.sequence<=cursor{return Err("战令原生历史变化".into());}cursor=packet.sequence;crate::economic_resources::complete_native_packet(codec,packet).map_err(|e|e.to_string())?;}Ok(())
    }
    pub(crate) fn confirmed_count(&self)->usize{self.closed.iter().map(|terminal|terminal.confirmed()).sum()}
    pub(crate) fn may_continue(&self)->bool{self.succeeded&&!self.pending}
    pub(crate) fn remaining(&self)->usize{self.remaining}
}
impl Session{
    pub(crate) async fn run_composite_battlepass(&self,admission:RunAdmission,cancel:&CancellationToken)->Result<CompositePassRun,String>{
        admission.recheck()?;let stage=admission.composite_stage().ok_or("复合战令stage缺失")?;stage.current(self)?;
        if admission.queries()!=Ok(&[29331][..]){return Err("复合战令不能扩大查询范围".into());}
        let(reply,summary)=oneshot::channel();let(native_reply,native)=oneshot::channel();
        tokio::select!{biased;_ = cancel.cancelled()=>return Err("原活动总领奖已停止".into()),
            sent=self.messages.send(Message::Battlepass(Box::new(PassMessage{admission,cancel:cancel.clone(),reply,daily_reply:None,composite_reply:Some(native_reply)})))=>sent.map_err(|_|"原复合战令未进入Actor")?,}
        let result=native.await.map_err(|_|"复合战令Actor结束，保持原同库待核实记录")?;
        let _=summary.await;Ok(result)
    }
}

#[cfg(all(test, windows))]
#[path = "pass_executor_tests.rs"]
pub(super) mod tests;

pub(crate) struct DailyBattlepassRunV8{pub(crate) summary:ResultSummary,pub(crate) native:Result<DailyBattlepassFactsV8,String>}
#[path="battlepass_daily_fact_v8.rs"]
mod daily_v8;
pub(crate) use daily_v8::DailyBattlepassFactsV8;
impl Session{
    pub(crate) async fn run_battlepass_complete_v8(&self,admission:RunAdmission,cancel:&CancellationToken)->Result<DailyBattlepassRunV8,String>{
        let step=admission.daily_v8().cloned().ok_or("Original DAILY battlepass Step absent")?;admission.require_daily_step_v8(&step)?;admission.recheck()?;
        if cancel.is_cancelled()||!self.is_connected(){return Err("Original DAILY battlepass Session ended".into());}
        let(reply,display_receive)=oneshot::channel();let(native_reply,native_receive)=oneshot::channel();
        tokio::select!{biased;_=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled).to_string()),
            queued=self.messages.send(Message::Battlepass(Box::new(PassMessage{admission,cancel:cancel.clone(),reply,daily_reply:Some(native_reply),composite_reply:None})))=>queued.map_err(|_|Error::before(Cause::Disconnected).to_string())?,}
        let result=native_receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation))).map_err(|e|e.to_string());drop(display_receive);result
    }
}
