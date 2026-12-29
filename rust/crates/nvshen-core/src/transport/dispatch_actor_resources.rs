//! Independent post-ACK reads on the original Actor; observations are not terminal permits.
use super::*;
use crate::{
    assets::diamond_history::dispatch_execute_diamonds::DispatchDiamonds,
    dispatch_execute::receipt_binding::{
        costs::{CostInputs, CostTotals},
        progress::IndependentList,
    },
    dispatch_execute::{
        bag::{original_packet, BagError, BagResult, DeltaChain, ObservedDelta},
        EnergyObservation,
    },
};

pub(crate) struct OriginalActorCosts {
    saved: SavedDispatchPlan,
    draft: Draft,
    binding: WireBinding,
    input: CostInputs,
}
impl OriginalActorCosts {
    pub(crate) fn into_inputs(self) -> (SavedDispatchPlan, Draft, WireBinding, CostInputs) {
        (self.saved, self.draft, self.binding, self.input)
    }
}

pub(crate) struct NativeResources {
    _owners: crate::login::service::dispatch_actor_read::HeldSelection,
    after: Box<AfterRead>,
    bag: NativeBagQuiet,
    queries: Vec<ReadStamp>,
    full_assets: Packet,
    diamonds: DispatchDiamonds,
    energy: EnergyObservation,
    inventory: ObservedDelta,
    history: VecDeque<Packet>,
    current: Current,
    clock: NativeTime,
    observed_time: i64,
}

/// Issued only by the original Actor after its actual post-persistence socket drain.
pub(crate) struct OriginalActorCompletion {
    resources: Box<NativeResources>,
}
impl OriginalActorCompletion {
    pub(crate) fn into_resources(self) -> Box<NativeResources> {
        self.resources
    }
}

impl NativeResources {
    pub(crate) fn require_action_pair(
        &self,
        saved: &SavedDispatchPlan,
        draft: &Draft,
        binding: &WireBinding,
    ) -> Result<(), String> {
        self.current.check().map_err(|error| error.to_string())?;
        if !self.after.before.saved.same(saved)
            || !self.after.draft.same(draft)
            || !self.after.binding.receipt_same_lineage(binding)
        {
            return Err("Action completion belongs to another original Actor capture".into());
        }
        Ok(())
    }
    pub(crate) fn original_costs(&self) -> Result<OriginalActorCosts, String> {
        self.current.check().map_err(|error| error.to_string())?;
        let transition = &self.after.transition;
        if !self.diamonds.belongs_to(transition)
            || !self.energy.belongs_to(transition)
            || self.bag.observed_quiet() < QUIET
            || self.after.before.bag.observed_quiet() < QUIET
        {
            return Err("Action resources lost their original native cost owners".into());
        }
        Ok(OriginalActorCosts {
            saved: self.after.before.saved.clone(),
            draft: self.after.draft.clone(),
            binding: self.after.binding.clone(),
            input: CostInputs {
                list: IndependentList::capture(
                    transition,
                    &self.after.history,
                    self.after.observed_time,
                )?,
                history: self.history.clone(),
                before_bag_request: self.after.before.bag.request_cursor(),
                before_bag_end: self.after.before.bag.end_cursor(),
                bag_request: self.bag.request_cursor(),
                bag_end: self.bag.end_cursor(),
                full_assets: self.full_assets.sequence,
                native_time: self.observed_time,
                totals: CostTotals {
                    intelligence: self.energy.amount(),
                    diamonds: self.diamonds.amount(),
                    tickets: self.inventory.tickets_used(),
                    changed_ticket: self.inventory.changed_instance(),
                },
            },
        })
    }
    pub(crate) fn paid_fact(
        &self,
        selection: &crate::economic_callers::dispatch_plan::receipts::ReceiptSelection,
        binding: &WireBinding,
    ) -> Result<(&crate::dispatch_execute::ListTransition, &DispatchDiamonds), String> {
        if !selection.uses_saved(&self.after.before.saved)
            || !selection.draft().same(&self.after.draft)
            || !self.after.binding.receipt_same_lineage(binding)
            || self.after.draft.kind() != crate::dispatch_execute::ActionKind::DiamondRefresh30
            || !self.diamonds.belongs_to(&self.after.transition)
            || self.diamonds.amount() != 30
        {
            return Err(
                "The native debit does not retain this original receipt/draft/guard".into(),
            );
        }
        // These are immutable historical facts, not a fresh permission to send.
        Ok((&self.after.transition, &self.diamonds))
    }
    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        self.current.check().map_err(|error| error.to_string())?;
        self.after.before.admission.check_result_session(session)?;
        self.after
            .before
            .admission
            .check_result_plan(&self.after.before.saved)?;
        self.clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(crate) fn require_confirmation(&self, session: &Session) -> BagResult<()> {
        self.check_current(session)
            .map_err(|_| BagError::Invalidated)?;
        self.after.before.bag.page().require_complete()?;
        self.bag.page().require_complete()
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"dispatch-original-actor-independent-resources",
            "action":self.after.draft.evidence(),
            "wireCursor":self.after.transition.wire_cursor(),
            "ackCursor":self.after.ack.sequence,
            "listRequestCursor":self.after.query.sent.cursor,
            "listCursor":self.after.transition.after_cursor(),
            "bagRequestCursor":self.bag.request_cursor(),
            "bagEndCursor":self.bag.end_cursor(),
            "fullAssetsCursor":self.full_assets.sequence,
            "captureCursor":self.history.back().map(|packet|packet.sequence),
            "independentRequestCommands":self.queries.iter()
                .map(|stamp|stamp.sent.command).collect::<Vec<_>>(),
            "inventory":self.inventory.evidence(),
            "energy":self.energy.evidence(),"diamonds":self.diamonds.evidence(),
            "originalActorCustody":true,"independentListCustody":true,
            "protocolCompleteBag":false,"financialDebitConfirmed":false,
            "durableReceiptConfirmed":false,"grantsReplay":false,
        })
    }
}

