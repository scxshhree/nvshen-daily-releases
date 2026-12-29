//! The original Actor retains post-ACK owners through observation and persistence.
use super::*;
use crate::receipts::dispatch_claim::mutations::{
    CommittedAction, MutationPermit, NativeKnowledge, PaidDispatch,
};

pub(crate) struct FinishOwnership {
    before: Box<BeforeRead>,
    draft: Draft,
    binding: WireBinding,
    ack: Packet,
    permit: MutationPermit,
    money: Option<PaidDispatch>,
    rules: Arc<Rules>,
    settle: bool,
    #[cfg(all(test, windows))]
    completion_hook: Option<Box<dyn FnOnce(&mut Actor) + Send>>,
    #[cfg(all(test, windows))]
    ack_persisted_hook: Option<Box<dyn FnOnce(&mut Actor) + Send>>,
}
impl FinishOwnership {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capture(
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        ack: &Packet,
        permit: MutationPermit,
        money: Option<PaidDispatch>,
        rules: Arc<Rules>,
    ) -> Result<Self, String> {
        permit.require_original_pair(before, draft, binding)?;
        permit.require_finish_money(money.as_ref())?;
        Ok(Self {
            before: Box::new(before.clone()),
            draft: draft.clone(),
            binding: binding.clone(),
            ack: ack.clone(),
            permit,
            money,
            rules,
            settle: false,
            #[cfg(all(test, windows))]
            completion_hook: None,
            #[cfg(all(test, windows))]
            ack_persisted_hook: None,
        })
    }
    #[cfg(all(test, windows))]
    pub(super) fn observe_before_completion(
        &mut self,
        hook: impl FnOnce(&mut Actor) + Send + 'static,
    ) {
        self.completion_hook = Some(Box::new(hook));
    }
    #[cfg(all(test, windows))]
    pub(super) fn observe_after_ack_persistence(
        &mut self,
        hook: impl FnOnce(&mut Actor) + Send + 'static,
    ) {
        self.ack_persisted_hook = Some(Box::new(hook));
    }
}

pub(crate) struct FinishReport {
    knowledge: NativeKnowledge,
    ack_saved: bool,
    list_saved: bool,
    resources: Option<Value>,
    paid_saved: bool,
    costs_saved: bool,
    terminal: Option<CommittedAction>,
    failure: Option<Error>,
    detail: Option<String>,
}
impl FinishReport {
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
        json!({
            "kind":"dispatch-original-actor-owned-finalization",
            "ackSaved":self.ack_saved,"independentListSaved":self.list_saved,
            "nativeKnowledge":self.knowledge.evidence(),"resources":self.resources,
            "paidDebitSaved":self.paid_saved,"failure":self.detail,
            "actionCostsSaved":self.costs_saved,"costScope":"original-dispatch-action-only",
            "receiptConfirmed":self.terminal.is_some(),
            "statisticsCommitted":self.terminal.as_ref().is_some_and(|row|row.evidence()["statisticsCommitted"] == true),
            "terminal":self.terminal.as_ref().map(CommittedAction::evidence),"grantsReplay":false,
        })
    }
    pub(crate) fn confirmed(&self) -> bool {
        self.terminal.is_some()
    }
    pub(super) fn take_completion(&mut self) -> Option<CommittedAction> {
        self.terminal.take()
    }
}

impl Session {
    pub(crate) async fn finish_dispatch_settled_attempt(
        &self,
        mut owner: FinishOwnership,
    ) -> Result<FinishReport, Error> {
        owner.settle = true;
        self.finish_dispatch_attempt(owner).await
    }
    pub(crate) async fn finish_dispatch_attempt(
        &self,
        owner: FinishOwnership,
    ) -> Result<FinishReport, Error> {
        // The mutation is already on the wire. Queue only read/persistence work;
        // cancellation and abandoned replies must not discard known original facts.
        let observe = CancellationToken::new();
        match self
            .dispatch_read_message(ReadQuery::Finish(Box::new(owner)), &observe)
            .await?
        {
            ReadReply::Finished(report) => Ok(*report),
            _ => Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly)),
        }
    }
}

