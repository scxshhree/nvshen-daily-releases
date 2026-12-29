//! One original Actor message owns admission, reservation, wire, ACK and finalization.
use super::*;
use crate::{
    dispatch_execute::{bag::ticket_quantity, ActionKind, Next},
    receipts::{
        dispatch_claim::mutations::{Execution, MutationPermit, PaidDispatch},
        Journal,
    },
};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionProgress {
    Started(ActionKind),
    Confirmed {
        kind: ActionKind,
        assignments: u32,
        refreshes: u32,
        diamonds: u32,
    },
    Pending(ActionKind),
    Failed(ActionKind),
}

pub(crate) type ActionObserver = Arc<dyn Fn(ActionProgress) + Send + Sync>;

struct PreparedAction {
    before: Box<BeforeRead>,
    draft: Draft,
    binding: WireBinding,
    permit: MutationPermit,
    money: Option<PaidDispatch>,
}

enum SendStage {
    Finished(Box<ActionReport>),
    Acknowledged {
        report: Box<ActionReport>,
        owner: Box<FinishOwnership>,
        send_error: Option<Error>,
    },
}

pub(super) struct ActionInput {
    admission: ReadAdmission,
    rules: Arc<Rules>,
    _owners: crate::login::service::dispatch_actor_read::HeldSelection,
    settle: bool,
    loop_budget: Option<(SavedDispatchPlan, crate::dispatch_plan::Remaining)>,
    selected_budget: Option<(SavedDispatchPlan, crate::dispatch_plan::Remaining)>,
    daily_floor: Option<DailyFloor>,
    observe: Option<ActionObserver>,
    #[cfg(all(test, windows))]
    hook: Option<tests::Hook>,
}
impl ActionInput {
    fn capture(
        session: &Session,
        admission: ReadAdmission,
        rules: Arc<Rules>,
    ) -> Result<Self, String> {
        admission.check_session(session)?;
        let owners = admission.retain_owners()?;
        Ok(Self {
            admission,
            rules,
            _owners: owners,
            settle: false,
            loop_budget: None,
            selected_budget: None,
            daily_floor: None,
            observe: None,
            #[cfg(all(test, windows))]
            hook: None,
        })
    }

    fn progress(&self, progress: ActionProgress) {
        if let Some(observe) = &self.observe {
            observe(progress);
        }
    }
}

/// Borrows the actual Actor during synchronous SQL work; it cannot queue work on itself.
pub(crate) struct ActionCheck<'a> {
    actor: &'a Actor,
    before: &'a BeforeRead,
}
impl<'a> ActionCheck<'a> {
    fn capture(actor: &'a Actor, before: &'a BeforeRead) -> Result<Self, String> {
        let checked = Self { actor, before };
        checked.recheck(before)?;
        Ok(checked)
    }
    pub(crate) fn before(&self) -> &BeforeRead {
        self.before
    }
    pub(crate) fn recheck(&self, before: &BeforeRead) -> Result<(), String> {
        let actor = self.actor;
        if !Arc::ptr_eq(&before.current.actor, &actor.dispatch_reads.origin)
            || !Arc::ptr_eq(&before.current.actor, &self.before.current.actor)
            || before.current.version != self.before.current.version
            || before.cursor != self.before.cursor
            || before.cursor != actor.sequence
            || !before.admission.same(&self.before.admission)
            || !before.saved.same(&self.before.saved)
            || !Arc::ptr_eq(
                &before.bag.stamp.query_owner,
                &self.before.bag.stamp.query_owner,
            )
            || before.queries.len() != self.before.queries.len()
            || before
                .queries
                .iter()
                .zip(&self.before.queries)
                .any(|(a, b)| !Arc::ptr_eq(&a.query_owner, &b.query_owner))
            || actor.stop.is_cancelled()
            || actor.dispatch_reads.epoch != actor.inventory_epoch.load(Ordering::SeqCst)
        {
            return Err(
                "The synchronous dispatch SQL check lost its original Actor capture".into(),
            );
        }
        before.current.check().map_err(|error| error.to_string())?;
        actor
            .dispatch_reads
            .check()
            .map_err(|error| error.to_string())?;
        before.admission.recheck_plan(&before.saved)?;
        before
            .admission
            .scope()
            .check_actor(
                &actor.codec,
                actor.session_nonce,
                actor.latest_role.as_ref(),
                actor.native_clock.as_ref(),
                actor.activity_epoch.load(Ordering::SeqCst),
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct ActionReport {
    receipt_id: Option<String>,
    receipt_pending: bool,
    not_sent_saved: bool,
    wire_started: bool,
    kind: Option<ActionKind>,
    draft: Option<Value>,
    post_ack: Option<FinishReport>,
    error: Option<Error>,
    detail: Option<String>,
    loop_budget: Option<(SavedDispatchPlan, crate::dispatch_plan::Remaining)>,
}
impl ActionReport {
    fn finished(self) -> Result<SendStage, Error> {
        Ok(SendStage::Finished(Box::new(self)))
    }
    fn refuse(&mut self, detail: impl ToString) -> Option<Box<PreparedAction>> {
        *self = std::mem::take(self).local(detail);
        None
    }
    fn local(mut self, detail: impl ToString) -> Self {
        self.detail = Some(detail.to_string());
        self.error = Some(if self.wire_started {
            Error::after(Cause::ScopeChanged, Effect::Mutation)
        } else {
            Error::before(Cause::ScopeChanged)
        });
        self
    }
    fn transport(mut self, error: Error) -> Self {
        self.detail = Some(error.to_string());
        self.error = Some(if self.wire_started {
            Error::after(error.cause, Effect::Mutation)
        } else {
            error
        });
        self
    }
    pub(crate) fn failure(&self) -> Option<&Error> {
        self.error.as_ref()
    }
    pub(crate) fn fatal(&self) -> bool {
        self.error.as_ref().is_some_and(|error| {
            error.outcome != Outcome::NotSent
                || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected)
        })
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"dispatch-original-actor-single-action",
            "receiptId":self.receipt_id,"receiptPending":self.receipt_pending,
            "notSentSaved":self.not_sent_saved,"wireStarted":self.wire_started,
            "draft":self.draft,"postAck":self.post_ack.as_ref().map(FinishReport::evidence),
            "failure":self.detail,
            "operationConfirmed":self.post_ack.as_ref().is_some_and(FinishReport::confirmed),
            "statisticsCommitted":self.post_ack.as_ref().is_some_and(|report|
                report.evidence()["statisticsCommitted"] == true),
            "grantsReplay":false,
        })
    }
}

