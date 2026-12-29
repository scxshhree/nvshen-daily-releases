use super::*;
use crate::{
    assets::diamond_history::{quickbattle::CostProof, DiamondSnapshot},
    economic::quickbattle::QuickPermit,
    economic_callers::quickbattle::QuickAdmission,
    economic_resources::complete_native_packet,
    free_rewards::{Kind, Observation as SummaryObservation, ObservationState, ResultSummary},
    quickbattle::{
        counters, fingerprint, Mode, Next, State, StoredObservation, StoredSettlement,
        StoredTarget, Wallet, CONTRACT,
    },
};

pub(super) struct QuickMessage {
    admission: QuickAdmission,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<QuickAnswer, Error>>,
}
#[cfg(test)]
type AfterHandoff = Box<dyn FnMut(&mut Actor, &Target) -> Result<(), String>>;
#[cfg(test)]
std::thread_local! {
    static AFTER_HANDOFF:std::cell::RefCell<Option<AfterHandoff>>=
        const{std::cell::RefCell::new(None)};
}
#[cfg(test)]
fn set_after_handoff(value: Option<AfterHandoff>) {
    AFTER_HANDOFF.with(|slot| *slot.borrow_mut() = value);
}
impl QuickMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

#[derive(Clone)]
struct NativeObservation {
    admission: QuickAdmission,
    actor: Arc<CloseState>,
    stored: StoredObservation,
    diamonds: Option<DiamondSnapshot>,
}

#[derive(Clone)]
pub(crate) struct Target {
    before: NativeObservation,
    stored: StoredTarget,
}
impl Target {
    pub(crate) fn stored(&self) -> &StoredTarget {
        &self.stored
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.before.admission.recheck()?;
        if self.stored.identity != self.before.admission.identity()
            || self.stored.run_id != self.before.admission.run_id()
            || self.stored.options != *self.before.admission.options()
            || self.stored.before != self.before.stored
        {
            return Err("Quick-battle target lost its original admission".into());
        }
        self.stored.validate()
    }
    pub(crate) fn journal_path(&self) -> Result<&std::path::Path, String> {
        self.before.admission.journal_path()
    }
    pub(crate) fn budget(&self) -> Option<&crate::spending::Gate> {
        self.before.admission.budget()
    }
    fn bound(&self, actor: &Actor, admission: &QuickAdmission) -> bool {
        Arc::ptr_eq(&self.before.actor, &actor.diagnostic) && self.before.admission.same(admission)
    }
}

pub(crate) struct Settlement {
    target: Target,
    stored: StoredSettlement,
}
impl Settlement {
    pub(crate) fn stored(&self) -> &StoredSettlement {
        &self.stored
    }
    pub(crate) fn matches(&self, target: &Target) -> bool {
        self.target.before.admission.same(&target.before.admission)
            && Arc::ptr_eq(&self.target.before.actor, &target.before.actor)
            && self.target.stored == target.stored
    }
}

impl Session {
    pub(crate) async fn run_quickbattle(
        &self,
        admission: QuickAdmission,
        cancel: &CancellationToken,
    ) -> Result<ResultSummary, String> {
        Ok(self.run_quickbattle_answer(admission,cancel).await?.summary)
    }
    pub(crate) async fn run_quickbattle_answer(&self,admission:QuickAdmission,cancel:&CancellationToken)->Result<QuickAnswer,String>{
        admission.recheck()?;
        if cancel.is_cancelled() || !self.is_connected() {
            return Err("Quick battle stopped or disconnected before admission".into());
        }
        let (reply, received) = oneshot::channel();
        let effect = if admission.options().writes() {
            Effect::Mutation
        } else {
            Effect::ReadOnly
        };
        tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled).to_string()),
            sent=self.messages.send(Message::QuickBattle(Box::new(QuickMessage{
                admission,cancel:cancel.clone(),reply,
            })))=>sent.map_err(|_|Error::before(Cause::Disconnected).to_string())?,
        }
        // Do not abandon an owned mutation when cancellation is requested.
        received
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, effect)))
            .map_err(|error| error.to_string())
    }
}

