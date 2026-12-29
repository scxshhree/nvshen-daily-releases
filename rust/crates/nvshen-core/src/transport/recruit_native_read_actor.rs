//! One queued read operation on the existing Actor and existing socket.
use super::*;

fn read_error(cause: Cause) -> Error {
    Error::after(cause, Effect::ReadOnly)
}

pub(super) fn read_expiry_at(admission: &ReadAdmission, at: Instant) -> Cause {
    match admission.deadline() {
        Ok(deadline) if at < deadline => Cause::Timeout,
        _ => Cause::ScopeChanged,
    }
}

impl Actor {
    pub(in crate::transport) fn recruit_before_send(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<(), Failure> {
        if let Some(pending) = &self.recruit_reads.pending {
            let clock_only = pending.read == Read::Clock;
            let admission = self
                .recruit_reads
                .collection
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .admission
                .clone();
            let call = self
                .recruit_reads
                .collection
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .call
                .clone();
            call.check().map_err(Failure::from)?;
            //This final ready-input drain is at the original Actor signature/write entry.
            self.recruit_boundary(&admission, &call.cancel, false, clock_only, true)
                .map_err(Failure::from)?;
            #[cfg(all(test, windows))]
            if let Some(hook) = SEND_LIFE_HOOK.with(|slot| slot.borrow_mut().take()) {
                hook();
            }
            call.check().map_err(Failure::from)?;
        }
        self.recruit_reads.before_send(command, body)
    }

    pub(in crate::transport) async fn recruit_read_message(
        &mut self,
        message: ReadMessage,
    ) -> bool {
        let ReadMessage {
            admission,
            cancel,
            mut reply,
            call,
        } = message;
        let serial = self.recruit_reads.serial;
        // Let the login roster push finish before opening either protection
        // pass. A change inside either pass still invalidates the whole read.
        if admission.daily() && serial==0 && crate::spending::is_full_approval_active() {
            if let (Some(clock),Ok(deadline))=(self.native_clock.as_ref(),admission.deadline()) {
                if let Err(cause)=self.wait_daily_clock(clock.original_sampled_at(),deadline,&cancel).await {
                    let _=reply.send(Err(Error::before(cause)));
                    return false;
                }
            }
        }
        let result = self
            .recruit_before(admission, &cancel, &mut reply, call)
            .await
            .map_err(|error| {
                 if error.outcome == Outcome::NotSent && serial != self.recruit_reads.serial {
                    read_error(error.cause)
                } else {
                    error
                }
            });
        if let Err(error) = &result {
            if let Some(collection) = &mut self.recruit_reads.collection {
                collection.failure.get_or_insert(error.cause);
            }
        }
        let fatal = matches!(&result,Err(error) if error.outcome!=Outcome::NotSent
            || matches!(error.cause,Cause::Disconnected|Cause::InvalidPacket));
        if fatal && self.diagnostic.get().is_none() {
            if let Err(error) = &result {
                let _: Result<(), Error> = self.terminal_result(
                    ClosePhase::Request,
                    Read::Clock.spec(),
                    Err(TerminalFailure::after(error.cause.into(), Effect::ReadOnly)),
                );
            }
        }
        let _ = reply.send(result);
        fatal
    }

    pub(in crate::transport) fn recruit_check(
        &self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        closed: bool,
        clock_only: bool,
        begun: bool,
    ) -> Result<Option<(StonedunResultGuard, NativeTime)>, Cause> {
        self.recruit_check_prefix(admission,cancel,closed,begun)?;
        let observed=self.recruit_check_buffered(admission,cancel,closed,clock_only,begun);
        admission.recheck().map_err(|_|Cause::ScopeChanged)?;
        let observed=observed?;
        self.recruit_check_prefix(admission,cancel,closed,begun)?;
        Ok(observed)
    }
    fn recruit_check_prefix(
        &self,admission:&ReadAdmission,cancel:&CancellationToken,closed:bool,begun:bool,
    )->Result<(),Cause> {
        if cancel.is_cancelled()
            || admission.cancellation().is_cancelled()
            || closed
            || self.stop.is_cancelled()
        {
            return Err(Cause::Cancelled);
        }
        if self.session_nonce != admission.nonce()
            || self.recruit_reads.origin.nonce != self.session_nonce
            || !Arc::ptr_eq(&self.recruit_reads.origin.diagnostic, &self.diagnostic)
            || self.recruit_reads.cursor != self.sequence
        {
            return Err(Cause::ScopeChanged);
        }
        if begun {
            self.recruit_reads.check_owner(admission)?;
        }
        Ok(())
    }
    fn recruit_check_buffered(
        &self,admission:&ReadAdmission,cancel:&CancellationToken,closed:bool,
        clock_only:bool,begun:bool,
    )->Result<Option<(StonedunResultGuard,NativeTime)>,Cause> {
        self.recruit_check_prefix(admission,cancel,closed,begun)?;
        let clock = if clock_only {
            admission.clock_precheck_buffered(&self.codec, self.session_nonce, self.latest_role.as_ref())?;
            None
        } else {
            Some(admission.check_buffered_actor(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
            )?)
        };
        admission.check_buffered_live().map_err(|_| Cause::ScopeChanged)?;
        if cancel.is_cancelled() || closed || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        Ok(clock)
    }
    pub(in crate::transport) fn recruit_boundary(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        closed: bool,
        clock_only: bool,
        begun: bool,
    ) -> Result<Option<(StonedunResultGuard, NativeTime)>, Cause> {
        self.recruit_check_prefix(admission,cancel,closed,begun)?;
        let observed=(|| {
            self.recruit_check_buffered(admission, cancel, closed, clock_only, begun)?;
            self.drain_scope_input().map_err(|failure| failure.cause)?;
            if !self.buffer.is_empty() {
                return Err(Cause::ScopeChanged);
            }
            self.recruit_check_buffered(admission, cancel, closed, clock_only, begun)
        })();
        admission.recheck().map_err(|_|Cause::ScopeChanged)?;
        let observed=observed?;
        self.recruit_check_prefix(admission,cancel,closed,begun)?;
        Ok(observed)
    }

    pub(in crate::transport) fn recruit_bag_prepare(
        &mut self,
        admission: &ReadAdmission,
    ) -> Result<(), Failure> {
        self.recruit_reads
            .prepare(&self.codec, admission, Read::Bag, self.sequence)
            .map_err(Failure::from)
    }
    pub(in crate::transport) fn recruit_bag_finish(
        &mut self,
        admission: &ReadAdmission,
    ) -> Result<(), Failure> {
        self.recruit_reads
            .finish(admission, Instant::now())
            .map(|_| ())
            .map_err(Failure::from)
    }

    async fn recruit_send_read(
        &mut self,
        admission: &ReadAdmission,
        read: Read,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<RecruitBefore, Error>>,
    ) -> Result<Instant, Error> {
        self.recruit_boundary(
            admission,
            cancel,
            reply.is_closed(),
            read == Read::Clock,
            true,
        )
        .map_err(Error::before)?;
        self.recruit_reads
            .prepare(&self.codec, admission, read.clone(), self.sequence)
            .map_err(Error::before)?;
        let body = self
            .recruit_reads
            .pending
            .as_ref()
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?
            .body
            .clone();
        let deadline = admission.deadline().map_err(Error::before)?;
        let end = (Instant::now() + read.spec().timeout).min(deadline);
        let original_cancel = admission.cancellation().clone();
        let stop = self.stop.clone();
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        // In ticket-only DAILY the login role and its tracked balances may be reused.
        // Neither supplies roster, ticket, binding or deletion evidence.
        let ticket_daily = admission.daily() && admission.options().normalized_values()["allow_gold"]==false;
        let assets = if read == Read::Initial && self.recruit_reads.collection.as_ref().is_some_and(|c| {
            (ticket_daily || (self.recruit_cleanup.is_none() && !c.call.cleanup_mutated.load(Ordering::SeqCst)))
                && c.sends.last().is_some_and(|s| s.read == Read::Clock)
        }) {
            crate::transport::AssetRead::SessionPair
        } else { crate::transport::AssetRead::Server };
        let result = tokio::select! {biased;
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            _=original_cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=reply.closed()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
    
            result=tokio::time::timeout_at(end,Box::pin(self.send_inner(
                read.command(), &body, assets
            )))=>match result {
                Ok(Ok(()))=>Ok(()),Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::after(read_expiry_at(admission,Instant::now()).into(),Effect::ReadOnly)),
            },
        };
        self.terminal_result(ClosePhase::Request, read.spec(), result)?;
        self.recruit_check(
            admission,
            cancel,
            reply.is_closed(),
            read == Read::Clock,
            true,
        )
        .map_err(read_error)?;
        // Shared original bounds can tighten during synchronous send checks.
        Ok(end.min(admission.deadline().map_err(read_error)?))
    }