impl Session {
    pub(crate) async fn begin_dispatch_invocation(
        &self,
        admission: ReadAdmission,
        rules: Arc<Rules>,
        cancel: &CancellationToken,
    ) -> Result<Invocation, Error> {
        let owners = admission
            .retain_owners()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let before =
            Box::pin(self.capture_dispatch_before(admission.clone(), rules.clone(), cancel))
                .await?;
        let saved = before.saved.clone();
        let remaining = saved.plan().remaining();
        let daily_floor = before
            .daily
            .as_ref()
            .map(DailyFloor::capture)
            .transpose()
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        Ok(Invocation {
            admission,
            rules,
            saved,
            remaining,
            daily_floor,
            _owners: owners,
        })
    }
    pub(crate) async fn continue_dispatch_invocation_observed(
        &self,
        invocation: Invocation,
        cancel: &CancellationToken,
        observe: Option<ActionObserver>,
    ) -> Result<LoopReport, Error> {
        invocation
            .recheck(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let mut input = ActionInput::capture(self, invocation.admission, invocation.rules)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        input.settle = true;
        input.loop_budget = Some((invocation.saved, invocation.remaining));
        input.daily_floor = invocation.daily_floor;
        input.observe = observe;
        match self
            .dispatch_read_message(ReadQuery::Loop(Box::new(input)), cancel)
            .await?
        {
            ReadReply::Loop(report) => Ok(*report),
            _ => Err(Error::after(Cause::InvalidPacket, Effect::Mutation)),
        }
    }
    pub(crate) async fn run_dispatch_action_loop(
        &self,
        admission: ReadAdmission,
        rules: Arc<Rules>,
        cancel: &CancellationToken,
    ) -> Result<LoopReport, Error> {
        let mut input = ActionInput::capture(self, admission, rules)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        input.settle = true;
        match self
            .dispatch_read_message(ReadQuery::Loop(Box::new(input)), cancel)
            .await?
        {
            ReadReply::Loop(report) => Ok(*report),
            _ => Err(Error::after(Cause::InvalidPacket, Effect::Mutation)),
        }
    }
    pub(crate) async fn run_dispatch_settled_action(
        &self,
        admission: ReadAdmission,
        rules: Arc<Rules>,
        cancel: &CancellationToken,
    ) -> Result<ActionReport, Error> {
        let mut input = ActionInput::capture(self, admission, rules)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        input.settle = true;
        match self
            .dispatch_read_message(ReadQuery::Action(Box::new(input)), cancel)
            .await?
        {
            ReadReply::Action(report) => Ok(*report),
            _ => Err(Error::after(Cause::InvalidPacket, Effect::Mutation)),
        }
    }
    pub(crate) fn run_dispatch_action<'a>(
        &'a self,
        admission: ReadAdmission,
        rules: Arc<Rules>,
        cancel: &'a CancellationToken,
    ) -> std::pin::Pin<
        Box<impl std::future::Future<Output = Result<ActionReport, Error>> + Send + 'a>,
    > {
        Box::pin(async move {
            let input = ActionInput::capture(self, admission, rules)
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            match self
                .dispatch_read_message(ReadQuery::Action(Box::new(input)), cancel)
                .await?
            {
                ReadReply::Action(report) => Ok(*report),
                _ => Err(Error::after(Cause::InvalidPacket, Effect::Mutation)),
            }
        })
    }
}

