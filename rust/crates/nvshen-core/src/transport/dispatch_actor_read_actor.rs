//! The methods in this child operate the ORIGINAL Actor/socket and fixed original collector.
use super::*;

impl Actor {
    #[inline(never)]
    pub(in crate::transport) fn dispatch_read_message<'a>(
        &'a mut self,message:DispatchReadMessage,
    )->std::pin::Pin<Box<dyn std::future::Future<Output=bool>+Send+'a>> {
        Box::pin(self.dispatch_read_message_inner282(message))
    }
    async fn dispatch_read_message_inner282(
        &mut self,
        message: DispatchReadMessage,
    ) -> bool {
        let DispatchReadMessage {
            query,
            cancel,
            mut reply,
        } = message;
        let finishing = matches!(&query, ReadQuery::Finish(_));
        if !finishing && (cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled()) {
            let _ = reply.send(Err(Error::before(Cause::Cancelled)));
            return false;
        }
        let serial_before = self.dispatch_reads.send_serial;
        let result = self.dispatch_query_owned286(query,&cancel,&mut reply).await;
        let result = result.map_err(|error| {
            if error.outcome == Outcome::NotSent && self.dispatch_reads.send_serial > serial_before
            {
                Error::after(error.cause, Effect::ReadOnly)
            } else {
                error
            }
        });
        let refusal = match &result {
            Ok(ReadReply::Preparation(outcome)) => match &**outcome {
                AttemptPreparation::NotSent { cause, .. } => Some(*cause),
                AttemptPreparation::Ready(_) => None,
            },
            _ => None,
        };
        let fatal = matches!(&result, Err(error) if error.outcome != Outcome::NotSent
            || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected))
            || matches!(refusal, Some(Cause::InvalidPacket | Cause::Disconnected))
            || matches!(&result,Ok(ReadReply::Finished(report)) if report.fatal())
            || matches!(&result,Ok(ReadReply::Action(report)) if report.fatal());
        let fatal = fatal || matches!(&result,Ok(ReadReply::Loop(report)) if report.fatal());
        if fatal && self.diagnostic.get().is_none() {
            let cause = match &result {
                Err(error) => Some(error.cause),
                Ok(ReadReply::Preparation(_)) => refusal,
                Ok(ReadReply::Finished(report)) => report.failure().map(|error| error.cause),
                Ok(ReadReply::Action(report)) => report.failure().map(|error| error.cause),
                Ok(ReadReply::Loop(report)) => report.failure().map(|error| error.cause),
                _ => None,
            };
            if let Some(cause) = cause {
                let command = self
                    .dispatch_reads
                    .sends
                    .back()
                    .map_or(23800, |sent| sent.command);
                let spec = RequestSpec {
                    command,
                    expected: if command == 10300 { 10302 } else { command },
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(if command == 10500 { 20 } else { 6 }),
                };
                let _: Result<(), Error> = self.terminal_result(
                    if command == 10500 {
                        ClosePhase::BagCollection
                    } else {
                        ClosePhase::Request
                    },
                    spec,
                    Err(TerminalFailure::after(cause.into(), Effect::ReadOnly)),
                );
            }
        }
        let _ = reply.send(result);
        fatal
    }

    #[inline(never)]
    fn dispatch_query_owned286<'a>(
        &'a mut self,query:ReadQuery,cancel:&'a CancellationToken,
        reply:&'a mut oneshot::Sender<Result<ReadReply,Error>>,
    )->std::pin::Pin<Box<dyn std::future::Future<Output=Result<ReadReply,Error>>+Send+'a>> {
        match query {
            ReadQuery::Monitor {admission,saved,rules}=>Box::pin(async move {
                Box::pin(self.dispatch_monitor(admission,saved,&rules,cancel,reply)).await.map(|value| ReadReply::Monitor(Box::new(value)))
            }),
            ReadQuery::Loop(input)=>Box::pin(async move {
                Box::pin(self.dispatch_action_loop(*input,cancel,reply)).await.map(|value| ReadReply::Loop(Box::new(value)))
            }),
            ReadQuery::Action(input)=>Box::pin(async move {
                Box::pin(self.dispatch_action(*input,cancel,reply)).await.map(|value| ReadReply::Action(Box::new(value)))
            }),
            ReadQuery::Finish(owner)=>Box::pin(async move {
                self.dispatch_finish(owner).await.map(|value| ReadReply::Finished(Box::new(value)))
            }),
            ReadQuery::Before {admission,rules}=>Box::pin(async move {
                self.dispatch_before_plan(admission,&rules,cancel,reply,None).await.map(ReadReply::Before)
            }),
            ReadQuery::PostSql {before,draft,binding,handoff}=>Box::pin(async move {
                Box::pin(self.dispatch_post_sql(before,draft,binding,handoff,cancel,reply)).await.map(ReadReply::PostSql)
            }),
            ReadQuery::Resources {after}=>Box::pin(async move {
                self.dispatch_resources(after,cancel,reply).await.map(ReadReply::Resources)
            }),
            ReadQuery::PrepareAttempt {before,draft,binding,handoff}=>Box::pin(async move {
                Box::pin(self.dispatch_prepare_attempt(&before,&draft,&binding,handoff,cancel,reply)).await.map(|value| ReadReply::Preparation(Box::new(value)))
            }),
            ReadQuery::After {before,draft,binding,ack,rules}=>Box::pin(async move {
                self.dispatch_after(Box::new(before),draft,binding,ack,&rules,cancel,reply).await.map(ReadReply::After)
            }),
        }
    }

    async fn dispatch_post_sql(
        &mut self,
        before: BeforeRead,
        draft: Draft,
        binding: WireBinding,
        mut handoff: MutationHandoff,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<Box<PostSqlRead>, Error> {
        Box::pin(self.dispatch_post_sql_ref(&before, &draft, &binding, &mut handoff, cancel, reply)).await
    }

    pub(super) async fn dispatch_prepare_attempt(
        &mut self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        mut handoff: MutationHandoff,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<AttemptPreparation, Error> {
        handoff
            .require_native_pair(&before.saved, draft, binding)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        self.dispatch_reads
            .require_unsent_history(before, draft, binding)
            .map_err(Error::before)?;
        match Box::pin(self.dispatch_post_sql_ref(before, draft, binding, &mut handoff, cancel, reply)).await {
            Ok(observed) => Ok(AttemptPreparation::Ready(observed)),
            Err(error) => {
                // SQL/native rejection is NotSent only with original outbound-history custody.
                self.dispatch_reads
                    .require_unsent_history(before, draft, binding)
                    .map_err(Error::before)?;
                let proof = OriginalActorUnsent {
                    saved: before.saved.clone(),
                    draft: draft.clone(),
                    binding: binding.clone(),
                    reason: format!(
                        "Original Actor refused before dispatch signature: {}",
                        error.cause
                    ),
                };
                handoff
                    .native_not_sent(proof)
                    .map(|proof| AttemptPreparation::NotSent {
                        proof,
                        cause: error.cause,
                    })
                    .map_err(|_| Error::before(Cause::ScopeChanged))
            }
        }
    }

    async fn dispatch_post_sql_ref(
        &mut self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        handoff: &mut MutationHandoff,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<Box<PostSqlRead>, Error> {
        #[cfg(all(test,windows))]
        let _dispatch_post_sql_cost_at = std::time::Instant::now();
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=post-sql point=entry elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_post_sql_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        super::festivalclaim_wire::observed("dispatch-post-sql.read-owners",handoff
            .require_read_owners(&before.saved, draft, binding))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=post-sql point=read-owners-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_post_sql_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        // SQL can wait while native input arrives. The original socket drain must follow it.
        let mut checked = super::festivalclaim_wire::observed("dispatch-post-sql.attempted-queue",handoff
            .recheck_attempted_after_queue())
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=post-sql point=attempted-queue-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_post_sql_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        self.dispatch_refresh_action_clock(&before.admission, cancel, reply).await?;
        let (guard, clock) = super::festivalclaim_wire::observed("dispatch-post-sql.current-context",self
            .dispatch_read_context(&before.admission, cancel, reply.is_closed(), false))
            .map_err(Error::before)?
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=post-sql point=current-context-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_post_sql_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let history = super::festivalclaim_wire::observed("dispatch-post-sql.before-history",self
            .dispatch_reads
            .before_history(before, draft, self.sequence))
            .map_err(Error::before)?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=post-sql point=history-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_post_sql_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        super::festivalclaim_wire::observed("dispatch-post-sql.context-current",before
            .context
            .check_read_current(&self.codec, &history, self.sequence, guard.server_time()))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        super::festivalclaim_wire::observed("dispatch-post-sql.receipt-scope",binding
            .receipt_scope(draft))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let structural = super::festivalclaim_wire::observed("dispatch-post-sql.structural-window",checked
            .observe_structural_window(
                &self.codec,
                self.session_nonce,
                &history,
                self.sequence,
                guard.server_time(),
            ))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=post-sql point=structural-window-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_post_sql_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        super::festivalclaim_wire::observed("dispatch-post-sql.admission-current",before
            .admission
            .recheck())
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        Ok(Box::new(PostSqlRead {
            before: Box::new(before.clone()),
            draft: draft.clone(),
            binding: binding.clone(),
            checked,
            structural,
            current: super::festivalclaim_wire::observed("dispatch-post-sql.read-current",self.dispatch_reads.current()).map_err(Error::before)?,
            cursor: self.sequence,
            clock,
        }))
    }

    pub(super) async fn dispatch_refresh_action_clock(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<(), Error> {
        if self.native_clock.as_ref().is_some_and(|clock|
            clock.original_sampled_at().elapsed() >= crate::run_scope::NATIVE_CLOCK_MAX_AGE / 2)
        {
            // Local receipt work can age the sample without changing the
            // draft. The original day, role and receive history still gate it.
            self.dispatch_new_read(admission, Read::Clock, cancel, reply).await?;
        }
        Ok(())
    }

    // May be reused after the ORIGINAL receipt SQL wait; no earlier cache/time is an argument.
    pub(in crate::transport) fn dispatch_read_context(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        closed: bool,
        clock_only: bool,
    ) -> Result<Option<(SendGuard, NativeTime)>, Cause> {
        self.dispatch_read_context_kind(admission, cancel, closed, clock_only, false)
    }

    pub(super) fn dispatch_result_context(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        closed: bool,
        clock_only: bool,
    ) -> Result<Option<(SendGuard, NativeTime)>, Cause> {
        self.dispatch_read_context_kind(admission, cancel, closed, clock_only, true)
    }

    fn dispatch_read_context_kind(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        closed: bool,
        clock_only: bool,
        result_only: bool,
    ) -> Result<Option<(SendGuard, NativeTime)>, Cause> {
        self.dispatch_read_context_checked(
            cancel, closed, clock_only, admission,
            || if result_only { admission.check_result_custody() } else { admission.recheck() },
        )
    }

    fn dispatch_read_context_checked(
        &mut self,
        cancel: &CancellationToken,
        closed: bool,
        clock_only: bool,
        admission: &ReadAdmission,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<(SendGuard, NativeTime)>, Cause> {
        if cancel.is_cancelled() || closed || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        super::festivalclaim_wire::observed("dispatch-context.admission",check())
            .map_err(|_| Cause::ScopeChanged)?;
        super::festivalclaim_wire::observed("dispatch-context.legacy-absence",crate::login::legacy_process::ensure_absent()).map_err(|_| Cause::ScopeChanged)?;
        super::festivalclaim_wire::observed("dispatch-context.input-drain",self.drain_scope_input()).map_err(|failure| failure.cause)?;
        super::festivalclaim_wire::observed("dispatch-context.live-current",admission.recheck_live()).map_err(|_| Cause::ScopeChanged)?;
        super::festivalclaim_wire::observed("dispatch-context.tracker-current",self.dispatch_reads.check())?;
        if self.dispatch_reads.cursor != self.sequence
            || self.dispatch_reads.epoch != self.inventory_epoch.load(Ordering::SeqCst)
            || cancel.is_cancelled()
            || self.stop.is_cancelled()
            || closed
        {
            #[cfg(all(test,windows))]
            eprintln!("[dispatch-context-refusal] point=cursor-epoch-or-liveness cursor={} sequence={} tracked_epoch={} current_epoch={} cancelled={} stopped={} closed={}",self.dispatch_reads.cursor,self.sequence,self.dispatch_reads.epoch,self.inventory_epoch.load(Ordering::SeqCst),cancel.is_cancelled(),self.stop.is_cancelled(),closed);
            return Err(Cause::ScopeChanged);
        }
        if clock_only {
            super::festivalclaim_wire::observed("dispatch-context.clock-query-precheck",admission.scope().clock_query_precheck(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
            ))?;
            Ok(None)
        } else {
            super::festivalclaim_wire::observed("dispatch-context.scope-current",admission
                .scope()
                .check_actor(
                    &self.codec,
                    self.session_nonce,
                    self.latest_role.as_ref(),
                    self.native_clock.as_ref(),
                    self.activity_epoch.load(Ordering::SeqCst),
                ))
                .map(Some)
        }
    }

    pub(super) async fn dispatch_new_read(
        &mut self,
        admission: &ReadAdmission,
        read: Read,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<ReadStamp, Error> {
        Box::pin(self.dispatch_fixed_read_kind(admission, read, cancel, reply, false)).await
    }

    pub(super) async fn dispatch_result_read(
        &mut self,
        admission: &ReadAdmission,
        read: Read,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<ReadStamp, Error> {
        if !matches!(read, Read::Clock | Read::List | Read::Initial) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Box::pin(self.dispatch_fixed_read_kind(admission, read, cancel, reply, true)).await
    }

    async fn dispatch_fixed_read_kind(
        &mut self,
        admission: &ReadAdmission,
        read: Read,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
        result_only: bool,
    ) -> Result<ReadStamp, Error> {
        // Recheck the saved selection and account file before each socket read.
        let check = || if result_only { admission.check_result_custody() } else { admission.check_new_work() };
        self.dispatch_read_context_checked(cancel, reply.is_closed(), read == Read::Clock, admission, check)
            .map_err(Error::before)?;
        let command = read.command();
        if read == Read::Bag {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let bundled = Codec::bundled().map_err(|_| Error::before(Cause::InvalidPacket))?;
        let key = command.to_string();
        if serde_json::to_value(self.codec.schema.send.get(&key)).ok()
            != serde_json::to_value(bundled.schema.send.get(&key)).ok()
        {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let body = self
            .codec
            .encode(command, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if !body.is_empty() {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let pending = self
            .dispatch_reads
            .pending(admission, read)
            .map_err(Error::before)?;
        let spec = read.spec();
        let stop = self.stop.clone();
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let work = async {
            // A manual daily run already tracks the live role and asset updates.
            // Other entries need their own independent pair for the monitor.
            if read == Read::Initial && admission.entry() != Entry::ManualDaily {
                Box::pin(self.send_inner(command, &body, AssetRead::Server)).await?;
            } else {
                self.send(command, &body).await?;
            }
            let sent = self
                .dispatch_reads
                .mark_sent(pending)
                .map_err(Failure::from)?;
            let mut responses = Vec::new();
            loop {
                let packet = self.read_actor_packet().await?;
                let related = read.responses().contains(&packet.command);
                self.remember(packet.clone())?;
                if related {
                    state::native(&self.codec, &packet).map_err(Failure::from)?;
                    if responses
                        .iter()
                        .any(|old: &Packet| old.command == packet.command)
                    {
                        return Err(Failure::from(Cause::InvalidPacket));
                    }
                    responses.push(packet);
                    if responses.len() == read.responses().len() {
                        return self
                            .dispatch_reads
                            .finish(&self.codec, sent, responses)
                            .map_err(Failure::from);
                    }
                }
            }
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            _ = reply.closed() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            result = tokio::time::timeout(spec.timeout, work) => match result {
                Ok(Ok(stamp)) => Ok(stamp),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let stamp = self.terminal_result(ClosePhase::Request, spec, result)?;
        let context = if result_only || admission.read_check().is_some() {
            self.dispatch_read_context_checked(cancel, reply.is_closed(), false, admission, check)
        } else {
            // Preparation and monitor reads keep the stamp private until the
            // next full pre-read check or the full snapshot publication check.
            self.dispatch_read_context_checked(cancel, reply.is_closed(), false, admission, || Ok(()))
        };
        context.map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(stamp)
    }

    pub(super) async fn dispatch_bag_read(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<NativeBagQuiet, Error> {
        Box::pin(self.dispatch_bag_read_kind(admission, cancel, reply, false)).await
    }

    pub(super) async fn dispatch_result_bag_read(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<NativeBagQuiet, Error> {
        Box::pin(self.dispatch_bag_read_kind(admission, cancel, reply, true)).await
    }

    async fn dispatch_bag_read_kind(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
        result_only: bool,
    ) -> Result<NativeBagQuiet, Error> {
        self.dispatch_read_context_kind(admission, cancel, reply.is_closed(), false, result_only)
            .map_err(Error::before)?;
        let hook = self
            .dispatch_reads
            .bag_hook(admission)
            .map_err(Error::before)?;
        let spec = Read::Bag.spec();
        let stop = self.stop.clone();
        self.trace
            .begin(ClosePhase::BagCollection, CloseStage::Encoding);
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            _ = reply.closed() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            result = tokio::time::timeout(spec.timeout, self.collect_bag_tracked(10500, Some(hook))) => match result {
                Ok(Ok(_)) => self.dispatch_reads.take_bag(admission)
                    .map_err(|cause| TerminalFailure::after(cause.into(), Effect::ReadOnly)),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let bag = self.terminal_result(ClosePhase::BagCollection, spec, result)?;
        self.dispatch_read_context_kind(admission, cancel, reply.is_closed(), false, result_only)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(bag)
    }

    #[inline(never)]
    pub(super) fn dispatch_before_plan<'a>(
        &'a mut self,admission:ReadAdmission,rules:&'a Rules,cancel:&'a CancellationToken,
        reply:&'a mut oneshot::Sender<Result<ReadReply,Error>>,original:Option<&'a SavedDispatchPlan>,
    )->std::pin::Pin<Box<dyn std::future::Future<Output=Result<Box<BeforeRead>,Error>>+Send+'a>> {
        Box::pin(self.dispatch_before_plan_inner284(admission,rules,cancel,reply,original))
    }
    async fn dispatch_before_plan_inner284(
        &mut self,
        admission: ReadAdmission,
        rules: &Rules,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
        original: Option<&SavedDispatchPlan>,
    ) -> Result<Box<BeforeRead>, Error> {
        #[cfg(all(test,windows))]
        let _dispatch_before_cost_at = std::time::Instant::now();
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=entry elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        admission
            .require_execution()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        // A second plan follows the initial order/claim reads almost immediately.
        // Space its first clock request without delaying settlement after a write.
        if original.is_some() && admission.entry() == Entry::ManualDaily {
            if let Some(sampled) = self.native_clock.as_ref().map(|c| c.original_sampled_at()) {
                if sampled.elapsed() < Duration::from_millis(4800) {
                    self.wait_daily_clock(sampled, Instant::now()+Duration::from_secs(6), cancel)
                        .await.map_err(Error::before)?;
                }
            }
        }
        let mut queries = vec![
            self.dispatch_new_read(&admission, Read::Clock, cancel, reply)
                .await?,
        ];
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=first-clock-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        admission.check_new_work().map_err(|_| Error::before(Cause::ScopeChanged))?;
        let bag = self.dispatch_bag_read(&admission, cancel, reply).await?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=bag-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        admission.check_new_work()
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        queries.push(bag.stamp.clone());
        queries.push(
            self.dispatch_new_read(&admission, Read::Clock, cancel, reply)
                .await?,
        );
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=second-clock-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let daily = if admission.entry() == Entry::Daily {
            let stamp = self
                .dispatch_new_read(&admission, Read::Daily, cancel, reply)
                .await?;
            let row =
                crate::free_rewards::dispatch_read_daily_row(&self.codec, &stamp.responses[0])
                    .inspect_err(|reason|eprintln!("派遣日常进度：{reason}")).map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
            let daily = NativeDaily {
                admission: admission.clone(),
                stamp: stamp.clone(),
                row,
            };
            queries.push(stamp);
            Some(daily)
        } else {
            None
        };
        let saved = match original {
            Some(original) => admission.continue_plan(original, daily.as_ref()),
            None => admission.selected_plan(daily.as_ref()),
        }
        .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=saved-plan-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let initial = self
            .dispatch_new_read(&admission, Read::Initial, cancel, reply)
            .await?;
        let role = initial
            .responses
            .iter()
            .find(|packet| packet.command == 10301)
            .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?
            .clone();
        let assets = initial
            .responses
            .iter()
            .find(|packet| packet.command == 10302)
            .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?
            .clone();
        queries.push(initial);
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=initial-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let roster = self
            .dispatch_new_read(&admission, Read::Roster, cancel, reply)
            .await?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=roster-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let activity = self
            .dispatch_new_read(&admission, Read::Activity, cancel, reply)
            .await?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=activity-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        let list = self
            .dispatch_new_read(&admission, Read::List, cancel, reply)
            .await?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=list-done elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        admission
            .recheck_plan(&saved)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        let (guard, clock) = self
            .dispatch_read_context(&admission, cancel, reply.is_closed(), false)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?
            .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        let context = DispatchContext::observe(
            &self.codec,
            self.session_nonce,
            admission.account(),
            admission.channel(),
            admission.role(),
            guard.server_time(),
            &role,
            &assets,
            &roster.responses[0],
            &activity.responses[0],
            &list.responses[0],
            rules,
        )
        .inspect_err(|reason|eprintln!("派遣列表与伙伴：{reason}")).map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        queries.extend([roster, activity, list]);
        if context
            .read_anchors()
            .iter()
            .any(|packet| packet.sequence <= bag.end_cursor())
        {
            return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
        }
        let history = self
            .dispatch_reads
            .history_from(
                bag.request_cursor()
                    .checked_add(1)
                    .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?,
            )
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        context
            .check_read_current(&self.codec, &history, self.sequence, guard.server_time())
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        if history.iter().any(|packet| {
            packet.sequence > bag.end_cursor() && (matches!(packet.command, 10500..=10509) || (!crate::spending::is_full_approval_active() && matches!(packet.command, 10510..=10512)))
        }) {
            return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
        }
        if let Some(daily) = &daily {
            if history.iter().any(|packet| {
                packet.sequence > daily.stamp.end_cursor
                    && matches!(packet.command, 10400 | 10403 | 10409)
            }) {
                return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
            }
        }
        admission
            .check_new_work()
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        #[cfg(all(test,windows))]
        { eprintln!("[dispatch-cost-point] phase=before point=return elapsed_us={} receive_sequence={} native_sampled_at={:?} native_age_us={:?}",_dispatch_before_cost_at.elapsed().as_micros(),self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at()),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros())); }
        Ok(Box::new(BeforeRead {
            admission,
            saved,
            context,
            bag,
            daily,
            queries,
            current: self
                .dispatch_reads
                .current()
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?,
            cursor: self.sequence,
            clock,
            diamonds: self.diamonds.snapshot(),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn dispatch_after(
        &mut self,
        before: Box<BeforeRead>,
        draft: Draft,
        binding: WireBinding,
        ack: Packet,
        rules: &Rules,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<Box<AfterRead>, Error> {
        before
            .admission
            .check_result_plan(&before.saved)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let mutation = self
            .dispatch_reads
            .mutation_send(&draft, &binding, &ack, &self.codec)
            .map_err(Error::before)?;
        self.dispatch_reads
            .before_history(&before, &draft, mutation.cursor)
            .map_err(Error::before)?;
        match self.dispatch_result_context(&before.admission, cancel, reply.is_closed(), false) {
            Ok(_) => {}
            Err(Cause::ScopeChanged) => {
                let now = before
                    .clock
                    .dispatch_post_ack_read_time(self.session_nonce, self.native_clock.as_ref())
                    .map_err(Error::before)?;
                if crate::spending::server_day(now).ok() != Some(before.context.service_day()) {
                    return Err(Error::before(Cause::ScopeChanged));
                }
                self.dispatch_result_read(&before.admission, Read::Clock, cancel, reply)
                    .await?;
            }
            Err(cause) => return Err(Error::before(cause)),
        }
        let stamp = self
            .dispatch_result_read(&before.admission, Read::List, cancel, reply)
            .await?;
        if stamp.sent.cursor < ack.sequence || stamp.sent.serial <= mutation.serial {
            return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
        }
        before
            .admission
            .check_result_plan(&before.saved)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        let (guard, clock) = self
            .dispatch_result_context(&before.admission, cancel, reply.is_closed(), false)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?
            .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        let history = self
            .dispatch_reads
            .before_history(&before, &draft, mutation.cursor)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        let list = OrderList::observe(&self.codec, self.session_nonce, &stamp.responses[0])
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        let transition = ListTransition::recognize(
            &draft,
            &self.codec,
            self.session_nonce,
            mutation.cursor,
            &ack,
            &list,
            &history,
            guard.server_time(),
            rules,
        )
        .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        // Reuse the original bag/list post-list invalidation predicate too.
        transition
            .check_bag_native_history(&self.codec, &history)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        if self.sequence != history.back().map_or(0, |packet| packet.sequence) {
            return Err(Error::after(Cause::ScopeChanged, Effect::ReadOnly));
        }
        Ok(Box::new(AfterRead {
            before,
            draft,
            binding,
            ack,
            query: stamp,
            transition,
            history,
            current: self
                .dispatch_reads
                .current()
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?,
            clock,
            observed_time: guard.server_time(),
        }))
    }
}