impl Actor {
    fn quick_identity(
        &self,
        admission: &QuickAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<(), Error> {
        if cancel.is_cancelled() || self.stop.is_cancelled() || abandoned {
            return Err(Error::before(Cause::Cancelled));
        }
        crate::login::legacy_process::ensure_absent()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        admission
            .actor_identity(&self.codec, self.session_nonce, self.latest_role.as_ref())
            .map_err(|_| Error::before(Cause::ScopeChanged))
    }

    fn quick_guard(
        &self,
        admission: &QuickAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<SendGuard, Error> {
        self.quick_identity(admission, cancel, abandoned)?;
        admission
            .actor_guard(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
            )
            .map_err(|_| Error::before(Cause::ScopeChanged))
    }

    async fn quick_clock(
        &mut self,
        admission: &QuickAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<(), Error> {
        self.quick_identity(admission, cancel, abandoned)?;
        self.observe_native_clock_for(cancel, NativeClockUse::MutationPreparation)
            .await?;
        self.quick_guard(admission, cancel, abandoned)?;
        Ok(())
    }

    async fn quick_read(
        &mut self,
        admission: &QuickAdmission,
        command: u16,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Packet, Error> {
        let expected = match command {
            13006 => 13006,
            10300 => 10302,
            _ => return Err(Error::before(Cause::InvalidPacket)),
        };
        self.trace.begin(ClosePhase::Request, CloseStage::Draining);
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.quick_guard(admission, cancel, abandoned)?;
        let body = self
            .codec
            .encode(command, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let spec = RequestSpec {
            command,
            expected,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        };
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout(spec.timeout,self.perform(command,&body,expected,None))=>match result {
                Ok(Ok(packet))=>Ok(packet),
                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let packet = self.terminal_result(ClosePhase::Request, spec, result)?;
        complete_native_packet(&self.codec, &packet)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        self.drain_scope_input()
            .map_err(|failure| Error::after(failure.cause, Effect::ReadOnly))?;
        self.quick_guard(admission, cancel, abandoned)?;
        Ok(packet)
    }

    async fn quick_bag(
        &mut self,
        admission: &QuickAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Vec<Packet>, Error> {
        self.quick_guard(admission, cancel, abandoned)?;
        let spec = RequestSpec {
            command: 10500,
            expected: 10500,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(20),
        };
        self.trace
            .begin(ClosePhase::BagCollection, CloseStage::Draining);
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout(spec.timeout,self.collect_bag(10500))=>match result {
                Ok(Ok(packets))=>Ok(packets),
                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let packets = self.terminal_result(ClosePhase::BagCollection, spec, result)?;
        self.drain_scope_input()
            .map_err(|failure| Error::after(failure.cause, Effect::ReadOnly))?;
        self.quick_guard(admission, cancel, abandoned)?;
        Ok(packets)
    }

    fn quick_history(&self, floor: u64) -> Result<(), Error> {
        if self
            .cache
            .front()
            .is_none_or(|packet| packet.sequence > floor.saturating_add(1))
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Ok(())
    }

    async fn quick_observe(
        &mut self,
        admission: &QuickAdmission,
        with_wallet: bool,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<NativeObservation, Error> {
        self.quick_clock(admission, cancel, abandoned).await?;
        let floor = self.sequence;
        let state_packet = self.quick_read(admission, 13006, cancel, abandoned).await?;
        let state = State::parse(
            complete_native_packet(&self.codec, &state_packet)
                .map_err(|_| Error::before(Cause::InvalidPacket))?
                .clone(),
        )
        .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let packets = self.quick_bag(admission, cancel, abandoned).await?;
        let vouchers = crate::inventory::quickbattle_vouchers(&self.codec, &packets)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let bag_sequence = packets
            .first()
            .ok_or_else(|| Error::before(Cause::InvalidPacket))?
            .sequence;
        let bag_end = packets
            .last()
            .ok_or_else(|| Error::before(Cause::InvalidPacket))?
            .sequence;
        let inventory_epoch = self.inventory_epoch.load(Ordering::SeqCst);
        let assets = if with_wallet {
            Some(self.quick_read(admission, 10300, cancel, abandoned).await?)
        } else {
            None
        };
        self.quick_clock(admission, cancel, abandoned).await?;
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        let guard = self.quick_guard(admission, cancel, abandoned)?;
        self.quick_history(floor)?;
        if self.inventory_epoch.load(Ordering::SeqCst) != inventory_epoch
            || self
                .cache
                .iter()
                .any(|packet| packet.sequence > state_packet.sequence && packet.command == 13006)
            || self.cache.iter().any(|packet| {
                packet.sequence > bag_end
                    && [10500, 10504, 10510, 10511, 10512].contains(&packet.command)
            })
            || self
                .cache
                .iter()
                .any(|packet| packet.sequence > floor && packet.command == 13004)
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let diamonds = with_wallet.then(|| self.diamonds.snapshot());
        let wallet = match (&assets, &diamonds) {
            (Some(packet), Some(diamonds)) => {
                let value = complete_native_packet(&self.codec, packet)
                    .map_err(|_| Error::before(Cause::InvalidPacket))?;
                let amounts = diamonds
                    .values()
                    .ok_or_else(|| Error::before(Cause::InvalidPacket))?;
                if !crate::login::gateway::valid_assets(value)
                    || amounts.full_baseline().sequence() != packet.sequence
                    || diamonds.cursor() != self.sequence
                {
                    return Err(Error::before(Cause::ScopeChanged));
                }
                Some(Wallet {
                    gold: amounts.gold().value(),
                    red_gold: amounts.red_gold().value(),
                })
            }
            (None, None) => None,
            _ => return Err(Error::before(Cause::InvalidPacket)),
        };
        let stored = StoredObservation {
            state,
            vouchers,
            wallet,
            floor,
            state_sequence: state_packet.sequence,
            bag_sequence,
            bag_end,
            asset_sequence: assets.as_ref().map(|packet| packet.sequence),
            cursor: self.sequence,
            inventory_epoch,
            now: guard.server_time(),
            scope: guard.evidence(),
        };
        stored
            .validate(
                admission.role().rid,
                &admission.role().server_id,
                guard.service_day(),
            )
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        Ok(NativeObservation {
            admission: admission.clone(),
            actor: self.diagnostic.clone(),
            stored,
            diamonds,
        })
    }

    fn quick_target(
        &self,
        admission: &QuickAdmission,
        before: NativeObservation,
        mode: Mode,
        index: usize,
    ) -> Result<Target, Error> {
        if !before.admission.same(admission) || !Arc::ptr_eq(&before.actor, &self.diagnostic) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let stored = StoredTarget {
            contract: CONTRACT.into(),
            identity: admission.identity().into(),
            run_id: admission.run_id().into(),
            index: u8::try_from(index).map_err(|_| Error::before(Cause::InvalidPacket))?,
            rid: admission.role().rid,
            server: admission.role().server_id.clone(),
            day: crate::spending::server_day(before.stored.now)
                .map_err(|_| Error::before(Cause::ScopeChanged))?,
            revision: admission.revision().map(str::to_string),
            options: admission.options().clone(),
            mode,
            before: before.stored.clone(),
            origin: admission.evidence(),
        };
        let target = Target { before, stored };
        target
            .recheck()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        Ok(target)
    }

    fn quick_final(
        &mut self,
        admission: &QuickAdmission,
        target: &Target,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<(u64, i64, Value), String> {
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause).to_string())?;
        let guard = self
            .quick_guard(admission, cancel, abandoned)
            .map_err(|error| error.to_string())?;
        self.quick_history(target.stored.before.floor)
            .map_err(|error| error.to_string())?;
        if !target.bound(self, admission)
            || self.inventory_epoch.load(Ordering::SeqCst) != target.stored.before.inventory_epoch
            || self.cache.iter().any(|packet| {
                packet.sequence > target.stored.before.cursor
                    && [13004, 13006, 13007, 10500, 10504, 10510, 10511, 10512]
                        .contains(&packet.command)
            })
            || target.before.diamonds.as_ref() != Some(&self.diamonds.snapshot())
        {
            return Err(
                "Quick-battle state, inventory or wallet changed at the wire boundary".into(),
            );
        }
        target.recheck()?;
        Ok((self.sequence, guard.server_time(), guard.evidence()))
    }

    async fn quick_send(
        &mut self,
        admission: &QuickAdmission,
        permit: &mut QuickPermit,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<QuickAnswer, Error>>,
    ) -> Result<(u64, Packet), Error> {
        let target = permit.target().clone();
        let body = self
            .codec
            .encode(13004, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
        let wire = permit
            .handoff(|| self.quick_final(admission, &target, cancel, reply.is_closed()))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        #[cfg(test)]
        {
            let mut boundary = AFTER_HANDOFF.with(|slot| slot.borrow_mut().take());
            let checked = boundary
                .as_mut()
                .map_or(Ok(()), |boundary| boundary(self, &target));
            AFTER_HANDOFF.with(|slot| *slot.borrow_mut() = boundary);
            checked.map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        }
        // SQLite COMMIT may wait; recheck after it, immediately before the native send.
        let final_wire = self
            .quick_final(admission, &target, cancel, reply.is_closed())
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        if final_wire.0 != wire {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        let account_permit = admission.send_permit()
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        let previous = self.inventory_epoch.fetch_add(1, Ordering::SeqCst);
        self.dispatch_reads.quickbattle_bag_invalidated(previous, self.sequence);
        self.activity_epoch.fetch_add(1, Ordering::SeqCst);
        let spec = RequestSpec {
            command: 13004,
            expected: 13004,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::Mutation)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::Mutation)),
            result=tokio::time::timeout(spec.timeout,self.perform_with_account_permit(13004,&body,13004,None,account_permit))=>match result {
                Ok(Ok(packet))=>Ok(packet),
                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::Mutation)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        let packet = self.terminal_result(ClosePhase::GuardedRequest, spec, result)?;
        let value = complete_native_packet(&self.codec, &packet)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        if value.as_object().is_none_or(|value| value.len() != 2)
            || value["code"].as_u64() != Some(1)
            || !value["msg"].is_string()
        {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        Ok((wire, packet))
    }

    fn quick_settlement(
        &self,
        target: &Target,
        wire: u64,
        ack: &Packet,
        after: &NativeObservation,
    ) -> Result<Settlement, Error> {
        if !target.bound(self, &after.admission) || ack.command != 13004 {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        self.quick_history(wire)
            .map_err(|error| Error::after(error.cause, Effect::Mutation))?;
        let relevant = self
            .cache
            .iter()
            .filter(|packet| {
                packet.sequence > wire
                    && packet.sequence <= after.stored.cursor
                    && [13004, 13007].contains(&packet.command)
            })
            .collect::<Vec<_>>();
        if relevant
            .iter()
            .filter(|packet| packet.command == 13004)
            .count()
            != 1
            || relevant
                .iter()
                .any(|packet| packet.command == 13004 && packet.sequence != ack.sequence)
        {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        let mut reward_pushes = Vec::new();
        for packet in relevant
            .into_iter()
            .filter(|packet| packet.command == 13007)
        {
            let value = complete_native_packet(&self.codec, packet)
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
            if value["type"].as_u64() != Some(2) {
                return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
            }
            reward_pushes.push(json!({"sequence":packet.sequence,"nativeReply":value}));
        }
        let cost = CostProof::observe(
            target
                .before
                .diamonds
                .as_ref()
                .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::Mutation))?,
            wire,
            ack.sequence,
            after
                .diamonds
                .as_ref()
                .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::Mutation))?,
            target.stored.mode,
        )
        .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        let stored = StoredSettlement {
            target_sha256: fingerprint(target.stored())
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?,
            ack_sequence: ack.sequence,
            wire_sequence: wire,
            ack: complete_native_packet(&self.codec, ack)
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?
                .clone(),
            after: after.stored.clone(),
            cost: cost.stored().clone(),
            reward_pushes,
        };
        stored
            .validate(target.stored())
            .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
        Ok(Settlement {
            target: target.clone(),
            stored,
        })
    }

    async fn quick_run(
        &mut self,
        admission: &QuickAdmission,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<QuickAnswer, Error>>,
        result: &mut ResultSummary,native:&mut daily::DailyQuickProgress,
    ) -> Result<(), Error> {
        let options = admission.options().clone();
        if options.times == 0 {
            native.ended=Some(crate::daily_complete::StepDisposition::ConfiguredNoAction);
            result.kind = Kind::Skipped;
            result.detail = "Quick-battle times are zero; no native query or mutation".into();
            return Ok(());
        }
        let mut current = self
            .quick_observe(admission, false, cancel, reply.is_closed())
            .await?;
        result
            .evidence
            .push(json!({"nativeQuickbattle":current.stored}));
        if options.dry {
            native.ended=Some(crate::daily_complete::StepDisposition::Preview);
            result.kind = Kind::Queried;
            let available = u64::from(current.stored.state.fast_combat_free_num)
                + current
                    .stored
                    .vouchers
                    .total()
                    .map_err(|_| Error::before(Cause::InvalidPacket))?;
            result.remaining_rewards = usize::try_from(u64::from(options.times).min(available))
                .map_err(|_| Error::before(Cause::InvalidPacket))?;
            result.detail =
                "Quick-battle original preview; no assets, reservation or mutation".into();
            return Ok(());
        }
        let mut free = 0usize;
        let mut items = 0usize;
        let mut paid = 0usize;
        let mut skipped_paid = false;
        loop {
            let mode = match options
                .next(&current.stored.state, &current.stored.vouchers, result.done)
                .map_err(|_| Error::before(Cause::InvalidPacket))?
            {
                Next::Use(Mode::Paid50) if admission.budget().is_none() => {
                    skipped_paid = true;
                    break;
                }
                Next::Use(mode) => mode,
                Next::Limit => break,
                Next::Exhausted if options.stop_on_empty => break,
                Next::Exhausted => {
                    result.detail =
                        "Quick-battle resources exhausted; higher paid tiers are not admitted"
                            .into();
                    return Err(Error::before(Cause::ScopeChanged));
                }
            };
            let before = self
                .quick_observe(admission, true, cancel, reply.is_closed())
                .await?;
            if before.stored.state != current.stored.state
                || before.stored.vouchers != current.stored.vouchers
            {
                return Err(Error::before(Cause::ScopeChanged));
            }
            let target = self.quick_target(admission, before, mode, result.done)?;
            let journal = admission
                .journal()
                .map_err(|_| Error::before(Cause::ScopeChanged))?
                .clone();
            let mut permit = journal
                .reserve_quickbattle(target)
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            result.evidence.push(permit.evidence());
            native.had_wire=true;
            let attempt = async {
                let (wire, ack) = self
                    .quick_send(admission, &mut permit, cancel, reply)
                    .await?;
                let after = self
                    .quick_observe(admission, true, cancel, reply.is_closed())
                    .await
                    .map_err(|error| Error::after(error.cause, Effect::Mutation))?;
                let proof = self.quick_settlement(permit.target(), wire, &ack, &after)?;
                permit
                    .settle(&proof)
                    .map_err(|_| Error::after(Cause::ScopeChanged, Effect::Mutation))?;
                Ok::<_, Error>((after, proof))
            }
            .await;
            match attempt {
                Ok((after, proof)) => {
                    if admission.daily_step().is_some(){native.terminals.push(permit.daily_terminal().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?);}
                    result.done += 1;
                    match mode {
                        Mode::Free => free += 1,
                        Mode::Voucher => items += 1,
                        Mode::Paid50 => paid += 1,
                    }
                    result
                        .evidence
                        .push(json!({"quickbattleSettled":true,"mode":mode,
                        "receipt":permit.evidence(),"proof":proof.stored()}));
                    result.evidence.push(counters(free, items, paid));
                    current = after;
                }
                Err(error) => {
                    let save = if permit.attempted() {
                        permit.account_unknown()
                    } else {
                        permit.unsent().map(|_| 0)
                    };
                    result.evidence.push(permit.evidence());
                    match save {
                        Ok(amount) if amount > 0 => {
                            result.evidence.push(json!({
                                "quickbattleAccountedUnknown":amount,
                                "businessConfirmed":false,"taskReceiptUnresolved":true,
                            }));
                        }
                        Ok(_) => {}
                        Err(cause) => {
                            result.observations.push(SummaryObservation {
                                label: "快速作戰收据".into(),
                                state: ObservationState::Failed,
                                detail: format!("收据未能保存，原记录保留：{cause}"),
                            });
                            result
                                .evidence
                                .push(json!({"receiptPersistenceFailure":cause}));
                        }
                    }
                    return Err(error);
                }
            }
        }
        native.ended=Some(crate::daily_complete::StepDisposition::Confirmed);
        result.kind = if result.done > 0 {
            Kind::Completed
        } else {
            Kind::Ready
        };
        result.detail=format!("Quick battle independently settled {0} uses: free {free}, voucher {items}, 50-diamond {paid}",
            result.done);
        if skipped_paid {
            result.detail.push_str("；当前角色没有可用的 50 钻预算，未购买");
        }
        result.evidence.push(counters(free, items, paid));
        Ok(())
    }

    pub(super) async fn quickbattle_message(&mut self, message: QuickMessage) -> bool {
        let QuickMessage {
            admission,
            cancel,
            reply,
        } = message;
        let mut result = ResultSummary {
            task: "fastcombat",
            kind: Kind::Ready,
            done: 0,
            remaining_rewards: 0,
            detail: String::new(),
            evidence: vec![],
            observations: vec![],
        };
        let mut native=daily::DailyQuickProgress::default();
        let failure = self
            .quick_run(&admission, &cancel, &reply, &mut result,&mut native)
            .await
            .err();
        let fatal = failure.as_ref().is_some_and(|error| {
            error.outcome != Outcome::NotSent
                || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected)
        });
        let at=self.native_clock.as_ref().and_then(|clock|clock.server_time()).unwrap_or(0);
        let daily=DailyQuickFacts::capture(&admission,native.terminals,native.ended,failure.as_ref(),at,native.had_wire);
        if let Some(error) = failure {
            result.kind = Kind::Failed;
            let detail = std::mem::take(&mut result.detail);
            result.detail = if detail.is_empty() {
                error.to_string()
            } else {
                format!("{detail}; {error}")
            };
        }
        let mut free = 0;
        let mut items = 0;
        let mut paid = 0;
        let mut accounted = 0;
        for evidence in &result.evidence {
            if evidence["kind"] == "quick-battle" {
                free = evidence["free"].as_u64().unwrap_or(0);
                items = evidence["items"].as_u64().unwrap_or(0);
                paid = evidence["paid"].as_u64().unwrap_or(0);
            }
            if let Some(amount) = evidence["quickbattleAccountedUnknown"].as_u64() {
                accounted += amount;
            }
        }
        result.observations.push(SummaryObservation{
            label:"快速作戰".into(),
            state:if result.kind==Kind::Failed {ObservationState::Failed}else{ObservationState::Info},
            detail:format!("已确认{}次：免费{free}、道具{items}、50钻{paid}；确认支出{}钻；待核实已按上限记账{accounted}钻",
                result.done,paid*50),
        });
        let _ = reply.send(Ok(QuickAnswer{summary:result,daily}));
        fatal
    }
}

#[cfg(test)]
#[path = "quickbattle_tests.rs"]
pub(crate) mod tests;
#[path="quickbattle_daily.rs"]pub(crate) mod daily;
pub(crate) use daily::DailyQuickFacts;
pub(crate) struct QuickAnswer{pub(crate) summary:ResultSummary,pub(crate) daily:Result<Option<DailyQuickFacts>,String>}