/// Same original invocation across service-owned reward phases; no JSON constructor.
pub(crate) struct Invocation {
    admission: ReadAdmission,
    rules: Arc<Rules>,
    saved: SavedDispatchPlan,
    remaining: crate::dispatch_plan::Remaining,
    daily_floor: Option<DailyFloor>,
    _owners: crate::login::service::dispatch_actor_read::HeldSelection,
}
struct DailyFloor {
    target: u64,
    value: u64,
    finish: u64,
}
impl DailyFloor {
    fn capture(daily: &NativeDaily) -> Result<Self, String> {
        let row = daily.planner_row();
        Ok(Self {
            target: row["progress"][0]["target"]
                .as_u64()
                .ok_or("Daily target is missing")?,
            value: row["progress"][0]["value"]
                .as_u64()
                .ok_or("Daily progress is missing")?,
            finish: row["finish"].as_u64().ok_or("Daily finish is missing")?,
        })
    }
    fn advance(&mut self, daily: &NativeDaily) -> Result<(), String> {
        let next = Self::capture(daily)?;
        if next.target != self.target || next.value < self.value || next.finish < self.finish {
            return Err(
                "Native daily progress regressed after an original continuation read".into(),
            );
        }
        *self = next;
        Ok(())
    }
}
impl Invocation {
    pub(crate) async fn monitor(
        &self,
        session: &Session,
        cancel: &CancellationToken,
    ) -> Result<MonitorSnapshot, Error> {
        self.recheck(session)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match session
            .dispatch_read_message(
                ReadQuery::Monitor {
                    admission: self.admission.clone(),
                    saved: self.saved.clone(),
                    rules: self.rules.clone(),
                },
                cancel,
            )
            .await?
        {
            ReadReply::Monitor(snapshot) => {
                snapshot
                    .check_current(session)
                    .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
                Ok(*snapshot)
            }
            _ => Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly)),
        }
    }
    pub(crate) fn hold_legacy(mut self) -> Result<Self, String> {
        self.admission = self.admission.hold_legacy(&self.saved)?;
        Ok(self)
    }
    pub(crate) fn phase_guard(&self) -> Result<PhaseGuard, String> {
        let owners = self.admission.retain_owners()?;
        Ok(PhaseGuard {
            admission: self.admission.clone(),
            saved: self.saved.clone(),
            _owners: owners,
            result_only: false,
        })
    }
    pub(crate) fn saved(&self) -> &SavedDispatchPlan {
        &self.saved
    }
    pub(crate) fn recheck(&self, session: &Session) -> Result<(), String> {
        self.admission.recheck_plan(&self.saved)?;
        self.admission.scope().check_session(session, self.admission.role())
    }
    pub(crate) fn check_new_work(&self, session: &Session) -> Result<(), String> {
        self.recheck(session)?;
        self.admission.check_new_work()
    }
}
pub(crate) struct PhaseGuard {
    admission: ReadAdmission,
    saved: SavedDispatchPlan,
    _owners: crate::login::service::dispatch_actor_read::HeldSelection,
    result_only: bool,
}
impl PhaseGuard {
    pub(crate) fn is_result_of(&self, original: &Self) -> bool {
        self.result_only && !original.result_only
            && self.admission.same(&original.admission) && self.saved.same(&original.saved)
    }
    pub(crate) fn result_reader(&self) -> Result<Self, String> {
        if self.result_only {
            return Err("Original result custody cannot open another phase".into());
        }
        self.admission.check_result_plan(&self.saved)?;
        Ok(Self {
            admission: self.admission.clone(),
            saved: self.saved.clone(),
            _owners: self.admission.retain_result_owners()?,
            result_only: true,
        })
    }
    pub(crate) fn check_result_custody(&self, session: &Session) -> Result<(), String> {
        if !self.result_only {
            return Err("Original result reader guard is missing".into());
        }
        self.admission.check_result_session(session)?;
        self.admission.check_result_plan(&self.saved)
    }
    pub(crate) fn account_send_permit(
        &self,
    ) -> Result<Option<crate::accounts::SendPermit>, String> {
        if self.result_only {
            return Err("Original result reads cannot authorize a consuming send".into());
        }
        self.admission.account_send_permit()
    }
    pub(crate) fn check_actor_role(
        &self,
        nonce: crate::assets::SessionNonce,
        rid: u32,
        server: &str,
        name: &str,
    ) -> Result<(), String> {
        if self.result_only {
            self.admission.check_result_plan(&self.saved)?;
        } else {
            self.admission.recheck_plan(&self.saved)?;
        }
        let role = self.admission.role();
        if self.admission.nonce() != nonce
            || role.rid != rid
            || role.server_id != server
            || role.name != name
        {
            return Err("Dispatch reward handoff belongs to another original actor role".into());
        }
        Ok(())
    }
    pub(crate) fn check(&self, session: &Session) -> Result<(), String> {
        if self.result_only {
            return Err("Original result custody cannot start new work".into());
        }
        self.admission.recheck_plan(&self.saved)?;
        self.admission.scope().check_session(session, self.admission.role())
    }
}

