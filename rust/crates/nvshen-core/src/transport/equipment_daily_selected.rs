//! A single actor message owns reads, durable preparation, one11080 and publication.
use super::*;
use crate::{
    assets::CoinSnapshot,
    economic_callers::ServerSelectedDailyAdmission,
    equipment_daily_selected::{self as native, Frame, ReadStamp, StoredQuote, StoredTerminal},
};

#[derive(Clone)]
pub(crate) struct ActorOrigin {
    pairing: Arc<CloseState>,
    nonce: crate::assets::SessionNonce,
}
impl ActorOrigin {
    pub(crate) fn matches(&self, session: &Session) -> bool {
        self.nonce == session.scope_nonce() && Arc::ptr_eq(&self.pairing, &session.diagnostic)
    }
    fn matches_actor(&self, actor: &Actor) -> bool {
        self.nonce == actor.session_nonce && Arc::ptr_eq(&self.pairing, &actor.diagnostic)
    }
    fn activity(&self) -> Result<u64, Cause> {
        self.pairing
            .equipment_daily_activity()
            .ok_or(Cause::ScopeChanged)
    }
}

pub(crate) struct SelectedPlan {
    stored: StoredQuote,
    admission: ServerSelectedDailyAdmission,
    origin: ActorOrigin,
    before: CoinSnapshot,
    activity: u64,
}
impl SelectedPlan {
    pub(crate) fn stored(&self) -> &StoredQuote {
        &self.stored
    }
    pub(crate) fn admission(&self) -> &ServerSelectedDailyAdmission {
        &self.admission
    }
}
pub(crate) struct SelectedProof {
    original: Arc<SelectedPlan>,
    stored: StoredTerminal,
    evidence: Value,
}
impl SelectedProof {
    pub(crate) fn original(&self) -> &Arc<SelectedPlan> {
        &self.original
    }
    pub(crate) fn stored(&self) -> &StoredTerminal {
        &self.stored
    }
    pub(crate) fn evidence(&self) -> &Value {
        &self.evidence
    }
}
pub(crate) struct PublishedDaily {
    evidence: Value,
    clock: NativeTime,
    origin: ActorOrigin,
    activity: u64,
    consumed: bool,
    daily:Option<daily_complete::DailyEquipmentFacts>,
}
impl std::fmt::Debug for PublishedDaily {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("PublishedDaily")
            .field("evidence", &self.evidence)
            .finish_non_exhaustive()
    }
}
impl Session {
    pub(crate) fn equipment_daily_origin(&self) -> ActorOrigin {
        ActorOrigin {
            pairing: Arc::clone(&self.diagnostic),
            nonce: self.session_nonce,
        }
    }
    pub(crate) async fn run_selected_equipment_daily(
        &self,
        admission: ServerSelectedDailyAdmission,
        cancel: &CancellationToken,
    ) -> Result<Value, Error> {
        admission
            .check_session(self, admission.initial())
            .map_err(Error::before)?;
        if admission.options().disabled() {
            return Ok(json!({"disabled":true,"confirmedCompositions":0,"confirmedItems":0}));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let original = admission.clone();
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            sent=self.messages.send(Message::SelectedEquipmentDaily {
                admission:Box::new(admission),cancel:cancel.clone(),reply,
            })=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        let result = receive.await.unwrap_or_else(|_| {
            Err(Error::after(
                Cause::Disconnected,
                if original.options().dry_run() {
                    Effect::ReadOnly
                } else {
                    Effect::Mutation
                },
            ))
        })?;
        let checked = (|| {
            if cancel.is_cancelled() {
                return Err(Cause::Cancelled);
            }
            if !self.is_connected() {
                return Err(Cause::Disconnected);
            }
            if !result.origin.matches(self) || result.origin.activity()? != result.activity {
                return Err(Cause::ScopeChanged);
            }
            original.check_session(self, &result.clock)?;
            if cancel.is_cancelled() {
                return Err(Cause::Cancelled);
            }
            if !self.is_connected() {
                return Err(Cause::Disconnected);
            }
            if result.origin.activity()? != result.activity {
                return Err(Cause::ScopeChanged);
            }
            result.clock.server_time(self)?;
            Ok(())
        })();
        checked.map_err(|cause| {
            Error::after(
                cause,
                if result.consumed {
                    Effect::Mutation
                } else {
                    Effect::ReadOnly
                },
            )
        })?;
        Ok(result.evidence)
    }
}

impl Actor {
    pub(super) fn selected_daily_terminal(&self, error: &Error) {
        if self.diagnostic.get().is_some() {
            return;
        }
        let mutation = error.outcome == Outcome::UnknownWrite;
        let spec = RequestSpec {
            command: if mutation { 11080 } else { 10400 },
            expected: if mutation { 11080 } else { 10400 },
            effect: if mutation {
                Effect::Mutation
            } else {
                Effect::ReadOnly
            },
            timeout: Duration::from_secs(6),
        };
        let reason = match error.cause {
            Cause::Cancelled => CloseReason::RequestCancelled,
            Cause::Disconnected => CloseReason::Disconnected,
            Cause::Timeout => CloseReason::Timeout,
            Cause::InvalidPacket | Cause::ScopeChanged => CloseReason::InvalidPacket,
        };
        self.record_close(CloseContext::active(
            ClosePhase::GuardedRequest,
            spec,
            error,
            reason,
            None,
        ));
    }
    fn selected_daily_context(
        &mut self,
        admission: &ServerSelectedDailyAdmission,
        cancel: &CancellationToken,
        closed: bool,
    ) -> Result<(SendGuard, NativeTime), Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() || closed {
            return Err(Cause::Cancelled);
        }
        admission.recheck().inspect_err(|err|eprintln!("装备设置 {err}")).map_err(|_| Cause::ScopeChanged)?;
        crate::login::legacy_process::ensure_absent().map_err(|_| Cause::ScopeChanged)?;
        if let Err(failure) = self.drain_scope_input() {
            let error = self.donation_prewire_error(ClosePhase::GuardPreparation, failure, None);
            return Err(error.cause);
        }
        if !admission.actor().matches_actor(self) || !self.receiver.is_empty() {
            eprintln!("装备前置校验位置 {}",line!()); return Err(Cause::ScopeChanged);
        }
        let checked = admission.check_actor(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )?;
        if cancel.is_cancelled() || self.stop.is_cancelled() || closed {
            return Err(Cause::Cancelled);
        }
        Ok(checked)
    }
    fn selected_daily_frames(&self, after: u64) -> Result<Vec<Frame>, Cause> {
        let frames = self
            .cache
            .iter()
            .filter(|packet| packet.sequence > after)
            .map(|packet| Frame::capture(&self.codec, packet).map_err(|_| Cause::InvalidPacket))
            .collect::<Result<Vec<_>, _>>()?;
        if frames.len() > native::MAX_FRAMES
            || self.sequence.checked_sub(after) != Some(frames.len() as u64)
            || frames
                .iter()
                .enumerate()
                .any(|(index, frame)| after.checked_add(index as u64 + 1) != Some(frame.sequence))
            || frames.iter().map(|frame| frame.body.len()).sum::<usize>() > native::MAX_BYTES
        {
            eprintln!("装备前置校验位置 {}",line!()); return Err(Cause::ScopeChanged);
        }
        Ok(frames)
    }
    async fn selected_daily_read(
        &mut self,
        command: u16,
        root: Option<u32>,
        after_craft: Option<u64>,
        admission: &ServerSelectedDailyAdmission,
        cancel: &CancellationToken,
        closed: bool,
        reads: &mut Vec<ReadStamp>,
    ) -> Result<Packet, Error> {
        self.selected_daily_context(admission, cancel, closed)
            .inspect_err(|err|eprintln!("装备准备 {} {err:?}",line!())).map_err(Error::before)?;
        let expected = match command {
            10300 => 10302,
            10400 | 1199 | 11079 => command,
            _ => return Err(Error::before(Cause::ScopeChanged)),
        };
        if (command == 11079) != root.is_some() {
            eprintln!("装备读取位置 {}",line!()); return Err(Error::before(Cause::ScopeChanged));
        }
        let values = root.map_or_else(|| json!({}), |root| json!({"base_id":root,"num":1}));
        let body = self
            .codec
            .encode(command, &values)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let daily_account=admission.daily_v8().map(|step|step.account_read_permit().map_err(|_|Error::before(Cause::ScopeChanged))).transpose()?;
        let issued_after = self.sequence;
        let spec = RequestSpec {
            command,
            expected,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        };
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout(spec.timeout,async {
                if command == 10300 {
                    let coins = self.coins.snapshot();
                    let source = match coins.values() {
                        Some(values) if after_craft.is_none_or(|cursor| values.coin().observation().sequence() > cursor)
                            && self.latest_assets.as_ref().and_then(|a| a.data.as_ref())
                                .is_some_and(|data| data["coin"] == values.coin().value()) => AssetRead::WalletOnly,
                        _ => AssetRead::Server,
                    };
                    self.read_wallet(&body, daily_account, source).await
                } else {
                    self.perform_with_account_permit(command,&body,expected,None,daily_account).await
                }
            })=>{
                match result {
                    Ok(Ok(packet))=>Ok(packet),
                    Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                    Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
                }
            }
        };
        let result = result.and_then(|packet| {
            crate::economic_resources::complete_native_packet(&self.codec, &packet).map_err(
                |_| TerminalFailure::after(Cause::InvalidPacket.into(), Effect::ReadOnly),
            )?;
            self.selected_daily_context(admission, cancel, closed)
                .map_err(|cause| TerminalFailure::after(cause.into(), Effect::ReadOnly))?;
            Ok(packet)
        });
        let packet = self.terminal_result(ClosePhase::Request, spec, result).inspect_err(|e|eprintln!("装备查询 {command}: {e:?}"))?;
        reads.push(ReadStamp {
            command,
            expected,
            issued_after,
            reply: packet.sequence,
            root,
        });
        Ok(packet)
    }
    fn selected_daily_prefix(
        &mut self,
        plan: &SelectedPlan,
        cancel: &CancellationToken,
        closed: bool,
    ) -> Result<SendGuard, Cause> {
        let (guard, _) = self.selected_daily_context(&plan.admission, cancel, closed)?;
        if !plan.origin.matches_actor(self) {
            eprintln!("装备前置校验位置 {}",line!()); return Err(Cause::ScopeChanged);
        }
        let events = self.selected_daily_frames(plan.stored.before_cursor)?;
        if plan.activity.checked_add(events.len() as u64) != Some(plan.origin.activity()?)
            || events.iter().any(|frame| {
                matches!(
                    frame.command,
                    10301
                        | 10302
                        | 10305
                        | 10400
                        | 10403
                        | 10409
                        | 10501
                        | 10505
                        | 10510
                        | 10511
                        | 10512
                        | 11079
                        | 11080
                        | 11081
                        | 1199
                        | 10102
                )
            })
        {
            eprintln!("装备前置校验位置 {}",line!()); return Err(Cause::ScopeChanged);
        }
        Ok(guard)
    }
    fn selected_daily_exact(
        &mut self,
        admission: &ServerSelectedDailyAdmission,
        cursor: u64,
        activity: u64,
        cancel: &CancellationToken,
        closed: bool,
    ) -> Result<(), Cause> {
        self.selected_daily_context(admission, cancel, closed)?;
        if self.sequence != cursor || admission.actor().activity()? != activity {
            eprintln!("装备前置校验位置 {}",line!()); return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
    fn selected_daily_publish(
        &mut self,
        admission: &ServerSelectedDailyAdmission,
        evidence: Value,
        consumed: bool,
        daily_read:&Packet,
        outcome:crate::daily_complete::StepDisposition,
        terminal:Option<crate::economic::equipment_daily_selected::SelectedPermit>,
        cancel: &CancellationToken,
        closed: bool,
    ) -> Result<PublishedDaily, Error> {
        let mut daily=if admission.daily_v8().is_some(){
            let at=self.native_clock.as_ref().and_then(|clock|clock.server_time()).ok_or_else(||Error::before(Cause::ScopeChanged))?;
            daily_complete::DailyEquipmentFacts::capture(admission,daily_read,outcome,terminal,at).map_err(|_|Error::after(Cause::ScopeChanged,if consumed{Effect::Mutation}else{Effect::ReadOnly}))?
        }else{None};
        let checked=self.selected_daily_context(admission,cancel,closed);
        let clock=match checked{
            Ok((_,clock))=>clock,
            Err(cause)=>{
                if let Some(facts)=&mut daily{if facts.confirmed_prefix()==1{
                    facts.preserve_known_failure();
                    // This is the retained original clock for RESULT custody;
                    // the DAILY receiver consumes the private fact and cannot
                    // use this branch to renew a sender or run another action.
                    admission.initial().clone()
                }else{return Err(Error::after(cause,if consumed{Effect::Mutation}else{Effect::ReadOnly}));}}
                else{return Err(Error::after(cause,if consumed{Effect::Mutation}else{Effect::ReadOnly}));}
            },
        };
        Ok(PublishedDaily {
            evidence,
            clock,
            origin: admission.actor().clone(),
            activity: admission.actor().activity().map_err(Error::before)?,
            consumed,daily,
        })
    }
    pub(super) async fn run_selected_equipment_daily_native(
        &mut self,
        admission: ServerSelectedDailyAdmission,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<PublishedDaily, Error>>,
    ) -> Result<PublishedDaily, Error> {
        self.selected_daily_context(&admission, cancel, reply.is_closed())
            .inspect_err(|err|eprintln!("装备准备 {} {err:?}",line!())).map_err(Error::before)?;
        if !admission.options().dry_run() {
            admission
                .journal()
                .map_err(|_| Error::before(Cause::ScopeChanged))?
                .check_equipment_admission_on(admission.daily_v8().map(|_| admission.day()))
                .map_err(|err| {eprintln!("装备登记前 {} {err:?}",line!());Error::before(Cause::ScopeChanged)})?;
            self.selected_daily_context(&admission, cancel, reply.is_closed())
                .inspect_err(|err|eprintln!("装备准备 {} {err:?}",line!())).map_err(Error::before)?;
        }
        let start_cursor = self.sequence;
        let role_frame = Frame::capture(
            &self.codec,
            self.latest_role
                .as_ref()
                .ok_or_else(|| Error::before(Cause::ScopeChanged))?,
        )
        .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let mut reads = Vec::new();
        let daily = self
            .selected_daily_read(
                10400,
                None,
                None,
                &admission,
                cancel,
                reply.is_closed(),
                &mut reads,
            )
            .await?;
        let dry_run = admission.options().dry_run();
        let objective = native::Objective::from_data(
            daily
                .data
                .as_ref()
                .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?,
        )
        .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        if objective.already_ready() && !dry_run {
            return self.selected_daily_publish(
                &admission,
                json!({
                    "dailyReady":true,"confirmedCompositions":0,"confirmedItems":0,
                }),
                false,&daily,crate::daily_complete::StepDisposition::AlreadySatisfied,None,
                cancel,
                reply.is_closed(),
            );
        }
        if !objective.pending() && !objective.already_ready() {
            return Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly));
        }
        let wallet = self
            .selected_daily_read(
                10300,
                None,
                None,
                &admission,
                cancel,
                reply.is_closed(),
                &mut reads,
            )
            .await?;
        let clock = self
            .selected_daily_read(
                1199,
                None,
                None,
                &admission,
                cancel,
                reply.is_closed(),
                &mut reads,
            )
            .await?;
        let available = wallet
            .data
            .as_ref()
            .and_then(|data| data["coin"].as_u64())
            .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        if available < u64::from(native::COIN) {
            return self.selected_daily_publish(
                &admission,
                json!({
                    "coinUnavailable":true,"confirmedCompositions":0,"confirmedItems":0,
                }),
                false,&daily,crate::daily_complete::StepDisposition::Deferred,None,
                cancel,
                reply.is_closed(),
            );
        }
        let inventory = self
            .selected_equipment_inventory(&admission, cancel, reply.is_closed())
            .await.inspect_err(|e|eprintln!("装备材料检查 {e:?}"))?;
        let rules = native::Rules::bundled().map_err(|_| Error::before(Cause::InvalidPacket))?;
        let mut selected = None;
        for root in admission.options().roots() {
            if !inventory
                .has_material(&self.codec, *root)
                .map_err(|_| Error::before(Cause::InvalidPacket))?
            {
                continue;
            }
            let preview = self
                .selected_daily_read(
                    11079,
                    Some(*root),
                    None,
                    &admission,
                    cancel,
                    reply.is_closed(),
                    &mut reads,
                )
                .await?;
            if rules
                .preview(
                    *root,
                    preview
                        .data
                        .as_ref()
                        .ok_or_else(|| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?,
                )
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?
            {
                selected = Some(*root);
                break;
            }
        }
        if selected.is_none() || dry_run {
            return self.selected_daily_publish(
                &admission,
                json!({
                    "readOnly":true,"selectedRoot":selected,"confirmedCompositions":0,
                    "confirmedItems":0,"anotherAttemptAuthorized":false,
                }),
                false,&daily,if dry_run{crate::daily_complete::StepDisposition::Preview}else{crate::daily_complete::StepDisposition::Deferred},None,
                cancel,
                reply.is_closed(),
            );
        }
        self.selected_daily_context(&admission, cancel, reply.is_closed())
            .inspect_err(|err|eprintln!("装备准备 {} {err:?}",line!())).map_err(Error::before)?;
        if self.cache.iter().any(|packet| packet.command == 11080) {
            eprintln!("装备读取位置 {}",line!()); return Err(Error::before(Cause::ScopeChanged));
        }
        let stored = StoredQuote {
            role: admission.role().clone(),
            day: admission.day(),
            started: admission.started(),
            time: clock
                .data
                .as_ref()
                .and_then(|data| data["time"].as_i64())
                .ok_or_else(|| Error::before(Cause::InvalidPacket))?,
            revision: admission.options().revision().into(),
            settings: admission.revision().map(str::to_owned),
            source: admission.source().map(str::to_owned),
            options: admission.options().raw().cloned(),
            complete_daily_v8:admission.daily_v8().map(|step|->Result<Value,Error>{Ok(json!({"schema":1,"task":"equipmake","mode":"DAILY_V8","original":step.original_parameters().map_err(|_|Error::before(Cause::ScopeChanged))?,"effective":step.parameters().map_err(|_|Error::before(Cause::ScopeChanged))?}))}).transpose()?,
            root: selected.ok_or_else(|| Error::before(Cause::ScopeChanged))?,
            start_cursor,
            before_cursor: self.sequence,
            inventory_v8: Some(inventory),
            role_frame,
            frames: self
                .selected_daily_frames(start_cursor)
                .map_err(Error::before)?,
            reads,
        };
        stored
            .validate(&self.codec)
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let original = Arc::new(SelectedPlan {
            stored,
            admission: admission.clone(),
            origin: admission.actor().clone(),
            before: self.coins.snapshot(),
            activity: admission.actor().activity().map_err(Error::before)?,
        });
        let journal = admission
            .journal()
            .map_err(|_| Error::before(Cause::ScopeChanged))?
            .clone();
        let mut refusal = None;
        let mut permit = journal
            .reserve_selected_equipment(Arc::clone(&original), || {
                self.selected_daily_prefix(&original, cancel, reply.is_closed())
                    .map(|_| ())
                    .map_err(|cause| {
                        refusal = Some(cause);
                        crate::economic::Error::Changed
                    })
            })
            .map_err(|err| {
                eprintln!("装备合成登记失败：{err:?}，前置检查：{refusal:?}");
                Error::before(refusal.unwrap_or(Cause::ScopeChanged))
            })?;
        let handoff = permit
            .handoff(|| {
                self.selected_daily_prefix(&original, cancel, reply.is_closed())
                    .map(|_| ())
                    .map_err(|cause| {
                        refusal = Some(cause);
                        crate::economic::Error::Changed
                    })
            })
            .map_err(|err| {
                eprintln!("装备合成交接失败：{err:?}，前置检查：{refusal:?}");
                Error::before(refusal.unwrap_or(Cause::ScopeChanged))
            })?;
        if !Arc::ptr_eq(handoff.original(), &original) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let native = self
            .selected_daily_prefix(&original, cancel, reply.is_closed())
            .map_err(Error::before)?;
        let daily_account=if admission.daily_v8().is_some(){native.account_send_permit().map_err(Error::before)?}else{None};
        let wire_cursor = self.sequence;
        native
            .record_wire_assets(wire_cursor, self.latest_assets.as_ref())
            .map_err(Error::before)?;
        let body = self
            .codec
            .encode(11080, &json!({"base_id":original.stored.root,"num":1}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        let spec = RequestSpec {
            command: 11080,
            expected: 11080,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Encoding);
        let stop = self.stop.clone();
        let response = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(),Effect::Mutation)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled,Effect::Mutation)),
            result=tokio::time::timeout(spec.timeout,self.perform_with_account_permit(11080,&body,11080,None,daily_account))=>{
                match result {
                    Ok(Ok(packet))=>Ok(packet),
                    Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::Mutation)),
                    Err(_)=>Err(TerminalFailure::timeout(Effect::Mutation)),
                }
            }
        };
        let ack = match self.terminal_result(ClosePhase::GuardedRequest, spec, response) {
            Ok(ack) => ack,
            Err(error) => {
                let _ = permit.record_unknown(
                    json!({"stage":"mutation","cause":format!("{:?}",error.cause)}),
                );
                return Err(error);
            }
        };
        #[cfg(test)]
        journal.selected_equipment_checkpoint(
            crate::economic::equipment_daily_selected::testing::Point::Ack,
        );
        let inventory = match self
            .selected_equipment_inventory(&admission, cancel, reply.is_closed())
            .await
        {
            Ok(window) => window,
            Err(error) => {
                let _ = permit.record_unknown(
                    json!({"stage":"inventory-postread","cause":format!("{:?}",error.cause)}),
                );
                return Err(Error::after(error.cause, Effect::Mutation));
            }
        };
        let mut post_reads = Vec::new();
        for command in [10400, 10300, 1199] {
            if let Err(error) = self
                .selected_daily_read(
                    command,
                    None,
                    Some(wire_cursor),
                    &admission,
                    cancel,
                    reply.is_closed(),
                    &mut post_reads,
                )
                .await
            {
                let _=permit.record_unknown(json!({"stage":"postread","command":command,
                    "cause":format!("{:?}",error.cause),"nativeOutcome":format!("{:?}",error.outcome)}));
                return Err(Error::after(error.cause, Effect::Mutation));
            }
        }
        self.selected_daily_context(&admission, cancel, reply.is_closed())
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let terminal = StoredTerminal {
            wire_cursor,
            inventory_v8: Some(inventory),
            after_cursor: self.sequence,
            ack: Frame::capture(&self.codec, &ack)
                .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?,
            events: self
                .selected_daily_frames(original.stored.before_cursor)
                .map_err(|cause| Error::after(cause, Effect::Mutation))?,
            reads: post_reads,
        };
        let proof = (|| {
            crate::economic_resources::observe_exact_coin_decrease(
                &original.before,
                &self.coins.snapshot(),
                wire_cursor,
                ack.sequence,
                native::COIN,
            )
            .map_err(|_| native::Error::Cost)?;
            let evidence = terminal.validate(&original.stored)?;
            Ok::<_, native::Error>(SelectedProof {
                original: Arc::clone(&original),
                stored: terminal,
                evidence,
            })
        })();
        let proof = match proof {
            Ok(proof) => proof,
            Err(error) => {
                let _ = permit.record_unknown(json!({"stage":"proof","error":error.to_string()}));
                return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
            }
        };
        let after_cursor = self.sequence;
        let activity = admission
            .actor()
            .activity()
            .map_err(|cause| Error::after(cause, Effect::Mutation))?;
        let confirmed = permit
            .confirm(proof, || {
                self.selected_daily_exact(
                    &admission,
                    after_cursor,
                    activity,
                    cancel,
                    reply.is_closed(),
                )
                .map_err(|cause| {
                    refusal = Some(cause);
                    crate::economic::Error::Changed
                })
            })
            .map_err(|_| Error::after(refusal.unwrap_or(Cause::ScopeChanged), Effect::Mutation));
        let evidence=match confirmed{Ok(evidence)=>evidence,Err(error)=>{
            if let Some(step)=admission.daily_v8(){
                if let Ok(evidence)=permit.confirmed_daily_evidence(step){return self.selected_daily_publish(&admission,evidence,true,&daily,crate::daily_complete::StepDisposition::ReadFailed,Some(permit),cancel,reply.is_closed());}
            }return Err(error);
        }};
        #[cfg(test)]
        journal.selected_equipment_checkpoint(
            crate::economic::equipment_daily_selected::testing::Point::Publication,
        );
        self.selected_daily_publish(&admission, evidence, true,&daily,crate::daily_complete::StepDisposition::Confirmed,Some(permit), cancel, reply.is_closed())
    }
}

#[cfg(test)]
#[path = "equipment_daily_selected_actor_tests.rs"]
pub(crate) mod tests;

#[path="equipment_daily_v8.rs"]
pub(crate) mod daily_complete;
#[path="equipment_inventory_actor_v8.rs"]
mod inventory_v8;
