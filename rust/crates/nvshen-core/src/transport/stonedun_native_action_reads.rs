//! Phase-bound ORIGINAL reads and immutable post-result/resource witnesses.
use super::*;

impl ReadState {
    pub(super) fn action_history(&self, owner: &ActionOwner) -> Result<Vec<Packet>, Cause> {
        let window = self.window()?;
        if !Arc::ptr_eq(&window.owner, &owner.0.before.0.window)
            || !window.admission.same(&owner.0.invocation.0.admission)
            || !Arc::ptr_eq(&self.origin, &owner.0.before.0.current.origin)
            || window.frames.len() > HISTORY_FRAMES || window.bytes > HISTORY_BYTES
        { return Err(Cause::ScopeChanged); }
        let mut cursor = window.first_cursor;
        let mut inventory = window.inventory_epoch;
        let mut previous_at = None;
        for row in &window.frames {
            if cursor.checked_add(1) != Some(row.packet.sequence)
                || row.activity_epoch != window.activity_epoch
                || row.inventory_epoch < inventory
                || previous_at.is_some_and(|at| row.at < at)
            { return Err(Cause::ScopeChanged); }
            cursor = row.packet.sequence;
            inventory = row.inventory_epoch;
            previous_at = Some(row.at);
        }
        if cursor != self.cursor { return Err(Cause::ScopeChanged); }
        for retained in owner.0.before.0.frames.iter() {
            if !window.frames.iter().any(|row| state::original(&row.packet, &retained.packet)) {
                return Err(Cause::ScopeChanged);
            }
        }
        Ok(window.frames.iter().map(|row| row.packet.clone()).collect())
    }

    fn action_pending(&self, owner: &ActionOwner, read: Read) -> Result<Pending, Cause> {
        let window = self.window()?;
        owner.check_original().map_err(|_| Cause::ScopeChanged)?;
        owner.0.invocation.0.admission.check_result_live().map_err(|_| Cause::ScopeChanged)?;
        if self.action.as_ref().is_none_or(|active| !active.same(owner))
            || !window.admission.same(&owner.0.invocation.0.admission)
        { return Err(Cause::ScopeChanged); }
        Ok(Pending {
            origin:self.origin.clone(), window:window.owner.clone(),
            admission:window.admission.clone(), owner:Arc::new(()),
            read, cursor:self.cursor, serial:self.serial,
        })
    }

    fn mark_action_sent(&self, pending: Pending) -> Result<Sent, Cause> {
        let window = self.window()?;
        let outbound = window.sends.last().ok_or(Cause::ScopeChanged)?;
        if !Arc::ptr_eq(&pending.origin, &self.origin)
            || !Arc::ptr_eq(&pending.window, &window.owner)
            || !pending.admission.same(&window.admission)
            || pending.serial.checked_add(1) != Some(self.serial)
            || outbound.serial != self.serial || outbound.cursor != pending.cursor
            || self.cursor != pending.cursor || outbound.command != pending.read.command()
            || !outbound.body.is_empty()
        { return Err(Cause::ScopeChanged); }
        Ok(Sent { pending, outbound:outbound.clone() })
    }