impl DispatchReadState {
    fn require_after_read(
        &self,
        after: &AfterRead,
        codec: &Codec,
    ) -> Result<VecDeque<Packet>, Cause> {
        let mutation = self.mutation_send(&after.draft, &after.binding, &after.ack, codec)?;
        let history = self.before_history(&after.before, &after.draft, mutation.cursor)?;
        let query = &after.query;
        if !Arc::ptr_eq(&query.actor, &self.origin)
            || !query.admission.same(&after.before.admission)
            || query.read != Read::List
            || query.sent.command != 23800
            || !query.sent.body.is_empty()
            || query.sent.cursor < after.ack.sequence
            || query.sent.serial <= mutation.serial
            || query.responses.len() != 1
            || query.responses[0].sequence != after.transition.after_cursor()
            || !self.sends.iter().any(|sent| Arc::ptr_eq(sent, &query.sent))
            || after
                .before
                .queries
                .iter()
                .any(|old| Arc::ptr_eq(&old.query_owner, &query.query_owner))
        {
            return Err(Cause::ScopeChanged);
        }
        self.require_original(&query.responses[0])?;
        let observed = OrderList::observe(codec, self.origin.nonce, &query.responses[0])
            .map_err(|_| Cause::InvalidPacket)?;
        if observed.state() != after.transition.after_state()
            || !after.same_action(&after.draft, &after.binding, &after.transition)
        {
            return Err(Cause::ScopeChanged);
        }
        after
            .transition
            .check_bag_native_history(codec, &history)
            .map_err(|_| Cause::ScopeChanged)?;
        Ok(history)
    }

    fn require_resource_queries(
        &self,
        after: &AfterRead,
        bag: &NativeBagQuiet,
        queries: &[ReadStamp],
    ) -> Result<(), Cause> {
        let expected = [Read::Clock, Read::Bag, Read::Clock, Read::Initial];
        if queries.len() != expected.len()
            || bag.request_cursor() < after.query.end_cursor
            || bag.end_cursor() <= bag.request_cursor()
            || !Arc::ptr_eq(&queries[1].query_owner, &bag.stamp.query_owner)
        {
            return Err(Cause::ScopeChanged);
        }
        let mut previous = &after.query;
        for (index, stamp) in queries.iter().enumerate() {
            if stamp.read != expected[index]
                || !Arc::ptr_eq(&stamp.actor, &self.origin)
                || !stamp.admission.same(&after.before.admission)
                || previous.sent.serial.checked_add(1) != Some(stamp.sent.serial)
                || previous.end_cursor > stamp.sent.cursor
                || stamp.end_cursor > self.cursor
                || !self.sends.iter().any(|sent| Arc::ptr_eq(sent, &stamp.sent))
                || after
                    .before
                    .queries
                    .iter()
                    .chain(std::iter::once(&after.query))
                    .chain(queries[..index].iter())
                    .any(|old| Arc::ptr_eq(&old.query_owner, &stamp.query_owner))
            {
                return Err(Cause::ScopeChanged);
            }
            for packet in &stamp.responses {
                self.require_original(packet)?;
            }
            previous = stamp;
        }
        Ok(())
    }
}