#[derive(Default)]
pub(crate) struct LoopReport {
    actions: Vec<Value>,
    assignments: u32,
    refreshes: u32,
    diamonds: u32,
    remaining: Option<crate::dispatch_plan::Remaining>,
    failure: Option<Error>,
    detail: Option<String>,
    continuation: Option<Invocation>,
    saved: Option<Arc<SavedDispatchPlan>>,
    unresolved_receipt: bool,
    terminals:Vec<Arc<crate::receipts::dispatch_claim::mutations::ConfirmedActionTerminal>>,
}
/// Historical native facts only. This object cannot construct or replenish an invocation.
pub(crate) struct LoopFacts {
    saved: Option<Arc<SavedDispatchPlan>>,
    assignments: u32,
    refreshes: u32,
    diamonds: u32,
    failure: Option<Error>,
    unresolved_receipt: bool,
    terminals:Vec<Arc<crate::receipts::dispatch_claim::mutations::ConfirmedActionTerminal>>,
}
impl LoopFacts {
    pub(crate) fn belongs_to(&self, saved: &SavedDispatchPlan) -> bool {
        self.saved
            .as_ref()
            .is_some_and(|original| original.same(saved))
    }
    pub(crate) fn quantities(&self) -> (u32, u32, u32) {
        (self.assignments, self.refreshes, self.diamonds)
    }
    pub(crate) fn failure(&self) -> Option<&Error> {
        self.failure.as_ref()
    }
    pub(crate) fn unresolved_receipt(&self) -> bool {
        self.unresolved_receipt
    }
    pub(crate) fn require_confirmed_terminals(&self,saved:&SavedDispatchPlan)->Result<(),String>{
        if !self.belongs_to(saved){return Err("Foreign dispatch native loop facts".into());}
        let mut sums=(0u32,0u32,0u32);let mut ids=std::collections::BTreeSet::new();let mut prior=None;
        for terminal in &self.terminals{terminal.require_original(saved)?;if !ids.insert(terminal.receipt_id()){return Err("Repeated dispatch terminal".into());}
            if prior.is_some_and(|previous|previous!=terminal.before()){return Err("Original dispatch terminal budget chain changed".into());}prior=Some(terminal.after());
            let q=terminal.quantities();sums.0=sums.0.checked_add(q.0).ok_or("Dispatch assignment total overflow")?;sums.1=sums.1.checked_add(q.1).ok_or("Dispatch refresh total overflow")?;sums.2=sums.2.checked_add(q.2).ok_or("Dispatch debit total overflow")?;
        }
        if sums!=self.quantities(){return Err("Dispatch quantity has no exact committed terminal".into());}Ok(())
    }
}
impl LoopReport {
    pub(crate) fn facts(&self) -> LoopFacts {
        LoopFacts {
            saved: self.saved.clone(),
            assignments: self.assignments,
            refreshes: self.refreshes,
            diamonds: self.diamonds,
            failure: self.failure.clone(),
            unresolved_receipt: self.unresolved_receipt,
            terminals:self.terminals.clone(),
        }
    }
    pub(crate) fn take_continuation(&mut self) -> Option<Invocation> {
        self.continuation.take()
    }
    pub(crate) fn assignment_count(&self) -> u32 {
        self.assignments
    }
    pub(crate) fn failure(&self) -> Option<&Error> {
        self.failure.as_ref()
    }
    pub(crate) fn fatal(&self) -> bool {
        self.failure.as_ref().is_some_and(|error| {
            error.outcome != Outcome::NotSent
                || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected)
        })
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"dispatch-original-actor-consuming-action-loop",
            "assignments":self.assignments,"refreshes":self.refreshes,
            "diamondsSpent":self.diamonds,"remaining":self.remaining,
            "actions":self.actions,"failure":self.detail,
            "claimPhaseIncluded":false,"idlePhaseIncluded":false,"grantsReplay":false})
    }
}