    fn finish_action_query(
        &self, codec: &Codec, sent: Sent, responses: Vec<Packet>,
    ) -> Result<QueryStamp, Cause> {
        let window = self.window.as_ref().ok_or(Cause::ScopeChanged)?;
        if !Arc::ptr_eq(&sent.pending.origin, &self.origin)
            || !Arc::ptr_eq(&sent.pending.window, &window.owner)
            || !sent.pending.admission.same(&window.admission)
            || sent.outbound.serial != self.serial
            || window.sends.last().is_none_or(|last| !Arc::ptr_eq(last, &sent.outbound))
            || responses.len() != sent.pending.read.responses().len()
        { return Err(Cause::ScopeChanged); }
        for command in sent.pending.read.responses() {
            if responses.iter().filter(|packet| packet.command == *command).count() != 1 {
                return Err(Cause::InvalidPacket);
            }
        }
        for packet in &responses {
            state::native(codec, packet)?;
            let retained = window.frames.iter().find(|row| state::original(&row.packet, packet))
                .ok_or(Cause::ScopeChanged)?;
            sent.pending.admission.check_original_received_time(
                retained.native.as_ref().ok_or(Cause::ScopeChanged)?,
                retained.original_at, retained.activity_epoch,
            )?;
            if packet.sequence <= sent.outbound.cursor || packet.sequence > self.cursor {
                return Err(Cause::ScopeChanged);
            }
        }
        sent.pending.admission.check_original_custody().map_err(|_| Cause::ScopeChanged)?;
        Ok(QueryStamp {
            origin:self.origin.clone(), window:sent.pending.window,
            admission:sent.pending.admission, owner:sent.pending.owner,
            read:sent.pending.read, outbound:sent.outbound,
            responses, end_cursor:self.cursor,
        })
    }

    fn original_mutation(
        &self, owner: &ActionOwner, codec: &Codec,
    ) -> Result<Arc<OriginalSend>, Cause> {
        let window = self.window()?;
        let mut candidates = window.sends.iter().filter(|send| {
            send.command == owner.proposal().command().id()
        });
        let outbound = candidates.next().ok_or(Cause::ScopeChanged)?;
        if candidates.next().is_some()
            || outbound.serial <= owner.0.before.0.last_serial
            || outbound.cursor < owner.0.before.0.cursor
            || outbound.body.as_ref() != codec.encode(
                outbound.command, &owner.proposal().request_values(),
            ).map_err(|_| Cause::InvalidPacket)?
            || outbound.wire.is_empty() || owner.0.wire.load(Ordering::SeqCst) != 2
        { return Err(Cause::ScopeChanged); }
        Ok(outbound.clone())
    }

    fn retained_time(&self, packet: &Packet) -> Result<NativeTime, Cause> {
        self.window()?.frames.iter().find(|row| state::original(&row.packet, packet))
            .and_then(|row| row.native.clone()).ok_or(Cause::ScopeChanged)
    }
}

impl Actor {
    fn stonedun_result_context(
        &mut self, owner: &ActionOwner, cancel: &CancellationToken,
        closed: bool, clock_only: bool, drain: bool,
    ) -> Result<(Option<StonedunResultGuard>, Option<NativeTime>), Error> {
        if cancel.is_cancelled() || closed || self.stop.is_cancelled() {
            return Err(Error::after(Cause::Cancelled, Effect::Mutation));
        }
        owner.check_original().map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        let admission = &owner.0.invocation.0.admission;
        admission.check_result_live().map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        if drain {
            self.drain_scope_input().map_err(|error| Error::after(error.cause, Effect::Mutation))?;
            if !self.buffer.is_empty() {
                return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
            }
        }
        self.stonedun_reads.action_history(owner)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        if clock_only {
            admission.result_clock_precheck(&self.codec, self.session_nonce, self.latest_role.as_ref())
                .map_err(|cause| Error::after(cause, Effect::Mutation))?;
            Ok((None,None))
        } else {
            let (guard, clock) = admission.check_original_result_actor(
                &self.codec, self.session_nonce, self.latest_role.as_ref(),
                self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
            ).map_err(|cause| Error::after(cause, Effect::Mutation))?;
            Ok((Some(guard),Some(clock)))
        }
    }