impl Actor {
    pub(super) fn dispatch_completion(
        &mut self,
        resources: Box<NativeResources>,
    ) -> Result<OriginalActorCompletion, Error> {
        self.drain_scope_input()
            .map_err(|failure| Error::after(failure.cause, Effect::Mutation))?;
        let (guard, _) = self
            .dispatch_result_context(
                &resources.after.before.admission,
                &CancellationToken::new(),
                false,
                false,
            )
            .map_err(|cause| Error::after(cause, Effect::Mutation))?
            .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        resources
            .current
            .check()
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        if !Arc::ptr_eq(&resources.current.actor, &self.dispatch_reads.origin)
            || self.sequence != resources.history.back().map_or(0, |packet| packet.sequence)
            || self.dispatch_reads.epoch != self.inventory_epoch.load(Ordering::SeqCst)
            || crate::spending::server_day(guard.server_time()).ok()
                != Some(resources.after.draft.context().service_day())
        {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        resources
            .original_costs()
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        Ok(OriginalActorCompletion { resources })
    }

    pub(super) fn dispatch_resources<'a>(
        &'a mut self,
        after: Box<AfterRead>,
        cancel: &'a CancellationToken,
        reply: &'a mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> std::pin::Pin<
        Box<impl std::future::Future<Output = Result<Box<NativeResources>, Error>> + Send + 'a>,
    > {
        Box::pin(async move {
            self.dispatch_reads
                .require_after_read(&after, &self.codec)
                .map_err(Error::before)?;
            let admission = &after.before.admission;
            let owners = admission
                .retain_result_owners()
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            let mut queries = vec![
                self.dispatch_result_read(admission, Read::Clock, cancel, reply)
                    .await?,
            ];
            self.dispatch_reads
                .require_after_read(&after, &self.codec)
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
            let bag = self.dispatch_result_bag_read(admission, cancel, reply).await?;
            queries.push(bag.stamp.clone());
            queries.push(
                self.dispatch_result_read(admission, Read::Clock, cancel, reply)
                    .await?,
            );
            let initial = self
                .dispatch_result_read(admission, Read::Initial, cancel, reply)
                .await?;
            let full = initial
                .responses
                .iter()
                .find(|packet| packet.command == 10302)
                .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?
                .clone();
            queries.push(initial);
            let (guard, clock) = self
                .dispatch_result_context(admission, cancel, reply.is_closed(), false)
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?
                .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
            let history = self
                .dispatch_reads
                .require_after_read(&after, &self.codec)
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
            self.dispatch_reads
                .require_resource_queries(&after, &bag, &queries)
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
            if full.sequence <= bag.end_cursor()
                || history.iter().any(|packet| {
                    packet.sequence > full.sequence && matches!(packet.command, 10302 | 10305)
                })
            {
                return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
            }
            after
                .transition
                .after_state()
                .check_maturation(guard.server_time())
                .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
            let diamonds = DispatchDiamonds::observe(
                &after.transition,
                &after.before.diamonds,
                &self.diamonds.snapshot(),
            )
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
            let energy = EnergyObservation::observe(
                &after.transition,
                &after.binding,
                &self.codec,
                &history,
                &full,
            )
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
            let mut chain = DeltaChain::new(after.before.bag.page(), after.draft.kind());
            for packet in history
                .iter()
                .filter(|packet| packet.sequence > after.before.bag.end_cursor())
            {
                if packet.sequence <= after.transition.wire_cursor() {
                    if matches!(packet.command, 10500..=10512) {
                        return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
                    }
                } else if packet.sequence <= bag.request_cursor() {
                    if matches!(packet.command, 10510..=10512) {
                        chain
                            .apply(&self.codec, packet)
                            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
                    } else if matches!(packet.command, 10500..=10509) {
                        return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
                    }
                } else if matches!(packet.command, 10500 | 10504) {
                    if !bag
                        .page()
                        .frames()
                        .iter()
                        .any(|original| original_packet(original, packet))
                    {
                        return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
                    }
                } else if matches!(packet.command, 10501..=10512) {
                    return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
                }
            }
            let inventory = chain
                .finish(after.before.bag.page(), bag.page())
                .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
            Ok(Box::new(NativeResources {
                _owners: owners,
                after,
                bag,
                queries,
                full_assets: full,
                diamonds,
                energy,
                inventory,
                history,
                current: self
                    .dispatch_reads
                    .current()
                    .map_err(|cause| Error::after(cause, Effect::ReadOnly))?,
                clock,
                observed_time: guard.server_time(),
            }))
        })
    }
}
