//! One queued operation on the original socket, never an action executor.
use super::*;

#[cfg(all(test, windows))]
thread_local! {
    pub(super) static FIXED32_AFTER_SENT_HOOK:
        std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

impl Actor {
    pub(super) async fn pace_daily_dungeon_clock(&mut self,admission:&ReadAdmission,cancel:&CancellationToken)->Result<(),Cause>{
        if admission.complete_daily_step().is_none(){return Ok(());}
        let Some(last)=self.native_clock.as_ref().map(|c|c.original_sampled_at()) else{return Ok(())};
        let due=last+Duration::from_millis(4800);
        if due>=admission.deadline()? {return Err(Cause::Timeout);}
        if due>Instant::now() {
            tokio::select! { biased;
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=cancel.cancelled()=>return Err(Cause::Cancelled),
                _=tokio::time::sleep_until(due)=>{}
            }
        }
        Ok(())
    }
    #[cfg(all(test, windows))]
    pub(in crate::transport) async fn stonedun_before_message(
        &mut self, message: ReadMessage,
    ) -> bool {
        let ReadMessage { admission, cancel, mut reply } = message;
        if cancel.is_cancelled() || admission.cancellation().is_cancelled()
            || reply.is_closed() || self.stop.is_cancelled()
        {
            let _ = reply.send(Err(Error::before(Cause::Cancelled)));
            return false;
        }
        let serial = self.stonedun_reads.serial;
        let result = self.stonedun_before(admission, &cancel, &mut reply).await.map_err(|error| {
            if error.outcome == Outcome::NotSent && self.stonedun_reads.serial != serial {
                Error::after(error.cause, Effect::ReadOnly)
            } else {
                error
            }
        });
        let fatal = matches!(&result, Err(error) if error.outcome != Outcome::NotSent
            || matches!(error.cause, Cause::Disconnected | Cause::InvalidPacket));
        if fatal && self.diagnostic.get().is_none() {
            if let Err(error) = &result {
                let spec = Read::Clock.spec();
                let _: Result<(), Error> = self.terminal_result(
                    ClosePhase::Request, spec,
                    Err(TerminalFailure::after(error.cause.into(), Effect::ReadOnly)),
                );
            }
        }
        let _ = reply.send(result);
        fatal
    }

    // No socket drain here: an awaited10301 must not consume its pending10302 off-queue.
    fn stonedun_read_check(
        &self, admission: &ReadAdmission, cancel: &CancellationToken, closed: bool,
        clock_only: bool,
    ) -> Result<Option<(StonedunResultGuard, NativeTime)>, Cause> {
        if cancel.is_cancelled() || admission.cancellation().is_cancelled()
            || self.stop.is_cancelled() || closed
        {
            return Err(Cause::Cancelled);
        }
        admission.check_live().map_err(|_| Cause::ScopeChanged)?;
        self.stonedun_reads.check()?;
        if self.stonedun_reads.cursor != self.sequence
            || self.stonedun_reads.origin.nonce != self.session_nonce
            || !Arc::ptr_eq(&self.stonedun_reads.origin.diagnostic, &self.diagnostic)
            || self.latest_role.as_ref().zip(self.stonedun_reads.latest_role.as_ref())
                .is_none_or(|(actor, retained)| !state::original(actor, retained))
        {
            return Err(Cause::ScopeChanged);
        }
        let result = if clock_only {
            admission.clock_precheck(&self.codec, self.session_nonce, self.latest_role.as_ref())?;
            None
        } else {
            Some(admission.check_actor(
                &self.codec, self.session_nonce, self.latest_role.as_ref(),
                self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
            )?)
        };
        admission.check_live().map_err(|_| Cause::ScopeChanged)?;
        if cancel.is_cancelled() || admission.cancellation().is_cancelled()
            || self.stop.is_cancelled() || closed
        {
            return Err(Cause::Cancelled);
        }
        Ok(result)
    }

    fn stonedun_read_context(
        &mut self, admission: &ReadAdmission, cancel: &CancellationToken, closed: bool,
        clock_only: bool,
    ) -> Result<Option<(StonedunResultGuard, NativeTime)>, Cause> {
        self.stonedun_read_check(admission, cancel, closed, clock_only)?;
        self.drain_scope_input().map_err(|failure| failure.cause)?;
        if !self.buffer.is_empty() { return Err(Cause::ScopeChanged); }
        self.stonedun_read_check(admission, cancel, closed, clock_only)
    }

    async fn stonedun_fixed_read(
        &mut self, admission: &ReadAdmission, read: Read, cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<BeforeRead, Error>>,
    ) -> Result<QueryStamp, Error> {
        macro_rules! checked {
            ($stage:literal, $result:expr) => {{
                let result = $result;
                #[cfg(all(test, windows))]
                if let Err(cause) = &result {
                    eprintln!(
                        "[stonedun-fixed-read] stage={} read={read:?} cause={cause:?} clock_age_ms={:?}",
                        $stage, self.native_clock.as_ref().map(|clock| clock.original_sampled_at().elapsed().as_millis()),
                    );
                }
                result
            }};
        }
        if read==Read::Clock {self.pace_daily_dungeon_clock(admission,cancel).await.map_err(Error::before)?;}
        checked!("before-send", self.stonedun_read_context(admission, cancel, reply.is_closed(), read == Read::Clock))
            .map_err(Error::before)?;
        let command = read.command();
        let bundled = Codec::bundled().map_err(|_| Error::before(Cause::InvalidPacket))?;
        let key = command.to_string();
        if serde_json::to_value(self.codec.schema.send.get(&key)).ok()
            != serde_json::to_value(bundled.schema.send.get(&key)).ok()
        {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let body = self.codec.encode(command, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if !body.is_empty() { return Err(Error::before(Cause::InvalidPacket)); }
        let pending = self.stonedun_reads.pending(admission, read).map_err(Error::before)?;
        let spec = read.spec();
        let deadline = admission.deadline().map_err(Error::before)?;
        let end = (Instant::now() + spec.timeout).min(deadline);
        let stop = self.stop.clone();
        let original_cancel = admission.cancellation().clone();
        let input_version = self.stonedun_reads.input_counter();
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let sent = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
            _ = original_cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            _ = reply.closed() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
            result = tokio::time::timeout_at(end, self.send(command, &body)) => match result {
                Ok(Ok(())) => Ok(()),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                Err(_) if end == deadline => Err(TerminalFailure::after(Cause::ScopeChanged.into(), Effect::ReadOnly)),
                Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        self.terminal_result(ClosePhase::Request, spec, sent)?;
        let sent = checked!("mark-sent", self.stonedun_reads.mark_sent(pending))
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        #[cfg(all(test, windows))]
        if let Some(hook) = FIXED32_AFTER_SENT_HOOK.with(|slot| slot.borrow_mut().take()) {
            hook();
        }
        let mut responses = Vec::new();
        let stamp = loop {
            checked!("waiting", self.stonedun_read_check(admission, cancel, reply.is_closed(), read == Read::Clock))
                .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
            let received = tokio::select! {
                biased;
                _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
                _ = original_cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
                _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
                _ = reply.closed() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
                result = tokio::time::timeout_at(end, self.read_actor_observed_packet(&input_version)) => match result {
                    Ok(Ok(packet)) => Ok(packet),
                    Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                    Err(_) if end == deadline => Err(TerminalFailure::after(Cause::ScopeChanged.into(), Effect::ReadOnly)),
                    Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
                },
            };
            let packet = self.terminal_result(ClosePhase::Request, spec, received)?;
            let related = read.responses().contains(&packet.command);
            checked!("remember", self.remember(packet.clone()))
                .map_err(|failure| Error::after(failure.cause, Effect::ReadOnly))?;
            checked!("received", self.stonedun_read_check(
                admission, cancel, reply.is_closed(), read == Read::Clock && packet.command != 1199,
            )).map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
            if related {
                state::native(&self.codec, &packet)
                    .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
                if responses.iter().any(|old: &Packet| old.command == packet.command) {
                    return Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly));
                }
                responses.push(packet);
                if responses.len() == read.responses().len() {
                    break checked!("finish-query", self.stonedun_reads.finish_query(&self.codec, sent, responses))
                        .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
                }
            }
        };
        checked!("after-reply", self.stonedun_read_context(admission, cancel, reply.is_closed(), false))
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(stamp)
    }

    fn stonedun_read_facts(
        &self, admission: &ReadAdmission, state_packet: &Packet,
        combat: Option<&StonedunCombatState>,
    ) -> Result<(StonedunStats, StonedunState, BTreeMap<u8, StonedunNext>), Cause> {
        let role = self.stonedun_reads.latest_role.as_ref().ok_or(Cause::ScopeChanged)?;
        let role_data = state::native(&self.codec, role)?;
        let selected = admission.role();
        if role_data["rid"].as_u64() != Some(u64::from(selected.rid))
            || role_data["srv_id"].as_str() != Some(selected.server_id.as_str())
            || role_data["name"].as_str() != Some(selected.name.as_str())
        {
            return Err(Cause::ScopeChanged);
        }
        if let Some(power) = &self.stonedun_reads.latest_power {
            state::native(&self.codec, power)?;
        }
        let stats = StonedunStats::from_packets(
            &self.codec, role, self.stonedun_reads.latest_power.as_ref(),
        ).map_err(|_| Cause::InvalidPacket)?;
        let rules = StonedunRules::bundled().map_err(|_| Cause::InvalidPacket)?;
        let state = StonedunState::from_packet(
            &self.codec, state_packet, &rules, Some(stats.level()),
        ).map_err(|_| Cause::InvalidPacket)?;
        let planner = StonedunPlanner::new(rules, admission.options().clone());
        let mut proposals = BTreeMap::new();
        for kind in admission.options().selected_kinds() {
            proposals.insert(kind, planner.plan_kind(&state, &stats, combat, kind, 0)
                .map_err(|_| Cause::InvalidPacket)?);
        }
        Ok((stats, state, proposals))
    }

    pub(super) async fn stonedun_before(
        &mut self, admission: ReadAdmission, cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<BeforeRead, Error>>,
    ) -> Result<BeforeRead, Error> {
        self.stonedun_read_context(&admission, cancel, reply.is_closed(), true)
            .map_err(Error::before)?;
        self.stonedun_reads.begin(
            &admission, self.sequence, self.activity_epoch.load(Ordering::SeqCst),
            self.inventory_epoch.load(Ordering::SeqCst),
        ).map_err(Error::before)?;
        let mut queries=Vec::new();
        if admission.complete_daily_step().is_none() || !self.native_clock.as_ref()
            .is_some_and(|c|c.recent_for(NativeClockUse::MutationPreparation)) {
            queries.push(self.stonedun_fixed_read(&admission,Read::Clock,cancel,reply).await?);
        }
        let initial = self.stonedun_fixed_read(&admission, Read::Initial, cancel, reply).await?;
        let initial_floor=initial.outbound.cursor;
        queries.push(initial);
        let state_read = self.stonedun_fixed_read(&admission, Read::State, cancel, reply).await?;
        let state_packet = state_read.responses[0].clone();
        queries.push(state_read);
        let (_, _, planned) = self.stonedun_read_facts(&admission, &state_packet, None)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        let need_combat = planned.values().any(|next| {
            matches!(next, StonedunNext::Blocked(StonedunBlock::NeedNativeIdle))
        });
        let combat_packet = if need_combat {
            let read = self.stonedun_fixed_read(&admission, Read::Combat, cancel, reply).await?;
            let packet = read.responses[0].clone();
            queries.push(read);
            Some(packet)
        } else { None };
        let final_read = self.stonedun_fixed_read(&admission, Read::Clock, cancel, reply).await?;
        let final_clock_packet = final_read.responses[0].clone();
        queries.push(final_read);
        let (_guard, _clock) = self.stonedun_read_context(
            &admission, cancel, reply.is_closed(), false,
        ).map_err(|cause| Error::after(cause, Effect::ReadOnly))?
            .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
        let observed = (|| {
            self.stonedun_reads.check_queries(&admission, &queries, need_combat)?;
            let combat = combat_packet.as_ref().map(|packet| {
                StonedunCombatState::from_packet(&self.codec, packet)
                    .map_err(|_| Cause::InvalidPacket)
            }).transpose()?;
            let (stats, state, proposals) = self.stonedun_read_facts(
                &admission, &state_packet, combat.as_ref(),
            )?;
            if proposals.values().any(|next| {
                matches!(next, StonedunNext::Blocked(StonedunBlock::NeedNativeIdle))
            }) {
                return Err(Cause::ScopeChanged);
            }
            let history = self.stonedun_reads.history(&admission)?;
            let rules = StonedunRules::bundled().map_err(|_| Cause::InvalidPacket)?;
            for row in history.iter().filter(|row| {
                row.packet.sequence > state_packet.sequence && row.packet.command == 13030
            }) {
                let latest = StonedunState::from_packet(
                    &self.codec, &row.packet, &rules, Some(stats.level()),
                ).map_err(|_| Cause::InvalidPacket)?;
                if !latest.same_state(&state) { return Err(Cause::ScopeChanged); }
            }
            if let Some(original_idle) = &combat_packet {
                let expected = state::native(&self.codec, original_idle)?["is_in_combat"].clone();
                for row in history.iter().filter(|row| {
                    row.packet.sequence > original_idle.sequence && row.packet.command == 20030
                }) {
                    StonedunCombatState::from_packet(&self.codec, &row.packet)
                        .map_err(|_| Cause::InvalidPacket)?;
                    if state::native(&self.codec, &row.packet)?["is_in_combat"] != expected {
                        return Err(Cause::ScopeChanged);
                    }
                }
            }
            let wallet = self.stonedun_reads.wallet(
                &self.codec, &admission, &self.wallet.snapshot(), &self.coins.snapshot(),
            )?;
            let native_timestamp = state::native(&self.codec, &final_clock_packet)?["time"]
                .as_i64().ok_or(Cause::InvalidPacket)?;
            let day = admission.day()?;
            if wallet.level != stats.level()
                || crate::spending::server_day(native_timestamp).ok() != Some(day)
                || self.clock_sequence.load(Ordering::SeqCst) != final_clock_packet.sequence
                || self.stonedun_reads.latest_role.as_ref().is_none_or(|role| {
                    role.sequence <= initial_floor
                })
                || history.iter().any(|row| row.native.is_none())
            {
                return Err(Cause::ScopeChanged);
            }
            for row in history.iter().filter(|row| matches!(row.packet.command, 1199 | 10102)) {
                let key = if row.packet.command == 1199 { "time" } else { "timestamp" };
                let time = state::native(&self.codec, &row.packet)?[key]
                    .as_i64().ok_or(Cause::InvalidPacket)?;
                if crate::spending::server_day(time).ok() != Some(day) {
                    return Err(Cause::ScopeChanged);
                }
            }
            let window = self.stonedun_reads.window()?;
            let baseline_cursor = wallet.baseline.sequence;
            self.stonedun_reads.latest_role.as_ref().ok_or(Cause::ScopeChanged)?;
            let observation = BeforeRead(Arc::new(Observation {
                admission:admission.clone(), window:window.owner.clone(), queries,
                combat_packet, stats, state, wallet,
                #[cfg(all(test, windows))]
                proposals,
                frames:history.to_vec().into(),
                baseline_cursor, cursor:self.sequence, last_serial:self.stonedun_reads.serial,
                final_clock_packet,
                #[cfg(test)]
                clock: _clock,
                #[cfg(all(test, windows))]
                guard: _guard,
                current:self.stonedun_reads.current()?,
                cancel:cancel.clone(),
            }));
            admission.recheck().map_err(|_| Cause::ScopeChanged)?;
            if cancel.is_cancelled() || admission.cancellation().is_cancelled()
                || reply.is_closed() || self.stop.is_cancelled()
            {
                return Err(Cause::Cancelled);
            }
            Ok(observation)
        })().map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(observed)
    }
}
