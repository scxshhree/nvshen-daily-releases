use super::*;
use crate::{
    economic_callers::hotel_date::DateAdmission,
    free_rewards::hotel_date::native::{self, Observation, Progress, Roster, Step, Target},
    receipts::hotel_date::DatePermit,
};
#[derive(Clone)]
pub(crate) struct Ownership {
    actor: Arc<CloseState>,
}
impl Ownership {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.actor, &other.actor)
    }
}
#[cfg(test)]
type FinalDateBoundary = Box<dyn FnMut(&mut Actor, &Target, bool) -> Result<(), Error>>;
#[cfg(test)]
std::thread_local! {
    static FINAL_DATE_BOUNDARY:std::cell::RefCell<Option<FinalDateBoundary>>=
        const{std::cell::RefCell::new(None)};
}
#[cfg(test)]
fn set_final_date_boundary(boundary: Option<FinalDateBoundary>) {
    FINAL_DATE_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
}
pub(crate) struct WireAck {
    target: Target,
    command: u16,
    sequence: u64,
    value: Value,
}
impl WireAck {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn command(&self) -> u16 {
        self.command
    }
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
    pub(crate) fn value(&self) -> &Value {
        &self.value
    }
}
enum Operation {
    Observe(Option<(u32, u32)>),
    Run(Box<DatePermit>),
}
pub(super) struct DateMessage {
    admission: DateAdmission,
    operation: Operation,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<Answer, Error>>,
}
impl DateMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}
pub(crate) enum Answer {
    Observed(Option<Box<Observation>>),
    Run(Box<RunReport>),
}
pub(crate) struct RunReport {
    pub(crate) daily_terminal:Option<crate::receipts::hotel_date::DailyDateTerminal>,
    pub(crate) done: bool,
    pub(crate) nodes: Vec<Value>,
    pub(crate) evidence: Vec<Value>,
    pub(crate) after: Option<Observation>,
    pub(crate) failure: Option<String>,
}
struct ActiveStep<'a> {
    admission: &'a DateAdmission,
    target: &'a Target,
    progress: &'a mut Progress,
    cancel: &'a CancellationToken,
    reply: &'a oneshot::Sender<Result<Answer, Error>>,
}
fn run_error(report: &mut RunReport, stage: &str, cause: String, sent: bool) -> Error {
    report.failure = Some(format!("{stage}: {cause}"));
    if sent {
        Error::after(Cause::ScopeChanged, Effect::Mutation)
    } else {
        Error::before(Cause::ScopeChanged)
    }
}
impl Session {
    async fn hotel_date_operation(
        &self,
        admission: DateAdmission,
        operation: Operation,
        cancel: &CancellationToken,
    ) -> Result<Answer, Error> {
        let effect = if matches!(&operation, Operation::Run(_)) {
            Effect::Mutation
        } else {
            Effect::ReadOnly
        };
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        admission
            .recheck()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let (reply, received) = oneshot::channel();
        tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            sent=self.messages.send(Message::HotelDate(Box::new(DateMessage{
                admission,operation,cancel:cancel.clone(),reply,
            })))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, effect)))
    }
    pub(crate) async fn observe_hotel_date(
        &self,
        admission: DateAdmission,
        selected: Option<(u32, u32)>,
        cancel: &CancellationToken,
    ) -> Result<Option<Observation>, String> {
        match self
            .hotel_date_operation(admission, Operation::Observe(selected), cancel)
            .await
            .map_err(|error| error.to_string())?
        {
            Answer::Observed(value) => Ok(value.map(|value| *value)),
            Answer::Run(_) => Err("Wrong typed date reply".into()),
        }
    }
    pub(crate) async fn run_hotel_date(
        &self,
        admission: DateAdmission,
        permit: DatePermit,
        cancel: &CancellationToken,
    ) -> Result<Box<RunReport>, String> {
        match self
            .hotel_date_operation(admission, Operation::Run(Box::new(permit)), cancel)
            .await
            .map_err(|error| error.to_string())?
        {
            Answer::Run(value) => Ok(value),
            Answer::Observed(_) => Err("Wrong typed date-run reply".into()),
        }
    }
}
impl Actor {
    #[cfg(test)]
    fn date_final_boundary(&mut self, target: &Target, after_sql: bool) -> Result<(), Error> {
        let mut boundary = FINAL_DATE_BOUNDARY.with(|slot| slot.borrow_mut().take());
        let result = boundary
            .as_mut()
            .map_or(Ok(()), |boundary| boundary(self, target, after_sql));
        FINAL_DATE_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
        result
    }
    fn date_guard(
        &self,
        admission: &DateAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<SendGuard, Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() || abandoned {
            return Err(Cause::Cancelled);
        }
        crate::login::legacy_process::ensure_absent().map_err(|_| Cause::ScopeChanged)?;
        admission
            .actor_guard(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
            )
            .map_err(|_| Cause::ScopeChanged)
    }
    // A single roster query can return several frames, and each can straddle
    // socket reads. Never select a partner from an unfinished response.
    async fn finish_date_roster(
        &mut self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<(), Failure> {
        let mut budget = (0, 0, 0);
        let quiet = Duration::from_millis(150);
        let mut settled_at = Instant::now() + quiet;
        loop {
            let before = self.sequence;
            let drained = self.drain_available_scope_input(&mut budget)?;
            if self.cache.iter().rev().take_while(|p| p.sequence > before).any(|p| p.command == 11025) {
                settled_at = Instant::now() + quiet;
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(Cause::Cancelled.into()),
                _ = self.stop.cancelled() => return Err(Cause::Cancelled.into()),
                _ = tokio::time::sleep_until(deadline) => return Err(Cause::Timeout.into()),
                _ = tokio::time::sleep_until(settled_at), if drained => return Ok(()),
                ready = self.stream.readable() => {
                    ready.map_err(|e| Failure::io(WireOperation::Read, &e, self.buffer.len()))?;
                }
            }
        }
    }
    async fn date_clock(&mut self, admission: &DateAdmission, cancel: &CancellationToken,
        abandoned: bool) -> Result<(), Error> {
        if abandoned { return Err(Error::before(Cause::Cancelled)); }
        self.observe_bounded_clock_native(cancel, NativeClockUse::MutationPreparation).await?;
        self.date_guard(admission,cancel,abandoned).map_err(Error::before)?;
        Ok(())
    }
    async fn date_read_packet(
        &mut self,
        admission: &DateAdmission,
        command: u16,
        values: Value,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Packet, Error> {
        if ![11025, 11027].contains(&command) {
            return Err(Error::before(Cause::InvalidPacket));
        }
        self.trace.begin(ClosePhase::Request, CloseStage::Draining);
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.date_guard(admission, cancel, abandoned)
            .map_err(Error::before)?;
        let body = self
            .codec
            .encode(command, &values)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let spec = RequestSpec {
            command,
            expected: command,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        };
        let deadline = Instant::now() + spec.timeout;
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout_at(deadline,self.perform(command,&body,command,None))=>match result{
                Ok(Ok(packet))=>Ok(packet),Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let packet = self.terminal_result(ClosePhase::Request, spec, result)?;
        native::native(&self.codec, &packet, command)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        if command == 11025 {
            self.finish_date_roster(cancel, deadline).await
        } else {
            self.drain_scope_input()
        }
        .map_err(|failure| Error::after(failure.cause, Effect::ReadOnly))?;
        self.date_guard(admission, cancel, abandoned)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(packet)
    }
    fn date_history(
        &self,
        admission: &DateAdmission,
        target: &Target,
        progress: &Progress,
    ) -> Result<(), Error> {
        self.date_history_except(admission, target, progress, None)
    }
    fn date_history_except(
        &self,
        admission: &DateAdmission,
        target: &Target,
        progress: &Progress,
        own_ack: Option<u64>,
    ) -> Result<(), Error> {
        if !target.bound(
            &Ownership {
                actor: self.diagnostic.clone(),
            },
            admission,
        ) || self
            .cache
            .front()
            .is_none_or(|packet| packet.sequence > progress.floor())
            || self.cache.iter().any(|packet| {
                packet.sequence > progress.floor()
                    && [11023, 11024, 11028, 11029].contains(&packet.command)
                    && !progress.allowed(packet.sequence)
                    && own_ack != Some(packet.sequence)
            })
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Ok(())
    }
    fn date_capture(
        &self,
        admission: DateAdmission,
        partner: (u32, u32),
        quota: &Packet,
        floor: u64,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Observation, Error> {
        let guard = self
            .date_guard(&admission, cancel, abandoned)
            .map_err(Error::before)?;
        if self
            .cache
            .iter()
            .find(|packet| packet.sequence == quota.sequence)
            .is_none_or(|packet| packet.command != 11027 || packet.body != quota.body)
            || self
                .cache
                .iter()
                .any(|packet| packet.sequence > quota.sequence && packet.command == 11027)
            || self.cache.iter().any(|packet| {
                packet.sequence > floor
                    && ((11001..=11022).contains(&packet.command) || packet.command == 11026)
            })
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        // The roster belongs to this date and this actor. If its first frame
        // has been evicted or another roster starts later, do not reuse it.
        if !self.cache.iter().any(|p| p.sequence == floor && p.command == 11025)
            || self.cache.iter().any(|p| p.sequence > quota.sequence && p.command == 11025)
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let packets = self
            .cache
            .iter()
            .filter(|packet| packet.sequence >= floor && packet.command == 11025)
            .cloned()
            .collect::<Vec<_>>();
        let roster = Roster::observe(&self.codec, &packets)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if !roster.owns(partner.0, partner.1) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Observation::capture(
            Ownership {
                actor: self.diagnostic.clone(),
            },
            admission,
            partner,
            quota,
            floor,
            guard.server_time(),
            &self.codec,
        )
        .map_err(|_| Error::before(Cause::InvalidPacket))
    }
    async fn date_observe(
        &mut self,
        admission: DateAdmission,
        selected: Option<(u32, u32)>,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Option<Observation>, Error> {
        self.date_clock(&admission, cancel, abandoned).await?;
        let start = self.sequence;
        let roster = self
            .date_read_packet(&admission, 11025, json!({}), cancel, abandoned)
            .await?;
        let packets = self
            .cache
            .iter()
            .filter(|packet| packet.sequence >= roster.sequence && packet.command == 11025)
            .cloned()
            .collect::<Vec<_>>();
        let observed = Roster::observe(&self.codec, &packets)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let partner = match selected {
            Some(partner) if observed.owns(partner.0, partner.1) => Some(partner),
            Some(_) => return Err(Error::before(Cause::ScopeChanged)),
            None => observed
                .select(admission.plan().requested)
                .map_err(|_| Error::before(Cause::InvalidPacket))?,
        };
        if self.cache.iter().any(|packet| {
            packet.sequence > start && [11023, 11024, 11028, 11029].contains(&packet.command)
        }) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let Some(partner) = partner else {
            return Ok(None);
        };
        let quota = self
            .date_read_packet(
                &admission,
                11027,
                json!({"partner_id":partner.0}),
                cancel,
                abandoned,
            )
            .await?;
        self.date_clock(&admission, cancel, abandoned).await?;
        self.date_capture(
            admission,
            partner,
            &quota,
            roster.sequence,
            cancel,
            abandoned,
        )
        .map(Some)
    }
    async fn date_refresh(
        &mut self,
        admission: &DateAdmission,
        target: &Target,
        progress: &mut Progress,
        previous: &Observation,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Observation, Error> {
        self.date_history(admission, target, progress)?;
        // Never combine a replacement roster with frames from the old query.
        if self.cache.iter().any(|p| p.command == 11025 && p.sequence > previous.sequence()) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let mut floor = previous.floor();
        let mut roster_end = previous.sequence();
        if self.cache.iter().any(|p| p.command == 11007 && p.sequence > floor) {
            floor = self.date_read_packet(admission, 11025, json!({}), cancel, abandoned).await?.sequence;
            roster_end = self.cache.back().ok_or_else(|| Error::before(Cause::ScopeChanged))?.sequence;
        }
        let mut quota = self
            .date_read_packet(
                admission,
                11027,
                json!({"partner_id":target.partner().0}),
                cancel,
                abandoned,
            )
            .await?;
        self.date_clock(admission, cancel, abandoned).await?;
        // A partner update may race the quota reply. Refresh both once,
        // without repeating any action or accepting a foreign roster.
        if self.cache.iter().any(|p| p.command == 11007 && p.sequence > floor) {
            self.date_history(admission, target, progress)?;
            if self.cache.iter().any(|p| p.sequence > floor &&
                ((p.command == 11025 && p.sequence > roster_end)
                    || matches!(p.command, 11001..=11006 | 11008..=11022 | 11026))) {
                return Err(Error::before(Cause::ScopeChanged));
            }
            floor = self.date_read_packet(admission, 11025, json!({}), cancel, abandoned).await?.sequence;
            roster_end = self.cache.back().ok_or_else(|| Error::before(Cause::ScopeChanged))?.sequence;
            quota = self.date_read_packet(admission, 11027, json!({"partner_id":target.partner().0}), cancel, abandoned).await?;
            self.date_clock(admission, cancel, abandoned).await?;
        }
        let fresh = self.date_capture(
            admission.clone(),
            target.partner(),
            &quota,
            floor,
            cancel,
            abandoned,
        )?;
        self.date_history(admission, target, progress)?;
        if self.cache.iter().any(|p| p.command == 11025 && p.sequence > roster_end) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        progress
            .observe(&fresh)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        Ok(fresh)
    }
    async fn date_send(
        &mut self,
        active: ActiveStep<'_>,
        permit: &mut DatePermit,
        step: Step,
        latest: &Observation,
    ) -> Result<WireAck, Error> {
        let ActiveStep {
            admission,
            target,
            progress,
            cancel,
            reply,
        } = active;
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.date_history(admission, target, progress)?;
        let packet = self
            .cache
            .iter()
            .find(|packet| packet.sequence == latest.sequence())
            .cloned()
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        let final_read = self.date_capture(
            admission.clone(),
            target.partner(),
            &packet,
            latest.floor(),
            cancel,
            reply.is_closed(),
        )?;
        progress
            .observe(&final_read)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let command = if step == Step::Start { 11023 } else { 11024 };
        let body = self
            .codec
            .encode(command, &target.values(step))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        #[cfg(test)]
        self.date_final_boundary(target, false)?;
        let mut final_error = None;
        let handoff = permit
            .handoff(target, || {
                let checked = (|| {
                    #[cfg(test)]
                    self.date_final_boundary(target, true)?;
                    self.drain_scope_input()
                        .map_err(|failure| Error::before(failure.cause))?;
                    self.date_history(admission, target, progress)?;
                    let packet = self
                        .cache
                        .iter()
                        .find(|packet| packet.sequence == latest.sequence())
                        .cloned()
                        .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
                    let final_read = self.date_capture(
                        admission.clone(),
                        target.partner(),
                        &packet,
                        latest.floor(),
                        cancel,
                        reply.is_closed(),
                    )?;
                    progress
                        .observe(&final_read)
                        .map_err(|_| Error::before(Cause::ScopeChanged))?;
                    let guard = self
                        .date_guard(admission, cancel, reply.is_closed())
                        .map_err(Error::before)?;
                    if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                        return Err(Error::before(Cause::Cancelled));
                    }
                    let guard = guard
                        .recheck(
                            &self.codec,
                            self.session_nonce,
                            self.latest_role.as_ref(),
                            self.native_clock.as_ref(),
                            self.activity_epoch.load(Ordering::SeqCst),
                        )
                        .map_err(Error::before)?;
                    Ok::<_, Error>(guard.server_time())
                })();
                checked.map_err(|error| {
                    let detail = error.to_string();
                    final_error = Some(error);
                    detail
                })
            })
            .await;
        if let Some(error) = final_error {
            return Err(error);
        }
        handoff.map_err(|_| Error::before(Cause::ScopeChanged))?;
        let spec = RequestSpec {
            command,
            expected: command,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::Mutation)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::Mutation)),
            result=tokio::time::timeout(spec.timeout,self.perform(command,&body,command,None))=>match result{
                Ok(Ok(packet))=>Ok(packet),Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::Mutation)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        let packet = self.terminal_result(ClosePhase::GuardedRequest, spec, result)?;
        let value = native::native(&self.codec, &packet, command)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        self.drain_scope_input()
            .map_err(|failure| Error::after(failure.cause, Effect::Mutation))?;
        self.date_history_except(admission, target, progress, Some(packet.sequence))
            .map_err(|error| Error::after(error.cause, Effect::Mutation))?;
        self.date_guard(admission, cancel, reply.is_closed())
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        Ok(WireAck {
            target: target.clone(),
            command,
            sequence: packet.sequence,
            value,
        })
    }
    async fn date_run(
        &mut self,
        admission: DateAdmission,
        permit: &mut DatePermit,
        progress: &mut Progress,
        report: &mut RunReport,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<Answer, Error>>,
    ) -> Result<(), Error> {
        let target = permit.target().clone();
        if !target.bound(
            &Ownership {
                actor: self.diagnostic.clone(),
            },
            &admission,
        ) || admission.plan().dry
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        progress.restore(permit.prefix()).map_err(|cause|
            run_error(report, "约会续跑回执校验失败", cause, false))?;
        let mut latest = target.observation().clone();
        while let Some(expected) = progress.next() {
            self.date_clock(&admission,cancel,reply.is_closed()).await?;
            permit.recheck().map_err(|cause| {
                run_error(
                    report,
                    "Original date run receipt check failed",
                    cause,
                    false,
                )
            })?;
            // Local reservations cannot send game commands. Use the guarded
            // clock for those, then read the live quota after all SQL waits.
            let now = self.date_guard(&admission, cancel, reply.is_closed())
                .map_err(Error::before)?.server_time();
            let step = permit
                .reserve_next(now)
                .map_err(|cause| run_error(report, "Date step reservation failed", cause, false))?;
            if step != expected {
                return Err(Error::before(Cause::ScopeChanged));
            }
            let now = self.date_guard(&admission, cancel, reply.is_closed())
                .map_err(Error::before)?.server_time();
            permit
                .prepare_next(now)
                .map_err(|cause| run_error(report, "Date step preparation failed", cause, false))?;
            permit.recheck().map_err(|cause| {
                run_error(report, "Final date receipt recheck failed", cause, false)
            })?;
            // A reward can push a new love-info packet before the next node.
            // Re-read the current partner instead of using an obsolete snapshot
            // or accepting an unsolicited change as our own acknowledgement.
            if expected == Step::Start || self.cache.iter().any(|p|
                matches!(p.command, 11007 | 11027) && p.sequence > latest.sequence())
            {
                latest = self.date_refresh(&admission, &target, progress, &latest, cancel, reply.is_closed()).await
                    .inspect_err(|_| {
                        let updates = self.cache.iter()
                            .filter(|p| p.sequence > target.floor() && (11001..=11029).contains(&p.command))
                            .rev().take(16).map(|p| (p.sequence, p.command)).collect::<Vec<_>>();
                        report.failure = Some(format!(
                            "酒店約會 {step:?}：重新核对伙伴和次数失败；上次次数序号 {}，近期伙伴消息（序号、编号，倒序）{updates:?}",
                            latest.sequence()
                        ));
                    })?;
                if !progress.points_match(&latest) {
                    return Err(run_error(report,"约会好感度变化","与上一节点已确认值不符".into(),false));
                }
            }
            let ack = self
                .date_send(
                    ActiveStep {
                        admission: &admission,
                        target: &target,
                        progress: &mut *progress,
                        cancel,
                        reply,
                    },
                    permit,
                    step,
                    &latest,
                )
                .await.inspect_err(|_| {
                    let updates = self.cache.iter().filter(|p| p.sequence > latest.sequence())
                        .map(|p| p.command).take(16).collect::<Vec<_>>();
                    report.failure=Some(format!("酒店約會 {step:?}：发送校验或应答未完成；期间更新 {updates:?}"));
                })?;
            let confirmed = progress.accept(&ack).map_err(|cause| {
                run_error(report, "Native date acknowledgment invalid", cause, true)
            })?;
            report.evidence.push(confirmed.evidence().clone());
            if matches!(step, Step::Node(_)) {
                report.nodes.push(confirmed.evidence().clone());
            }
            permit.confirm_step(&confirmed).map_err(|cause| {
                run_error(
                    report,
                    "Date step confirmed natively but receipt persistence failed",
                    cause,
                    true,
                )
            })?;
        }
        let after = self
            .date_refresh(&admission, &target, progress, &latest, cancel, reply.is_closed())
            .await?;
        let settled = target.settle(progress, &after).map_err(|cause| {
            run_error(
                report,
                "Independent date quota did not settle the run",
                cause,
                true,
            )
        })?;
        report.done = true;
        report.evidence.push(settled.evidence().clone());
        permit.settle(&settled).map_err(|cause| {
            run_error(
                report,
                "Date run settled natively but receipt persistence/reopen failed",
                cause,
                true,
            )
        })?;
        let final_read = self
            .date_refresh(&admission, &target, progress, &after, cancel, reply.is_closed())
            .await?;
        target.settle(progress, &final_read).map_err(|cause| {
            run_error(report, "Final date quota publication failed", cause, true)
        })?;
        report.after = Some(final_read);
        Ok(())
    }
    pub(super) async fn hotel_date_message(&mut self, message: DateMessage) -> bool {
        let DateMessage {
            admission,
            operation,
            cancel,
            reply,
        } = message;
        let mut run_fatal = false;
        let result = match operation {
            Operation::Observe(selected) => self
                .date_observe(admission, selected, &cancel, reply.is_closed())
                .await
                .map(|value| Answer::Observed(value.map(Box::new))),
            Operation::Run(mut permit) => {
                let mut progress = Progress::new(permit.target().clone());
                let daily=admission.daily_step().is_some();
                let mut report = RunReport {
                    daily_terminal:None,done: false,
                    nodes: Vec::new(),
                    evidence: Vec::new(),
                    after: None,
                    failure: None,
                };
                if let Err(error) = self
                    .date_run(
                        admission,
                        &mut permit,
                        &mut progress,
                        &mut report,
                        &cancel,
                        &reply,
                    )
                    .await
                {
                    run_fatal = error.outcome != Outcome::NotSent
                        || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected);
                    let mut cause = report
                        .failure
                        .take()
                        .map_or_else(|| error.to_string(), |detail| format!("{detail}; {error}"));
                    if permit.may_unsent() {
                        if let Err(save) = permit.unsent() {
                            cause = format!("{cause}; same-live date not-sent save failed: {save}");
                        }
                    }
                    report.failure = Some(cause);
                }
                if daily&&report.done&&report.failure.is_none(){match permit.daily_terminal(){Ok(terminal)=>report.daily_terminal=Some(terminal),Err(reason)=>report.failure=Some(reason)}}
                report.evidence.push(permit.receipt_waits());
                Ok(Answer::Run(Box::new(report)))
            }
        };
        let fatal = run_fatal
            || matches!(&result,Err(error)if error.outcome!=Outcome::NotSent
            ||matches!(error.cause,Cause::InvalidPacket|Cause::Disconnected));
        let _ = reply.send(result);
        fatal
    }
}
#[cfg(test)]
#[path = "hotel_date_tests.rs"]
mod tests;
#[cfg(all(test, windows))]
pub(crate) use tests::public38_fixture;