    async fn stonedun_action_read(
        &mut self, owner: &ActionOwner, read: Read, cancel: &CancellationToken,
        reply: &mut dyn ReplyLife,
    ) -> Result<QueryStamp, Error> {
        if read==Read::Clock {
            self.pace_daily_dungeon_clock(&owner.0.invocation.0.admission,cancel).await
                .map_err(|cause|Error::after(cause,Effect::Mutation))?;
        }
        self.stonedun_result_context(owner, cancel, reply.is_closed(), read == Read::Clock, true)?;
        let codec = Codec::bundled().map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        let key = read.command().to_string();
        if serde_json::to_value(codec.schema.send.get(&key)).ok()
            != serde_json::to_value(self.codec.schema.send.get(&key)).ok()
        { return Err(Error::after(Cause::InvalidPacket, Effect::Mutation)); }
        let body = self.codec.encode(read.command(), &json!({}))
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        if !body.is_empty() { return Err(Error::after(Cause::InvalidPacket, Effect::Mutation)); }
        let pending = self.stonedun_reads.action_pending(owner, read)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let end = (Instant::now() + Duration::from_secs(6)).min(
            owner.0.invocation.0.admission.deadline()
                .map_err(|cause| Error::after(cause, Effect::Mutation))?,
        );
        let stop = self.stop.clone();
        tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(Error::after(Cause::Disconnected, Effect::Mutation)),
            _ = cancel.cancelled() => return Err(Error::after(Cause::Cancelled, Effect::Mutation)),
            _ = reply.closed() => return Err(Error::after(Cause::Cancelled, Effect::Mutation)),
            sent = tokio::time::timeout_at(end, Box::pin(self.send_inner(read.command(), &body,
                if read==Read::Wallet {AssetRead::WalletOnly} else {AssetRead::SessionPair}))) => {
                sent.map_err(|_| Error::after(Cause::Timeout, Effect::Mutation))?
                    .map_err(|failure| Error::after(failure.cause, Effect::Mutation))?;
            }
        }
        let sent = self.stonedun_reads.mark_action_sent(pending)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let mut responses: Vec<Packet> = Vec::new();
        loop {
            let packet = self.stonedun_action_packet(owner, cancel, reply, end).await?;
            let related = read.responses().contains(&packet.command);
            if related {
                if responses.iter().any(|old| old.command == packet.command) {
                    return Err(Error::after(Cause::InvalidPacket, Effect::Mutation));
                }
                state::native(&self.codec, &packet)
                    .map_err(|cause| Error::after(cause, Effect::Mutation))?;
                responses.push(packet);
            }
            if responses.len() == read.responses().len() { break; }
            self.stonedun_result_context(
                owner, cancel, reply.is_closed(),
                read == Read::Clock && responses.is_empty(), false,
            )?;
        }
        let query = self.stonedun_reads.finish_action_query(&self.codec, sent, responses)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        #[cfg(all(test, windows))]
        if read == Read::Clock
            && self.stonedun_reads.window.as_ref().is_some_and(|window| {
                window.sends.iter().rev().nth(1).is_some_and(|sent| sent.command == 13030)
            })
        {
            tests::action_boundary(self, owner, "known-clock");
        }
        // A complete original query is now historical custody. Its caller may
        // record already-held Known/cost facts, but every NEXT I/O rechecks live.
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled()
            || owner.0.invocation.0.admission.cancellation().is_cancelled()
        {
            return Ok(query);
        }
        self.stonedun_result_context(owner, cancel, reply.is_closed(), false, true)?;
        Ok(query)
    }

    async fn stonedun_action_packet(
        &mut self, owner: &ActionOwner, cancel: &CancellationToken,
        reply: &mut dyn ReplyLife, end: Instant,
    ) -> Result<Packet, Error> {
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
            return Err(Error::after(Cause::Cancelled, Effect::Mutation));
        }
        owner.check_original().map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        let stop = self.stop.clone();
        let input_version = self.stonedun_reads.input_counter();
        let packet = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(Error::after(Cause::Disconnected, Effect::Mutation)),
            _ = cancel.cancelled() => return Err(Error::after(Cause::Cancelled, Effect::Mutation)),
            _ = reply.closed() => return Err(Error::after(Cause::Cancelled, Effect::Mutation)),
            received = tokio::time::timeout_at(end, self.read_actor_observed_packet(&input_version)) => received.map_err(|_| Error::after(Cause::Timeout, Effect::Mutation))?
                .map_err(|failure| Error::after(failure.cause, Effect::Mutation))?,
        };
        self.remember(packet.clone()).map_err(|failure| Error::after(failure.cause, Effect::Mutation))?;
        self.stonedun_reads.action_history(owner)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        Ok(packet)
    }

    pub(super) async fn stonedun_execute_owned(
        &mut self, owner: &ActionOwner, permit: &mut StonedunPermit,
        cancel: &CancellationToken, reply: &mut dyn ReplyLife,
    ) -> Result<StonedunTerminalKind, Error> {
        if cancel.is_cancelled() || reply.is_closed() {
            return Err(Error::before(Cause::Cancelled));
        }
        let handoff = {
            let mut check = ActionCheck { actor:self, owner:owner.clone() };
            permit.handoff_original(&mut check)
                .map_err(|_| Error::before(Cause::ScopeChanged))?
        };
        let expected = self.codec.encode(
            owner.proposal().command().id(), &owner.proposal().request_values(),
        ).map_err(|_| Error::before(Cause::InvalidPacket))?;
        if handoff.command() != owner.proposal().command().id() || handoff.body() != expected {
            return Err(Error::before(Cause::ScopeChanged));
        }
        owner.0.handed.store(true, Ordering::SeqCst);
        self.stonedun_reads.action = Some(owner.clone());
        let battle_key = if owner.proposal().command() == StonedunCommand::Challenge {
            Some(self.stonedun_prepare_admitted_collector(
                owner.0.invocation.0.admission.clone(), owner.proposal(), cancel,
            )?)
        } else { None };
        {
            let mut check = ActionCheck { actor:self, owner:owner.clone() };
            check.recheck().map_err(|_| Error::before(Cause::ScopeChanged))?;
        }
        #[cfg(all(test, windows))]
        tests::action_boundary(self, owner, "handoff");
        let end = owner.0.invocation.0.admission.deadline().map_err(Error::before)?;
        let stop = self.stop.clone();
        tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(Error::before(Cause::Disconnected)),
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            _ = reply.closed() => return Err(Error::before(Cause::Cancelled)),
            sent = tokio::time::timeout_at(end, self.send(handoff.command(), handoff.body())) => {
                sent.map_err(|_| Error::after(Cause::Timeout, Effect::Mutation))?
                    .map_err(|failure| Error::after(failure.cause, Effect::Mutation))?;
            }
        }
        let outbound = self.stonedun_reads.original_mutation(owner, &self.codec)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let mut ack: Option<Arc<NativeAck>> = None;
        let mut battle = None;
        loop {
            self.stonedun_capture_retained_ack(owner, &outbound, permit, &mut ack)?;
            if !self.native_clock.as_ref().is_some_and(|clock| {
                clock.recent_for(NativeClockUse::MutationPreparation)
            }) {
                let refreshed = self.stonedun_action_read(owner, Read::Clock, cancel, reply).await;
                self.stonedun_capture_retained_ack(owner, &outbound, permit, &mut ack)?;
                refreshed?;
            }
            if let Some(key) = &battle_key {
                if let Some(captured) = self.stonedun_take_battle(key)? {
                    let packet = captured.original_result_packet(self, key)?;
                    battle = Some(packet);
                    self.stonedun_release_original_collector();
                }
            }
            if ack.is_some() && (battle_key.is_none() || battle.is_some()) { break; }
            if let Some(key) = &battle_key {
                if let Some(trigger) = self.stonedun_control(key)? {
                    self.stonedun_send_control(trigger).await?;
                    continue;
                }
            }
            self.stonedun_action_packet(owner, cancel, reply, end).await?;
            self.stonedun_capture_retained_ack(owner, &outbound, permit, &mut ack)?;
        }
        let ack = ack.ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        if !self.native_clock.as_ref().is_some_and(|clock| clock.recent_for(NativeClockUse::Observation)) {
            self.stonedun_action_read(owner, Read::Clock, cancel, reply).await?;
        }
        let post_query = self.stonedun_action_read(owner, Read::State, cancel, reply).await?;
        let after = post_query.responses[0].clone();
        let known_clock = self.stonedun_action_read(owner, Read::Clock, cancel, reply).await?;
        let clock = known_clock.responses[0].clone();
        let state = StonedunState::from_packet(
            &self.codec, &after, &StonedunRules::bundled()
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?, None,
        ).map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        let parsed_ack = StonedunAck::from_packet(&self.codec, &ack.packet)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        let parsed_battle = battle.as_ref().map(|packet| StonedunBattle::from_packet(&self.codec, packet)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))).transpose()?;
        owner.proposal().observe_post(
            ack.wire_cursor(), &parsed_ack, parsed_battle.as_ref(), &state,
        ).map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        if post_query.outbound.cursor < battle.as_ref().map_or(ack.packet.sequence, |result| result.sequence) {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        let known = Arc::new(NativeKnown { ack, after, clock, battle, post_query });
        self.stonedun_validate_result_history(&known)?;
        permit.record_original_known(&known)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        let wallet_clock = if self.native_clock.as_ref().is_some_and(|c|c.recent_for(NativeClockUse::MutationPreparation))
            && self.clock_sequence.load(Ordering::SeqCst)==known.clock.sequence {
            known.clock.clone()
        } else {
            self.stonedun_action_read(owner, Read::Clock, cancel, reply).await?.responses[0].clone()
        };
        let wallet_at = self.stonedun_reads.retained_time(&wallet_clock)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?.original_sampled_at();
        let wallet_query = self.stonedun_action_read(owner, Read::Wallet, cancel, reply).await?;
        let wallet = wallet_query.responses[0].clone();
        let history = self.stonedun_reads.action_history(owner)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        self.stonedun_validate_result_history(&known)?;
        let events = self.stonedun_resource_events(owner, &history, &wallet)?;
        let resources = Arc::new(NativeResources {
            known, events, wallet, wallet_clock, wallet_query,
        });
        permit.record_original_resources(&resources)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        #[cfg(all(test, windows))]
        tests::action_boundary(self, owner, "resources");
        let final_query = self.stonedun_action_read(owner, Read::Clock, cancel, reply).await?;
        let final_clock = final_query.responses[0].clone();
        let (guard, _) = self.stonedun_result_context(owner, cancel, reply.is_closed(), false, true)?;
        let final_at = self.stonedun_reads.retained_time(&final_clock)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?.original_sampled_at();
        let history = self.stonedun_reads.action_history(owner)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        self.stonedun_validate_result_history(&resources.known)?;
        let packets = history.into_iter().filter(|packet| packet.sequence > owner.wallet_packet().sequence)
            .collect::<Vec<_>>();
        if self.sequence != final_clock.sequence || packets.last().is_none_or(|packet| {
            !state::original(packet, &final_clock)
        }) {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        *owner.0.publication.lock().map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))? =
            Some(PublicationGuard {
                current:self.stonedun_reads.current().map_err(|cause| Error::after(cause, Effect::Mutation))?,
                guard:guard.ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?,
                wallet_at, final_at,
            });
        let publication = NativePublication { resources, packets, final_clock, final_query };
        #[cfg(all(test, windows))]
        tests::action_boundary(self, owner, "publication");
        let mut check = PublicationCheck { actor:self, owner:owner.clone(), reply };
        *owner.0.completed.lock()
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))? =
            Some((state.clone(), publication.resources.known.after.sequence));
        let outcome = permit.finish_original_known(&publication, &mut check)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        Ok(outcome)
    }

    fn stonedun_validate_result_history(&self, known: &NativeKnown) -> Result<(), Error> {
        let history = self.stonedun_reads.action_history(known.owner())
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let mut ack_count = 0;
        let mut result_count = 0;
        let rules = StonedunRules::bundled()
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        let post_state = StonedunState::from_packet(&self.codec, &known.after, &rules, None)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        for packet in history.iter().filter(|packet| packet.sequence > known.ack.wire_cursor()) {
            if matches!(packet.command, 13031 | 13032) {
                if !state::original(packet, &known.ack.packet) {
                    return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
                }
                ack_count += 1;
            }
            if packet.command == 20006 {
                let value = state::native(&self.codec, packet)
                    .map_err(|cause| Error::after(cause, Effect::Mutation))?;
                if value["combat_type"] == 14 {
                    if known.battle.as_ref().is_none_or(|result| !state::original(packet, result)) {
                        return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
                    }
                    result_count += 1;
                }
            }
            if packet.command == 13030 {
                let observed = StonedunState::from_packet(&self.codec, packet, &rules, None)
                    .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
                if !observed.same_state(&post_state)
                    && (packet.sequence >= known.after.sequence
                        || !observed.same_state(known.owner().proposal().before()))
                {
                    return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
                }
            }
        }
        if ack_count != 1 || result_count != usize::from(known.battle.is_some()) {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        Ok(())
    }

    fn stonedun_capture_retained_ack(
        &self, owner: &ActionOwner, outbound: &Arc<OriginalSend>,
        permit: &mut StonedunPermit, captured: &mut Option<Arc<NativeAck>>,
    ) -> Result<(), Error> {
        // ACK is an immutable original fact even if a subsequent read closed.
        owner.check_original().map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        let window = self.stonedun_reads.window.as_ref()
            .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        if !Arc::ptr_eq(&window.owner, &owner.0.before.0.window)
            || !window.sends.iter().any(|sent| Arc::ptr_eq(sent, outbound))
        { return Err(Error::after(Cause::ScopeChanged, Effect::Mutation)); }
        let mut candidates = window.frames.iter().filter(|row| {
            row.packet.sequence > outbound.cursor && matches!(row.packet.command, 13031 | 13032)
        });
        let Some(row) = candidates.next() else { return Ok(()) };
        if candidates.next().is_some() || row.packet.command != owner.proposal().command().id() {
            return Err(Error::after(Cause::InvalidPacket, Effect::Mutation));
        }
        if let Some(previous) = captured {
            return if state::original(&previous.packet, &row.packet) { Ok(()) }
                else { Err(Error::after(Cause::ScopeChanged, Effect::Mutation)) };
        }
        let parsed = StonedunAck::from_packet(&self.codec, &row.packet)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        if parsed.code() != 1 || owner.proposal().command() == StonedunCommand::Sweep
            && parsed.stage_id() != Some(owner.proposal().stage().id())
        { return Err(Error::after(Cause::InvalidPacket, Effect::Mutation)); }
        let fact = Arc::new(NativeAck {
            owner:owner.clone(), outbound:outbound.clone(), packet:row.packet.clone(),
        });
        permit.record_original_ack(&fact)
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        *captured = Some(fact);
        Ok(())
    }

    fn stonedun_resource_events(
        &self, owner: &ActionOwner, history: &[Packet], wallet: &Packet,
    ) -> Result<Vec<Packet>, Error> {
        let baseline = owner.wallet_packet().sequence;
        self.stonedun_reads.require_original(wallet)
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let mut seen_wallet = false;
        let mut events = Vec::new();
        for packet in history.iter().filter(|packet| packet.sequence > baseline) {
            if state::original(packet, wallet) { seen_wallet = true; continue; }
            if matches!(packet.command, 10302 | 10305) {
                if packet.sequence > wallet.sequence {
                    return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
                }
                events.push(packet.clone());
            }
        }
        if !seen_wallet { return Err(Error::after(Cause::ScopeChanged, Effect::Mutation)); }
        Ok(events)
    }
}