    pub(super) async fn recruit_receive(
        &mut self,
        admission: &ReadAdmission,
        read: &Read,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<RecruitBefore, Error>>,
        end: Instant,
    ) -> Result<Packet, Error> {
        self.recruit_check(
            admission,
            cancel,
            reply.is_closed(),
            *read == Read::Clock,
            true,
        )
        .map_err(read_error)?;
        let original_cancel = admission.cancellation().clone();
        let stop = self.stop.clone();
        let input = self.recruit_reads.origin.input.clone();
        let deadline = admission.deadline().map_err(read_error)?;
        let end = end.min(deadline);
        let mut receive_buffer = vec![0_u8; 256 * 1024];
        let result = tokio::select! {biased;
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            _=original_cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=reply.closed()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout_at(end,self.read_actor_observed_with_buffer(&input,&mut receive_buffer))=>match result {
                Ok(Ok(packet))=>Ok(packet),Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::after(read_expiry_at(admission,Instant::now()).into(),Effect::ReadOnly)),
            },
        };
        let packet = self.terminal_result(ClosePhase::Request, read.spec(), result)?;
        self.remember(packet.clone())
            .map_err(|failure| read_error(failure.cause))?;
        self.recruit_check(
            admission,
            cancel,
            reply.is_closed(),
            *read == Read::Clock && packet.command != 1199,
            true,
        )
        .map_err(read_error)?;
        // Decode only bytes already read by the same socket await. No source result
        // survives a later await; the full custody/clock check brackets this batch.
        for _ in 1..MAX_FRAMES {
            if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
                return Err(read_error(Cause::Cancelled));
            }
            admission
                .check_buffered_live()
                .map_err(|_| read_error(Cause::ScopeChanged))?;
            self.recruit_reads
                .check_owner(admission)
                .map_err(read_error)?;
            if Instant::now() >= end {
                return Err(read_error(read_expiry_at(admission, Instant::now())));
            }
            let buffered =
                match take_buffered_packet(&mut self.buffer, &self.codec, &mut self.sequence) {
                    Ok(packet) => packet,
                    Err(failure) => {
                        return self.terminal_result(
                            ClosePhase::Request,
                            read.spec(),
                            Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                        )
                    }
                };
            let Some(buffered) = buffered else {
                break;
            };
            self.remember(buffered)
                .map_err(|failure| read_error(failure.cause))?;
            self.recruit_reads
                .check_owner(admission)
                .map_err(read_error)?;
            let awaiting_clock = *read == Read::Clock
                && !self
                    .recruit_reads
                    .collection
                    .as_ref()
                    .and_then(|collection| collection.active.as_ref())
                    .is_some_and(|active| {
                        active.replies.iter().any(|packet| packet.command == 1199)
                    });
            if awaiting_clock {
                admission
                    .clock_precheck_buffered(
                        &self.codec,
                        self.session_nonce,
                        self.latest_role.as_ref(),
                    )
                    .map_err(read_error)?;
            } else {
                admission
                    .check_buffered_actor(
                        &self.codec,
                        self.session_nonce,
                        self.latest_role.as_ref(),
                        self.native_clock.as_ref(),
                        self.activity_epoch.load(Ordering::SeqCst),
                    )
                    .map_err(read_error)?;
            }
            if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
                return Err(read_error(Cause::Cancelled));
            }
        }
        let awaiting_clock = *read == Read::Clock
            && !self
                .recruit_reads
                .collection
                .as_ref()
                .and_then(|collection| collection.active.as_ref())
                .is_some_and(|active| active.replies.iter().any(|packet| packet.command == 1199));
        self.recruit_check(admission, cancel, reply.is_closed(), awaiting_clock, true)
            .map_err(read_error)?;
        Ok(packet)
    }

    // A complete fixed startup value is raw acquisition only. The original
    // full two-pass domain barriers below still precede every returned Before.
    pub(super) async fn recruit_startup_part(&mut self,admission:&ReadAdmission,read:Read,cancel:&CancellationToken,
        reply:&mut oneshot::Sender<Result<RecruitBefore,Error>>)->Result<Query,Error> {
        if !read.startup_part() {return Err(Error::before(Cause::InvalidPacket));}
        let end=self.recruit_send_read(admission,read.clone(),cancel,reply).await?;
        loop {
            if Instant::now()>=end.min(admission.deadline().map_err(read_error)?) {
                return Err(read_error(read_expiry_at(admission,Instant::now())));
            }
            let count=self.recruit_reads.active(admission).map_err(read_error)?.replies.len();
            if count>read.expected() {return Err(read_error(Cause::InvalidPacket));}
            if count==read.expected() {
                // Keep the same final ready-input drain and full original
                // source/role/day/clock/lifetime boundary as quiet completion.
                // This is also the original prospective receive precheck which
                // the quiet select would poll before awaiting more input.
                self.recruit_check(admission,cancel,reply.is_closed(),false,true).map_err(read_error)?;
                self.recruit_boundary(admission,cancel,reply.is_closed(),false,true).map_err(read_error)?;
                if Instant::now()>=end.min(admission.deadline().map_err(read_error)?) {
                    return Err(read_error(read_expiry_at(admission,Instant::now())));
                }
                return self.recruit_reads.finish_startup_part(admission,Instant::now()).map_err(read_error);
            }
            self.recruit_receive(admission,&read,cancel,reply,end).await?;
        }
    }

    async fn recruit_fixed_read(
        &mut self,
        admission: &ReadAdmission,
        read: Read,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<RecruitBefore, Error>>,
    ) -> Result<Query, Error> {
        let end = self.recruit_send_read(admission, read.clone(), cancel, reply).await?;
        let mut quiet = None;
        loop {
            if Instant::now() >= end {
                return Err(read_error(read_expiry_at(admission, Instant::now())));
            }
            let count = self
                .recruit_reads
                .active(admission)
                .map_err(read_error)?
                .replies
                .len();
            if count > read.expected() {
                return Err(read_error(Cause::InvalidPacket));
            }
            if count == read.expected() {
                let last = self
                    .recruit_reads
                    .collection
                    .as_ref()
                    .and_then(|c| c.frames.last())
                    .ok_or_else(|| read_error(Cause::ScopeChanged))?
                    .at;
                let due = *quiet.get_or_insert(last + QUIET);
                if Instant::now() >= due {
                    let previous = self.sequence;
                    self.recruit_boundary(admission, cancel, reply.is_closed(), false, true)
                        .map_err(read_error)?;
                    if previous != self.sequence {
                        quiet = None;
                        continue;
                    }
                    return self
                        .recruit_reads
                        .finish(admission, Instant::now())
                        .map_err(read_error);
                }
                tokio::select! {biased;
                    _=tokio::time::sleep_until(due)=>{},
                    result=self.recruit_receive(admission,&read,cancel,reply,end)=>{result?;quiet=None;},
                }
            } else {
                self.recruit_receive(admission, &read, cancel, reply, end)
                    .await?;
            }
            if Instant::now() >= end {
                return Err(read_error(read_expiry_at(admission, Instant::now())));
            }
        }
    }

    async fn recruit_base(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<RecruitBefore, Error>>,
    ) -> Result<(Query, Vec<u32>), Error> {
        let end = self
            .recruit_send_read(admission, Read::Base, cancel, reply)
            .await?;
        let mut quiet = None;
        loop {
            if Instant::now() >= end {
                return Err(read_error(read_expiry_at(admission, Instant::now())));
            }
            let active = self.recruit_reads.active(admission).map_err(read_error)?;
            if !active.replies.is_empty() {
                let last = self
                    .recruit_reads
                    .collection
                    .as_ref()
                    .and_then(|c| c.frames.last())
                    .ok_or_else(|| read_error(Cause::ScopeChanged))?
                    .at;
                let due = *quiet.get_or_insert(last + QUIET);
                if Instant::now() >= due {
                    let previous = self.sequence;
                    self.recruit_boundary(admission, cancel, reply.is_closed(), false, true)
                        .map_err(read_error)?;
                    if self.sequence != previous {
                        quiet = None;
                        continue;
                    }
                    let ids = self
                        .recruit_reads
                        .active(admission)
                        .map_err(read_error)?
                        .base
                        .as_ref()
                        .ok_or_else(|| read_error(Cause::ScopeChanged))?
                        .ids
                        .iter()
                        .copied()
                        .collect();
                    return Ok((
                        self.recruit_reads
                            .finish(admission, Instant::now())
                            .map_err(read_error)?,
                        ids,
                    ));
                }
                tokio::select! {biased;
                    _=tokio::time::sleep_until(due)=>{},
                    result=self.recruit_receive(admission,&Read::Base,cancel,reply,end)=>{result?;quiet=None;},
                }
            } else {
                self.recruit_receive(admission, &Read::Base, cancel, reply, end)
                    .await?;
            }
            if Instant::now() >= end {
                return Err(read_error(read_expiry_at(admission, Instant::now())));
            }
        }
    }

    async fn recruit_protection_pass(
        &mut self,
        admission: &ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<RecruitBefore, Error>>,
    ) -> Result<Pass, Error> {
        let identity = ActorIdentity::new(
            admission.role().rid,
            &admission.role().server_id,
            self.session_nonce,
            admission.revision().map_err(read_error)?,
        )
        .map_err(|_| read_error(Cause::ScopeChanged))?;
        let began = Instant::now();
        let original = self
            .recruit_reads
            .cursor(&identity, began)
            .map_err(read_error)?;
        let initial = self
            .recruit_fixed_read(admission, Read::Initial, cancel, reply)
            .await?;
        let world = self
            .recruit_fixed_read(admission, Read::World, cancel, reply)
            .await?;
        let role = initial
            .responses
            .iter()
            .find(|p| p.command == 10301)
            .ok_or_else(|| read_error(Cause::InvalidPacket))?;
        let selected = admission.role();
        let own = state::native(&self.codec, role).map_err(read_error)?;
        if own["rid"].as_u64() != Some(u64::from(selected.rid))
            || own["srv_id"].as_str() != Some(selected.server_id.as_str())
            || own["name"].as_str() != Some(selected.name.as_str())
        {
            return Err(read_error(Cause::ScopeChanged));
        }
        let personal = own
            .get("lev")
            .and_then(Value::as_u64)
            .ok_or_else(|| read_error(Cause::InvalidPacket))?;
        let world_level = state::native(&self.codec, &world.responses[0])
            .map_err(read_error)?
            .get("world_lev")
            .and_then(Value::as_u64)
            .ok_or_else(|| read_error(Cause::InvalidPacket))?;
        let mut windows = vec![self
            .recruit_reads
            .window(admission, &identity, Domain::Access, &initial, &world)
            .map_err(read_error)?];
        let (base, ids) = self.recruit_base(admission, cancel, reply).await?;
        let first_page=base.responses.first().ok_or_else(||read_error(Cause::InvalidPacket))?.sequence;
        for row in self.recruit_reads.frames(admission).map_err(read_error)?.iter()
            .filter(|r|r.packet.command==11007 && r.packet.sequence<first_page)
        {
            let value=state::native(&self.codec,&row.packet).map_err(read_error)?;
            let changes=value["ref_partners"].as_array().ok_or_else(||read_error(Cause::InvalidPacket))?;
            let mut seen=BTreeSet::new();
            for change in changes {
                let id=change["partner_id"].as_u64().and_then(|id|u32::try_from(id).ok())
                    .ok_or_else(||read_error(Cause::InvalidPacket))?;
                if id==0 || !seen.insert(id) || ids.binary_search(&id).is_err() {
                    return Err(read_error(Cause::ScopeChanged));
                }
            }
        }
        let mut last = base.clone();
        let mut details = Vec::new();
        for ids in ids.chunks(151) {
            let query = self
                .recruit_fixed_read(admission, Read::Detail(ids.to_vec()), cancel, reply)
                .await?;
            details.push(SolicitedDetail {
                request_floor: query.send.floor,
                through_sequence: query.through,
                body: query.send.body.clone(),
            });
            last = query;
        }
        windows.push(
            self.recruit_reads
                .window(admission, &identity, Domain::OwnedRoster, &base, &last)
                .map_err(read_error)?,
        );
        let mut domains = vec![(Domain::MainArenaTeam, Read::Main)];
        if personal >= 90 && world_level >= 90 {
            domains.extend([
                (Domain::EliteNormal, Read::EliteNormal),
                (Domain::EliteKing, Read::EliteKing),
            ]);
        }
        if personal >= 105 && world_level >= 110 {
            domains.extend([
                (Domain::CrossDefense, Read::Cross),
                (Domain::PeakDefense, Read::Peak),
            ]);
        }
        domains.extend([
            (Domain::Resonance, Read::Resonance),
            (Domain::Love, Read::Love),
        ]);
        let mut collection_ended = last.ended;
        for (domain, read) in domains {
            let clock_prefix = if domain == Domain::CrossDefense {
                Some(
                    self.recruit_fixed_read(admission, Read::Clock, cancel, reply)
                        .await?,
                )
            } else {
                None
            };
            let query = self
                .recruit_fixed_read(admission, read, cancel, reply)
                .await?;
            windows.push(
                self.recruit_reads
                    .window(
                        admission,
                        &identity,
                        domain,
                        clock_prefix.as_ref().unwrap_or(&query),
                        &query,
                    )
                    .map_err(read_error)?,
            );
            collection_ended = query.ended;
        }
        let ended = collection_ended;
        let current = self
            .recruit_reads
            .cursor(&identity, ended)
            .map_err(read_error)?;
        let contract =
            ProtectionContract::bundled().map_err(|_| read_error(Cause::InvalidPacket))?;
        let snapshot = ProtectionSnapshot::observe_native_roster(
            &self.codec,
            &contract,
            &original,
            &current,
            &windows,
            &details,
        )
        .map_err(|reason| {
            if let Some(collection) = &mut self.recruit_reads.collection {
                collection.protection_error = Some(reason.to_string());
            }
            read_error(Cause::InvalidPacket)
        })?;
        Ok(Pass {
            snapshot,
            windows,
            details,
            began,
            ended,
        })
    }

    fn recruit_stable_passes(first: &Pass, second: &Pass) -> Result<(), Cause> {
        if first.snapshot.capacity != second.snapshot.capacity
            || first.snapshot.buy_count != second.snapshot.buy_count
            || first.snapshot.contract_revision != second.snapshot.contract_revision
            || first.snapshot.owned.keys().ne(second.snapshot.owned.keys())
            || first.snapshot.reasons != second.snapshot.reasons
        {
            return Err(Cause::ScopeChanged);
        }
        // Compare original canonical native bodies by domain, ignoring only transport sequence.
        //This includes every11026 detail field, every raw basic field and all six-slot rows.
        let canonical = |pass: &Pass| -> BTreeMap<Domain, Vec<(u16, Value)>> {
            pass.windows
                .iter()
                .map(|window| {
                    (
                        window.domain,
                        window
                            .packets
                            .iter()
                            .filter(|packet| {
                                matches!(
                                    packet.command,
                                    10301
                                        | 10905
                                        | 11025
                                        | 11026
                                        | 11213
                                        | 24920
                                        | 25605
                                        | 27726
                                        | 26425
                                        | 10353
                                )
                            })
                            .map(|packet| {
                                (packet.command, packet.data.clone().unwrap_or(Value::Null))
                            })
                            .collect(),
                    )
                })
                .collect()
        };
        if canonical(first) != canonical(second) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    fn recruit_resources(
        &self,
        admission: &ReadAdmission,
        campaign: Packet,
        bag: Page,
    ) -> Result<Resources, Cause> {
        let frames = self.recruit_reads.frames(admission)?;
        let baseline = frames
            .iter()
            .find(|row| row.packet.command == 10302)
            .ok_or(Cause::ScopeChanged)?
            .packet
            .clone();
        let mut snapshot = crate::assets::Snapshot::full(
            baseline.sequence,
            Some(state::native(&self.codec, &baseline)?.clone()),
        );
        let mut updates = Vec::new();
        for row in frames
            .iter()
            .filter(|row| row.packet.sequence > baseline.sequence)
        {
            match row.packet.command {
                10302 => {
                    snapshot = crate::assets::Snapshot::full(
                        row.packet.sequence,
                        Some(state::native(&self.codec, &row.packet)?.clone()),
                    );
                    updates.push(row.packet.clone());
                }
                10305 => {
                    snapshot.apply(
                        row.packet.sequence,
                        Some(state::native(&self.codec, &row.packet)?),
                    );
                    updates.push(row.packet.clone());
                }
                _ => {}
            }
        }
        let wallet = snapshot.data.ok_or(Cause::InvalidPacket)?;
        if wallet
            .get("friend_point")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .is_none()
            || wallet.get("gold").and_then(Value::as_u64).is_none()
            || wallet.get("red_gold").and_then(Value::as_u64).is_none()
            || state::native(&self.codec, &campaign)?
                .get("max_dun_id")
                .and_then(Value::as_u64)
                .is_none()
        {
            return Err(Cause::InvalidPacket);
        }
        Ok(Resources {
            wallet,
            baseline,
            updates,
            bag,
            campaign,
        })
    }

    pub(super) async fn recruit_completed_daily(&mut self,admission:&ReadAdmission,cancel:&CancellationToken,
        reply:&mut oneshot::Sender<Result<RecruitBefore,Error>>,call:CallLife)
        ->Result<Option<(DailyRecruitObservation,i64)>,Error> {
        self.recruit_boundary(admission,cancel,reply.is_closed(),true,false).map_err(Error::before)?;
        let floor=self.sequence;
        self.recruit_reads.begin(admission,floor,call).map_err(Error::before)?;
        let clock=self.recruit_fixed_read(admission,Read::Clock,cancel,reply).await?;
        let at=state::native(&self.codec,&clock.responses[0]).map_err(read_error)?
            .get("time").and_then(Value::as_u64).and_then(|t|u32::try_from(t).ok())
            .ok_or_else(||read_error(Cause::InvalidPacket))?;
        let query=self.recruit_startup_part(admission,Read::Daily,cancel,reply).await?;
        let boundary=ReadBoundary::from_actor_read(self.session_nonce,floor,self.sequence,at)
            .map_err(|_|read_error(Cause::InvalidPacket))?;
        let daily=DailyRecruitObservation::from_native_read(&self.codec,&query.responses[0],boundary)
            .map_err(|_|read_error(Cause::InvalidPacket))?;
        self.recruit_boundary(admission,cancel,reply.is_closed(),false,true).map_err(read_error)?;
        if crate::spending::server_day(i64::from(at)).ok()!=Some(admission.day().map_err(read_error)?)
            || query.through!=self.sequence {return Err(read_error(Cause::ScopeChanged));}
        Ok(daily.completed180().then_some((daily,i64::from(at))))
    }

    #[inline(never)]
    pub(super) fn recruit_before<'a>(
        &'a mut self,admission:ReadAdmission,cancel:&'a CancellationToken,
        reply:&'a mut oneshot::Sender<Result<RecruitBefore,Error>>,call:CallLife,
    )->std::pin::Pin<Box<dyn std::future::Future<Output=Result<RecruitBefore,Error>>+Send+'a>> {
        Box::pin(self.recruit_before_inner251(admission,cancel,reply,call))
    }

    async fn recruit_before_inner251(
        &mut self,
        admission: ReadAdmission,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<RecruitBefore, Error>>,
        call: CallLife,
    ) -> Result<RecruitBefore, Error> {
        self.recruit_boundary(&admission, cancel, reply.is_closed(), true, false)
            .map_err(Error::before)?;
        self.recruit_reads
            .begin(&admission, self.sequence, call)
            .map_err(Error::before)?;
        self.recruit_fixed_read(&admission, Read::Clock, cancel, reply)
            .await?;
        self.recruit_fixed_read(&admission, Read::Initial, cancel, reply)
            .await?;
        self.recruit_startup_part(&admission, Read::World, cancel, reply)
            .await?;
        let campaign = self
            .recruit_startup_part(&admission, Read::Campaign, cancel, reply)
            .await?
            .responses[0]
            .clone();
        let pools = self
            .recruit_startup_part(&admission, Read::Pools, cancel, reply)
            .await?;
        // 23204 is an unsolicited pool update. 23200 already supplies all
        // groups; collect any updates in the same window without polling them.
        let daily = if admission.daily() {
            Some(
                self.recruit_startup_part(&admission, Read::Daily, cancel, reply)
                    .await?,
            )
        } else {
            None
        };
        //This delegates to the existing ordinary collector after the narrow recruit-hook patch.
        let bag = self.collect_recruit_bag(&admission, cancel, reply).await?;
        self.recruit_fixed_read(&admission, Read::Clock, cancel, reply)
            .await?;
        let first = self
            .recruit_protection_pass(&admission, cancel, reply)
            .await?;
        self.recruit_fixed_read(&admission, Read::Clock, cancel, reply)
            .await?;
        let second = self
            .recruit_protection_pass(&admission, cancel, reply)
            .await?;
        Self::recruit_stable_passes(&first, &second).map_err(read_error)?;
        let final_clock = self
            .recruit_fixed_read(&admission, Read::Clock, cancel, reply)
            .await?;
        let (guard, clock) = self
            .recruit_boundary(&admission, cancel, reply.is_closed(), false, true)
            .map_err(read_error)?
            .ok_or_else(|| read_error(Cause::ScopeChanged))?;
        let server_now = state::native(&self.codec, &final_clock.responses[0])
            .map_err(read_error)?
            .get("time")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| read_error(Cause::InvalidPacket))?;
        if crate::spending::server_day(i64::from(server_now)).ok()
            != Some(admission.day().map_err(read_error)?)
            || [first.ended, second.ended]
                .iter()
                .any(|at| collected_age(*at, Instant::now()).is_err())
        {
            return Err(read_error(Cause::ScopeChanged));
        }
        let collection = self
            .recruit_reads
            .collection
            .as_ref()
            .ok_or_else(|| read_error(Cause::ScopeChanged))?;
        let boundary = ReadBoundary::from_actor_read(
            self.session_nonce,
            collection.first,
            self.sequence,
            server_now,
        )
        .map_err(|_| read_error(Cause::InvalidPacket))?;
        let frames = self.recruit_reads.frames(&admission).map_err(read_error)?;
        let overlays = frames
            .iter()
            .filter(|row| {
                row.packet.sequence > pools.responses[0].sequence
                    && matches!(row.packet.command, 23202 | 23204)
            })
            .map(|row| row.packet.clone())
            .collect::<Vec<_>>();
        let pools = RecruitObservation::from_native_read(
            &self.codec,
            &pools.responses[0],
            &overlays,
            boundary,
        )
        .map_err(|_| read_error(Cause::InvalidPacket))?;
        let daily = daily
            .map(|query| {
                DailyRecruitObservation::from_native_read(
                    &self.codec,
                    &query.responses[0],
                    boundary,
                )
            })
            .transpose()
            .map_err(|_| read_error(Cause::InvalidPacket))?;
        let resources = self
            .recruit_resources(&admission, campaign, bag)
            .map_err(read_error)?;
        let before = RecruitBefore(Arc::new(Observation {
            admission: admission.clone(),
            origin: self.recruit_reads.origin.clone(),
            owner: collection.owner.clone(),
            frames: frames.to_vec().into(),
            sends: collection.sends.clone(),
            pools,
            daily,
            resources,
            passes: [first, second],
            version: self.recruit_reads.origin.version.load(Ordering::SeqCst),
            input: self.recruit_reads.origin.input.load(Ordering::SeqCst),
            cursor: self.sequence,
            cancel: cancel.clone(),
            guard,
            clock,
        }));
        #[cfg(all(test, windows))]
        if let Some(hook) = PUBLICATION_HOOK.with(|slot| slot.borrow_mut().take()) {
            hook();
        }
        //The Actor checks again after parsing/publication work, without renewing either pass age.
        self.recruit_boundary(&admission, cancel, reply.is_closed(), false, true)
            .map_err(read_error)?;
        if before.0.version != self.recruit_reads.origin.version.load(Ordering::SeqCst)
            || before.0.input != self.recruit_reads.origin.input.load(Ordering::SeqCst)
            || before
                .0
                .passes
                .iter()
                .any(|pass| collected_age(pass.ended, Instant::now()).is_err())
        {
            return Err(read_error(Cause::ScopeChanged));
        }
        admission
            .recheck()
            .map_err(|_| read_error(Cause::ScopeChanged))?;
        Ok(before)
    }
}