impl Actor {
    pub(super) async fn dispatch_finish(
        &mut self,
        owner: Box<FinishOwnership>,
    ) -> Result<FinishReport, Error> {
        let settle = owner.settle;
        self.dispatch_finish_mode(owner, settle).await
    }
    pub(super) fn dispatch_finish_mode<'a>(
        &'a mut self,
        mut owner: Box<FinishOwnership>,
        settle: bool,
    ) -> std::pin::Pin<
        Box<impl std::future::Future<Output = Result<FinishReport, Error>> + Send + 'a>,
    > {
        Box::pin(async move {
            owner
                .permit
                .require_original_pair(&owner.before, &owner.draft, &owner.binding)
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            owner
                .permit
                .require_finish_money(owner.money.as_ref())
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            let mutation = self
                .dispatch_reads
                .mutation_send(&owner.draft, &owner.binding, &owner.ack, &self.codec)
                .map_err(Error::before)?;
            let history = self
                .dispatch_reads
                .retained_before_history(&owner.before, &owner.draft, mutation.cursor)
                .map_err(Error::before)?;
            owner
                .draft
                .check_before_wire(
                    &self.codec,
                    self.session_nonce,
                    &history,
                    mutation.cursor,
                    owner.binding.guard().server_time(),
                )
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            let mut report = FinishReport {
                knowledge: owner.permit.native_knowledge(),
                ack_saved: false,
                list_saved: false,
                resources: None,
                paid_saved: false,
                costs_saved: false,
                terminal: None,
                failure: None,
                detail: None,
            };
            let ack = Box::new(OriginalActorAck {
                saved: owner.before.saved.clone(),
                draft: owner.draft.clone(),
                binding: owner.binding.clone(),
                wire_cursor: mutation.cursor,
                packet: owner.ack.clone(),
            });
            let saved_ack = tokio::task::spawn_blocking(move || {
                let result = owner.permit.record_original_ack(*ack);
                (owner, result)
            })
            .await
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
            owner = saved_ack.0;
            if let Err(detail) = saved_ack.1 {
                report.failure = Some(Error::after(Cause::ScopeChanged, Effect::Mutation));
                report.detail = Some(detail);
                return Ok(report);
            }
            report.ack_saved = true;
            #[cfg(all(test, windows))]
            if let Some(hook) = owner.ack_persisted_hook.take() {
                hook(self);
            }
            let observe = CancellationToken::new();
            let (mut sink, _held_receiver) = oneshot::channel::<Result<ReadReply, Error>>();
            let after = match Box::pin(self.dispatch_after(
                owner.before.clone(),
                owner.draft.clone(),
                owner.binding.clone(),
                owner.ack.clone(),
                &owner.rules,
                &observe,
                &mut sink,
            ))
            .await
            {
                Ok(after) => after,
                Err(error) => {
                    report.detail = Some(error.to_string());
                    report.failure = Some(error);
                    return Ok(report);
                }
            };
            let saved_list = tokio::task::spawn_blocking(move || {
                let result = owner.permit.record_original_list(&after);
                (owner, after, result)
            })
            .await
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
            owner = saved_list.0;
            let after = saved_list.1;
            if let Err(detail) = saved_list.2 {
                report.knowledge = owner.permit.native_knowledge();
                report.detail = Some(detail);
                report.failure = Some(Error::after(Cause::ScopeChanged, Effect::Mutation));
                return Ok(report);
            }
            report.list_saved = true;
            report.knowledge = owner.permit.native_knowledge();
            let resources =
                match self.dispatch_resources(after, &observe, &mut sink).await {
                    Ok(resources) => resources,
                    Err(error) => {
                        report.detail = Some(error.to_string());
                        report.failure = Some(error);
                        return Ok(report);
                    }
                };
            report.resources = Some(resources.evidence());
            let costs = match resources.original_costs() {
                Ok(costs) => costs,
                Err(detail) => {
                    report.detail = Some(detail);
                    report.failure = Some(Error::after(Cause::ScopeChanged, Effect::Mutation));
                    return Ok(report);
                }
            };
            // Blocking SQLite and structural replay do not run on the native async executor stack.
            // This Actor still owns its queue and original account/role locks while awaiting persistence.
            let persisted = tokio::task::spawn_blocking(move || {
                let mut costs_saved = false;
                let mut paid_saved = false;
                let result = (|| {
                    owner.permit.record_original_costs(costs)?;
                    costs_saved = true;
                    if let Some(money) = &owner.money {
                        money.record_native_charge(&owner.permit, &resources)?;
                        paid_saved = true;
                    }
                    Ok::<_, String>(())
                })();
                (owner, resources, costs_saved, paid_saved, result)
            })
            .await;
            let (mut owner, resources, costs_saved, paid_saved, result) = match persisted {
                Ok(persisted) => persisted,
                Err(_) => {
                    report.failure = Some(Error::after(Cause::ScopeChanged, Effect::Mutation));
                    report.detail = Some(
                        "Original dispatch cost persistence task ended without a report".into(),
                    );
                    return Ok(report);
                }
            };
            report.costs_saved = costs_saved;
            report.paid_saved = paid_saved;
            if let Err(detail) = result {
                report.detail = Some(detail);
                report.failure = Some(Error::after(Cause::ScopeChanged, Effect::Mutation));
                return Ok(report);
            }
            if settle {
                #[cfg(all(test, windows))]
                if let Some(hook) = owner.completion_hook.take() {
                    hook(self);
                }
                let completion = match self.dispatch_completion(resources) {
                    Ok(completion) => completion,
                    Err(error) => {
                        report.detail = Some(error.to_string());
                        report.failure = Some(error);
                        return Ok(report);
                    }
                };
                let settled = tokio::task::spawn_blocking(move || {
                    owner
                        .permit
                        .complete_original_action(completion, owner.money.as_ref())
                })
                .await;
                match settled {
                    Ok(Ok(terminal)) => report.terminal = Some(terminal),
                    result => {
                        report.failure = Some(Error::after(Cause::ScopeChanged, Effect::Mutation));
                        report.detail = Some(match result {
                            Ok(Err(detail)) => detail,
                            _ => {
                                "Original dispatch terminal persistence task ended without a report"
                                    .into()
                            }
                        });
                    }
                }
            }
            Ok(report)
        })
    }
}