impl Actor {
    pub(super) async fn dispatch_action_loop(
        &mut self,
        mut input: ActionInput,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<LoopReport, Error> {
        let mut result = LoopReport::default();
        result.saved = input
            .loop_budget
            .as_ref()
            .map(|(saved, _)| Arc::new(saved.clone()));
        let work =
            Box::pin(self.dispatch_action_rounds(&mut input, &mut result, cancel, reply)).await;
        if let Err(error) = work {
            // Never discard the confirmed prefix when a later native step fails.
            result.detail = Some(error.to_string());
            result.failure = Some(error);
            result.unresolved_receipt = true;
        }
        if result.failure.is_none() && !result.unresolved_receipt {
            if let Some((saved, remaining)) = input.loop_budget.take() {
                result.continuation = Some(Invocation {
                    admission: input.admission,
                    rules: input.rules,
                    saved,
                    remaining,
                    daily_floor: input.daily_floor,
                    _owners: input._owners,
                });
            }
        }
        Ok(result)
    }
    async fn dispatch_action_rounds(
        &mut self,
        input: &mut ActionInput,
        result: &mut LoopReport,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<(), Error> {
        let mut rounds = 0u32;
        loop {
            let mut action = Box::pin(self.dispatch_action_inner(input, cancel, reply)).await?;
            let kind = action.kind;
            result.actions.push(action.evidence());
            result.unresolved_receipt |= action.receipt_pending;
            let budget = action.loop_budget.take();
            if let Some((saved, _)) = &budget {
                if result
                    .saved
                    .as_ref()
                    .is_some_and(|original| !original.same(saved))
                {
                    return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
                }
                if result.saved.is_none() {
                    result.saved = Some(Arc::new(saved.clone()));
                }
            }
            let completion = action
                .post_ack
                .as_mut()
                .and_then(FinishReport::take_completion);
            match (budget, completion) {
                (Some((saved, before)), Some(completion)) => {
                    let (assignments, refreshes, gold) = completion.quantities();
                    let (remaining,terminal) = completion
                        .consume_with_terminal(&saved, &before)
                        .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
                    result.terminals.push(terminal);
                    result.assignments = result
                        .assignments
                        .checked_add(assignments)
                        .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
                    result.refreshes = result
                        .refreshes
                        .checked_add(refreshes)
                        .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
                    result.diamonds = result
                        .diamonds
                        .checked_add(gold)
                        .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
                    result.remaining = Some(remaining.clone());
                    input.loop_budget = Some((saved, remaining));
                    if let Some(kind) = kind {
                        input.progress(ActionProgress::Confirmed {
                            kind,
                            assignments,
                            refreshes,
                            diamonds: gold,
                        });
                    }
                }
                (Some((saved, remaining)), None) => {
                    result.remaining = Some(remaining.clone());
                    input.loop_budget = Some((saved, remaining));
                    if let Some(kind) = kind {
                        input.progress(if action.receipt_pending {
                            ActionProgress::Pending(kind)
                        } else {
                            ActionProgress::Failed(kind)
                        });
                    }
                }
                (None, Some(_)) => return Err(Error::after(Cause::ScopeChanged, Effect::Mutation)),
                (None, None) => {}
            }
            if let Some(error) = action.error.take() {
                result.detail = action.detail;
                result.failure = Some(error);
                break;
            }
            if !action.wire_started || action.receipt_pending || action.not_sent_saved {
                result.detail = action.detail;
                break;
            }
            let Some((saved, remaining)) = &input.loop_budget else {
                return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
            };
            rounds = rounds
                .checked_add(1)
                .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
            let maximum = saved
                .plan()
                .remaining()
                .assignments()
                .checked_add(saved.plan().remaining().refreshes())
                .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
            if remaining.assignments() == 0 || rounds >= maximum {
                break;
            }
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                result.failure = Some(Error::after(Cause::Cancelled, Effect::Mutation));
                result.detail = Some("Original dispatch action loop was cancelled".into());
                break;
            }
            if let Err(detail) = input.admission.check_new_work() {
                result.failure = Some(Error::before(Cause::ScopeChanged));
                result.detail = Some(detail);
                break;
            }
        }
        Ok::<(), Error>(())
    }

    fn action_unsent(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        permit: &mut MutationPermit,
        money: Option<&PaidDispatch>,
        reason: String,
    ) -> Result<(), String> {
        self.dispatch_reads
            .require_unsent_history(before, draft, binding)
            .map_err(|error| error.to_string())?;
        permit.original_actor_not_sent(OriginalActorUnsent {
            saved: before.saved.clone(),
            draft: draft.clone(),
            binding: binding.clone(),
            reason,
        })?;
        if let Some(money) = money {
            money.cancel_not_sent(permit)?;
        }
        Ok(())
    }

    fn action_final_guard(
        &mut self,
        input: &ActionInput,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<SendGuard, Error> {
        let (current, _) = self
            .dispatch_read_context(&input.admission, cancel, abandoned, false)
            .map_err(Error::before)?
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        input.admission.check_new_work()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let guard = binding
            .guard()
            .recheck(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
            )
            .map_err(Error::before)?;
        let history = self
            .dispatch_reads
            .before_history(before, draft, self.sequence)
            .map_err(Error::before)?;
        draft
            .check_before_wire(
                &self.codec,
                self.session_nonce,
                &history,
                self.sequence,
                current.server_time(),
            )
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        input
            .admission
            .recheck()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled() || abandoned || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        guard
            .check_assets(self.latest_assets.as_ref())
            .map_err(Error::before)?;
        Ok(guard)
    }

    pub(super) async fn dispatch_action(
        &mut self,
        mut input: ActionInput,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<ActionReport, Error> {
        Box::pin(self.dispatch_action_inner(&mut input, cancel, reply)).await
    }

    pub(super) async fn dispatch_action_inner(
        &mut self,
        input: &mut ActionInput,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<ActionReport, Error> {
        #[cfg(all(test,windows))]
        let _dispatch_action_cost_at = std::time::Instant::now();
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=entry elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let mut report = ActionReport::default();
        let before = match self.dispatch_before_plan(
            input.admission.clone(),
            &input.rules,
            cancel,
            reply,
            input.loop_budget.as_ref().map(|(saved, _)| saved),
        )
        .await
        {
            Ok(before) => before,
            Err(error) => return Ok(report.transport(error)),
        };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=before-read-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let Some(action) = self.prepare_dispatch_action(input, cancel, reply, before, &mut report) else {
            return Ok(report);
        };
        match self.send_prepared_dispatch_action(input, cancel, reply, action, report).await? {
            SendStage::Finished(report) => Ok(*report),
            SendStage::Acknowledged { report, owner, send_error } => {
                self.finish_dispatch_action(report, owner, send_error, input.settle, cancel).await
            }
        }
    }

    #[inline(never)]
    fn prepare_dispatch_action(
        &mut self,
        input: &mut ActionInput,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
        before: Box<BeforeRead>,
        report: &mut ActionReport,
    ) -> Option<Box<PreparedAction>> {
        #[cfg(all(test,windows))]
        let _dispatch_action_cost_at = std::time::Instant::now();
        let mut remaining = input.loop_budget.as_ref().map_or_else(
            || before.saved.plan().remaining(),
            |(_, remaining)| remaining.clone(),
        );
        if let Some(daily) = &before.daily {
            match &mut input.daily_floor {
                Some(floor) => {
                    if let Err(detail) = floor.advance(daily) {
                        return report.refuse(detail);
                    }
                }
                None => match DailyFloor::capture(daily) {
                    Ok(floor) => input.daily_floor = Some(floor),
                    Err(detail) => return report.refuse(detail),
                },
            }
            let row = daily.planner_row();
            let deficit = if row["finish"] == 0 {
                row["progress"][0]["target"]
                    .as_u64()
                    .unwrap()
                    .saturating_sub(row["progress"][0]["value"].as_u64().unwrap())
                    as u32
            } else {
                0
            };
            remaining = remaining.restrict_assignments(deficit);
        }
        input.selected_budget = Some((before.saved.clone(), remaining.clone()));
        report.loop_budget = input.selected_budget.clone();
        let tickets = match ticket_quantity(before.bag.page()).and_then(|quantity| {
            u32::try_from(quantity).map_err(|_| crate::dispatch_execute::bag::BagError::Limit)
        }) {
            Ok(tickets) => tickets,
            Err(error) => return report.refuse(error),
        };
        let draft = match Draft::next(
            before.saved.plan(),
            &remaining,
            &before.context,
            &input.rules,
            tickets,
        ) {
            Ok(Next::Action(draft)) => draft,
            Ok(Next::NoAction(_)) => {
                report.detail =
                    Some("The native plan currently requires no assignment/refresh action".into());
                return None;
            }
            Ok(Next::RefreshBlocked(reason)) => {
                report.detail = Some(reason.into());
                return None;
            }
            Err(detail) => return report.refuse(detail),
        };
        if draft.kind() == ActionKind::DiamondRefresh30 {
            if let Err(detail) = before.saved.check_paid_source() {
                report.detail = Some(detail);
                return None;
            }
        }
        report.kind = Some(draft.kind());
        report.draft = Some(draft.evidence());
        input.progress(ActionProgress::Started(draft.kind()));
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=draft-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let guard =
            match self.dispatch_read_context(&input.admission, cancel, reply.is_closed(), false) {
                Ok(Some((guard, _))) => guard,
                Ok(None) => return report.refuse("Original native guard is missing"),
                Err(cause) => {
                    *report = std::mem::take(report).transport(Error::before(cause));
                    return None;
                }
            };
        let binding = match WireBinding::capture(&draft, &guard) {
            Ok(binding) => binding,
            Err(detail) => return report.refuse(detail),
        };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=wire-binding-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let selection = match before.saved.receipt_selection(&draft) {
            Ok(selection) => selection,
            Err(detail) => return report.refuse(detail),
        };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=selection-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let checked = match ActionCheck::capture(self, &before) {
            Ok(checked) => checked,
            Err(detail) => return report.refuse(detail),
        };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=action-check-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let execution = match Execution::from_original_action(&checked, &selection, &binding) {
            Ok(execution) => execution,
            Err(detail) => return report.refuse(detail),
        };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=execution-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let mut permit =
            match input.admission.check_new_work().and_then(|()| {
                Journal::new(selection.journal_path()).reserve_dispatch_mutation(execution)
            }) {
                Ok(permit) => permit,
                Err(detail) => return report.refuse(detail),
            };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=reservation-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        report.receipt_id = Some(permit.id().into());
        report.receipt_pending = true;
        let money = if draft.kind() == ActionKind::DiamondRefresh30 {
            match permit.reserve_diamonds_for_action(&checked) {
                Ok(money) => Some(money),
                Err(failure) => {
                    if !failure.may_have_reserved && permit.cancel_unhanded().is_ok() {
                        report.receipt_pending = false;
                        report.not_sent_saved = true;
                    }
                    return report.refuse(failure.detail);
                }
            }
        } else {
            None
        };
        Some(Box::new(PreparedAction { before, draft, binding, permit, money }))
    }

    #[inline(never)]
    fn send_prepared_dispatch_action<'a>(
        &'a mut self,
        input: &'a mut ActionInput,
        cancel: &'a CancellationToken,
        reply: &'a mut oneshot::Sender<Result<ReadReply, Error>>,
        action: Box<PreparedAction>,
        report: ActionReport,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<SendStage, Error>> + Send + 'a>> {
        Box::pin(self.send_prepared_dispatch_action_inner(input, cancel, reply, action, report))
    }

    async fn send_prepared_dispatch_action_inner(
        &mut self,
        input: &mut ActionInput,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
        action: Box<PreparedAction>,
        mut report: ActionReport,
    ) -> Result<SendStage, Error> {
        let PreparedAction { before, draft, binding, mut permit, money } = *action;
        #[cfg(all(test,windows))]
        let _dispatch_action_cost_at = std::time::Instant::now();
        #[cfg(all(test, windows))]
        tests::checkpoint(self, input, tests::Point::Reserved, cancel);
        let refreshed = self.dispatch_refresh_action_clock(&input.admission, cancel, reply).await;
        if let Err(error) = refreshed.and_then(|()|
            self.action_final_guard(input, &before, &draft, &binding, cancel, reply.is_closed()))
        {
            #[cfg(test)]
            self.diagnose_guard_refusal("dispatch-original-action", "after-reservation");
            if let Err(detail) = self
                .dispatch_reads
                .require_unsent_history(&before, &draft, &binding)
                .map_err(|error| error.to_string())
                .and_then(|_| permit.cancel_unhanded())
            {
                return report.local(detail).finished();
            }
            report.receipt_pending = false;
            report.not_sent_saved = true;
            if let Some(money) = &money {
                if let Err(detail) = money.cancel_not_sent(&permit) {
                    return report.local(detail).finished();
                }
            }
            return report.transport(error).finished();
        }
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=final-guard-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        if let Err(detail) = permit.prepare() {
            return report.local(detail).finished();
        }
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=permit-prepare-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let handoff = match &money {
            Some(money) => money.handoff(&mut permit),
            None => permit.handoff(),
        };
        let handoff = match handoff {
            Ok(handoff) => handoff,
            Err(detail) => return report.local(detail).finished(),
        };
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=action point=handoff-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_action_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let prepared = Box::pin(self.dispatch_prepare_attempt(
            &before,
            &draft,
            &binding,
            handoff,
            cancel,
            reply,
        )).await;
        match prepared {
            Ok(AttemptPreparation::NotSent { proof, cause }) => {
                #[cfg(test)]
                self.diagnose_guard_refusal("dispatch-original-action", "after-sql");
                if let Err(detail) = permit.actor_not_sent(proof) {
                    return report.local(detail).finished();
                }
                report.receipt_pending = false;
                report.not_sent_saved = true;
                if let Some(money) = &money {
                    if let Err(detail) = money.cancel_not_sent(&permit) {
                        return report.local(detail).finished();
                    }
                }
                return report.transport(Error::before(cause)).finished();
            }
            Ok(AttemptPreparation::Ready(_)) => {}
            Err(error) => return report.transport(error).finished(),
        }
        #[cfg(all(test, windows))]
        tests::checkpoint(self, input, tests::Point::BeforeWire, cancel);
        let guard = match self.action_final_guard(
            input,
            &before,
            &draft,
            &binding,
            cancel,
            reply.is_closed(),
        ) {
            Ok(guard) => guard,
            Err(error) => {
                #[cfg(test)]
                self.diagnose_guard_refusal("dispatch-original-action", "final-wire-guard");
                if let Err(detail) = self.action_unsent(
                    &before,
                    &draft,
                    &binding,
                    &mut permit,
                    money.as_ref(),
                    format!("Original Actor final pre-wire refusal: {}", error.cause),
                ) {
                    return report.local(detail).finished();
                }
                report.receipt_pending = false;
                report.not_sent_saved = true;
                return report.transport(error).finished();
            }
        };
        let command = draft.kind().command();
        let body = match draft.read_expected_body(&self.codec) {
            Ok(body) => body,
            Err(detail) => return report.local(detail).finished(),
        };
        let spec = RequestSpec {
            command,
            expected: command,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        let stop = self.stop.clone();
        #[cfg(all(test, windows))]
        tests::checkpoint(self, input, tests::Point::BeforeFirstPoll, cancel);
        let account_permission = if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
            Err(Cause::Cancelled)
        } else {
            input.admission.account_send_permit().map_err(|_| Cause::ScopeChanged)
        };
        let account_permit = match account_permission {
            Ok(permit) => permit,
            Err(cause) => {
                if let Err(error) = self.action_unsent(
                    &before, &draft, &binding, &mut permit, money.as_ref(),
                    format!("Original Actor final account/cancellation refusal: {cause}"),
                ) {
                    return report.local(error).finished();
                }
                report.receipt_pending = false;
                report.not_sent_saved = true;
                return report.transport(Error::before(cause)).finished();
            }
        };
        let started = AtomicBool::new(false);
        let work = async {
            started.store(true, Ordering::SeqCst);
            guard
                .record_wire_assets(self.sequence, self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            Box::pin(self.perform_with_account_permit(
                command, &body, command, None, account_permit,
            )).await
        };
        let outcome = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(),Effect::Mutation)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled,Effect::Mutation)),
            result = tokio::time::timeout(spec.timeout,Box::pin(work)) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure,Effect::Mutation)),
                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        report.wire_started = started.load(Ordering::SeqCst);
        #[cfg(all(test, windows))]
        tests::checkpoint(self, input, tests::Point::AfterNativeReturn, cancel);
        if !report.wire_started {
            if let Err(detail) = self.action_unsent(
                &before,
                &draft,
                &binding,
                &mut permit,
                money.as_ref(),
                "Original Actor cancelled before polling its write future".into(),
            ) {
                return report.local(detail).finished();
            }
            report.receipt_pending = false;
            report.not_sent_saved = true;
            return report.transport(Error::before(Cause::Cancelled)).finished();
        }
        let sent = self.terminal_result(ClosePhase::GuardedRequest, spec, outcome);
        let cursor = match binding.read_recorded_cursor(&draft) {
            Ok(cursor) => cursor,
            Err(detail) => return report.local(detail).finished(),
        };
        let acks = self
            .dispatch_reads
            .history
            .iter()
            .filter(|row| row.packet.command == command && row.packet.sequence > cursor)
            .map(|row| row.packet.clone())
            .collect::<Vec<_>>();
        if acks.len() != 1 {
            return match sent {
                Err(error) => report.transport(error),
                Ok(_) => report.local("The original Actor has no unique retained dispatch ACK"),
            }.finished();
        }
        let owner = match FinishOwnership::capture(
            &before,
            &draft,
            &binding,
            &acks[0],
            permit,
            money,
            input.rules.clone(),
        ) {
            Ok(owner) => owner,
            Err(detail) => return report.local(detail).finished(),
        };
        Ok(SendStage::Acknowledged {
            report: Box::new(report),
            owner: Box::new(owner),
            send_error: sent.err(),
        })
    }

    #[inline(never)]
    fn finish_dispatch_action<'a>(
        &'a mut self,
        report: Box<ActionReport>,
        owner: Box<FinishOwnership>,
        send_error: Option<Error>,
        settle: bool,
        cancel: &'a CancellationToken,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<ActionReport, Error>> + Send + 'a>> {
        Box::pin(async move {
            // Finalize on the same actor before publishing the action result.
            let post = self.dispatch_finish_mode(owner, settle).await;
            let mut report = *report;
            let post = match post {
                Ok(post) => post,
                Err(error) => return Ok(report.transport(error)),
            };
            let post_error = post
                .failure()
                .map(|error| Error::after(error.cause, Effect::Mutation));
            if post.confirmed() {
                report.receipt_pending = false;
            }
            report.post_ack = Some(post);
            if let Some(error) = post_error.or(send_error) {
                return Ok(report.transport(error));
            }
            if cancel.is_cancelled() || self.stop.is_cancelled() {
                return Ok(report.transport(Error::after(Cause::Cancelled, Effect::Mutation)));
            }
            Ok(report)
        })
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_actor_action_tests.rs"]
mod tests;
