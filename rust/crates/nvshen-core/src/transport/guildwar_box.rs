//! Closed box operations on the original actor. No caller command/effect/body.
use super::*;
use crate::{
    economic_callers::guildwar_box::GuildBoxAdmission,
    free_rewards::guildwar_box::native::{self, Observation, State, Target},
    receipts::guildwar_box::GuildBoxPermit,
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
type FinalExpiryBoundary = Box<dyn FnOnce(&mut Actor, &Target) -> Result<(), Error>>;
#[cfg(test)]
std::thread_local! {
    static FINAL_EXPIRY_BOUNDARY:std::cell::RefCell<Option<FinalExpiryBoundary>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
fn set_final_expiry_boundary(boundary: Option<FinalExpiryBoundary>) {
    FINAL_EXPIRY_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
}

enum Operation {
    Read(Option<Box<Target>>),
    Claim(Box<GuildBoxPermit>),
}
pub(super) struct GuildBoxMessage {
    admission: GuildBoxAdmission,
    operation: Operation,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<Answer, Error>>,
}
impl GuildBoxMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

pub(crate) enum Answer {
    Read(Box<Observation>),
    Claim {
        permit: Box<GuildBoxPermit>,
        result: Result<Box<ClaimRead>, String>,
    },
}
pub(crate) struct ClaimRead {
    pub(crate) ack: Acknowledgment,
    pub(crate) after: Observation,
}
pub(crate) struct Acknowledgment {
    target: Target,
    sequence: u64,
}
impl Acknowledgment {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
}

impl Session {
    async fn guildwar_box_operation(
        &self,
        admission: GuildBoxAdmission,
        operation: Operation,
        cancel: &CancellationToken,
    ) -> Result<Answer, Error> {
        let effect = if matches!(&operation, Operation::Claim(_)) {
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
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            sent=self.messages.send(Message::GuildWarBox(Box::new(GuildBoxMessage {
                admission,operation,cancel:cancel.clone(),reply,
            })))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, effect)))
    }
    pub(crate) async fn read_guildwar_box(
        &self,
        admission: GuildBoxAdmission,
        target: Option<Target>,
        cancel: &CancellationToken,
    ) -> Result<Observation, String> {
        match self
            .guildwar_box_operation(admission, Operation::Read(target.map(Box::new)), cancel)
            .await
            .map_err(|error| error.to_string())?
        {
            Answer::Read(value) => Ok(*value),
            Answer::Claim { .. } => Err("Wrong typed guild box reply".into()),
        }
    }
    pub(crate) async fn claim_guildwar_box(
        &self,
        admission: GuildBoxAdmission,
        permit: GuildBoxPermit,
        cancel: &CancellationToken,
    ) -> Result<Answer, Error> {
        self.guildwar_box_operation(admission, Operation::Claim(Box::new(permit)), cancel)
            .await
    }
}

fn spec(command: u16, effect: Effect) -> RequestSpec {
    RequestSpec {
        command,
        expected: command,
        effect,
        timeout: Duration::from_secs(6),
    }
}

impl Actor {
    fn guildbox_target_history(
        &self,
        admission: &GuildBoxAdmission,
        target: &Target,
    ) -> Result<(), Error> {
        let owner = Ownership {
            actor: self.diagnostic.clone(),
        };
        if !target.bound_to(&owner, admission)
            || self
                .cache
                .front()
                .is_none_or(|packet| packet.sequence > target.original_sequence())
            || self.cache.iter().any(|packet| {
                packet.sequence > target.original_sequence()
                    && [24221, 24223].contains(&packet.command)
            })
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Ok(())
    }

    fn guildbox_guard(
        &self,
        admission: &GuildBoxAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<(SendGuard, (u32, String)), Cause> {
        self.guildbox_bound_guard(admission, cancel, abandoned, &Constraints::role_day())
    }

    fn guildbox_bound_guard(
        &self,
        admission: &GuildBoxAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
        constraints: &Constraints,
    ) -> Result<(SendGuard, (u32, String)), Cause> {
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
                constraints,
            )
            .map_err(|_| Cause::ScopeChanged)
    }

    #[cfg(test)]
    fn guildbox_expiry_boundary(&mut self, target: &Target) -> Result<(), Error> {
        let boundary = FINAL_EXPIRY_BOUNDARY.with(|slot| slot.borrow_mut().take());
        if let Some(boundary) = boundary {
            boundary(self, target)?;
        }
        Ok(())
    }

    async fn guildbox_read_packet(
        &mut self,
        command: u16,
        admission: &GuildBoxAdmission,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Packet, Error> {
        if ![1199, 24220].contains(&command) {
            return Err(Error::before(Cause::InvalidPacket));
        }
        self.trace.begin(ClosePhase::Request, CloseStage::Draining);
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.guildbox_guard(admission, cancel, abandoned)
            .map_err(Error::before)?;
        let body = self
            .codec
            .encode(command, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if !body.is_empty() {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let stop = self.stop.clone();
        let request = spec(command, Effect::ReadOnly);
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout(request.timeout,self.perform(command,&body,command,None))=>match result {
                Ok(Ok(packet))=>Ok(packet),
                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
            },
        };
        let packet = self.terminal_result(ClosePhase::Request, request, result)?;
        native::native(&self.codec, &packet, command)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::ReadOnly))?;
        self.drain_scope_input()
            .map_err(|failure| Error::after(failure.cause, Effect::ReadOnly))?;
        self.guildbox_guard(admission, cancel, abandoned)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(packet)
    }

    fn guildbox_capture(
        &self,
        admission: GuildBoxAdmission,
        packet: &Packet,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Observation, Error> {
        let (guard, guild) = self
            .guildbox_guard(&admission, cancel, abandoned)
            .map_err(Error::before)?;
        // Any buffered full/single-box replacement invalidates this requested sample.
        let retained = self
            .cache
            .iter()
            .find(|row| row.sequence == packet.sequence)
            .filter(|row| row.command == 24220 && row.body == packet.body)
            .is_some();
        if !retained
            || self.cache.iter().any(|row| {
                row.sequence > packet.sequence && [24220, 24221, 24223].contains(&row.command)
            })
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let state =
            State::parse(&self.codec, packet).map_err(|_| Error::before(Cause::InvalidPacket))?;
        Ok(Observation::capture(
            Ownership {
                actor: self.diagnostic.clone(),
            },
            admission,
            guild,
            state,
            packet.sequence,
            guard.server_time(),
        ))
    }

    async fn guildbox_read(
        &mut self,
        admission: GuildBoxAdmission,
        target: Option<&Target>,
        cancel: &CancellationToken,
        abandoned: bool,
    ) -> Result<Observation, Error> {
        if let Some(target) = target {
            self.guildbox_target_history(&admission, target)?;
        }
        self.guildbox_read_packet(1199, &admission, cancel, abandoned)
            .await?;
        let packet = self
            .guildbox_read_packet(24220, &admission, cancel, abandoned)
            .await?;
        self.guildbox_read_packet(1199, &admission, cancel, abandoned)
            .await?;
        let observed = self.guildbox_capture(admission, &packet, cancel, abandoned)?;
        if let Some(target) = target {
            self.guildbox_target_history(target.admission(), target)?;
            target
                .recheck(&observed)
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
        }
        Ok(observed)
    }

    async fn guildbox_claim(
        &mut self,
        admission: GuildBoxAdmission,
        permit: &mut GuildBoxPermit,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<Answer, Error>>,
    ) -> Result<ClaimRead, Error> {
        let target = permit.target().clone();
        if !admission.same(target.admission()) || !admission.enabled() || admission.dry() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        permit
            .recheck_attempted()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let observed = self
            .guildbox_read(admission.clone(), Some(&target), cancel, reply.is_closed())
            .await?;
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
        self.drain_scope_input()
            .map_err(|failure| Error::before(failure.cause))?;
        self.guildbox_target_history(&admission, &target)?;
        let mut constraints = Constraints::role_day();
        constraints
            .bound_absolute_expiry(target.end_time())
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        self.guildbox_bound_guard(&admission, cancel, reply.is_closed(), &constraints)
            .map_err(Error::before)?;
        let latest = self
            .cache
            .iter()
            .find(|row| row.sequence == observed.sequence())
            .cloned()
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        let final_read =
            self.guildbox_capture(admission.clone(), &latest, cancel, reply.is_closed())?;
        target
            .recheck(&final_read)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let body = self
            .codec
            .encode(24221, &json!({"order":target.order()}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        #[cfg(test)]
        self.guildbox_expiry_boundary(&target)?;
        let (guard, _) = self
            .guildbox_bound_guard(&admission, cancel, reply.is_closed(), &constraints)
            .map_err(Error::before)?;
        let guard = guard
            .recheck(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
            )
            .map_err(Error::before)?;
        permit
            .handoff(&target, guard.server_time())
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let request = spec(24221, Effect::Mutation);
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::Mutation)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::Mutation)),
            result=tokio::time::timeout(request.timeout,self.perform(24221,&body,24221,None))=>match result{
                Ok(Ok(packet))=>Ok(packet),
                Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::Mutation)),
                Err(_)=>Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        let ack = self.terminal_result(ClosePhase::GuardedRequest, request, result)?;
        let value = native::native(&self.codec, &ack, 24221)
            .map_err(|_| Error::after(Cause::InvalidPacket, Effect::Mutation))?;
        if value["result"].as_u64() != Some(1) {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        let after = self
            .guildbox_read(admission, None, cancel, reply.is_closed())
            .await
            .map_err(|error| Error::after(error.cause, Effect::Mutation))?;
        Ok(ClaimRead {
            ack: Acknowledgment {
                target,
                sequence: ack.sequence,
            },
            after,
        })
    }

    pub(super) async fn guildwar_box_message(&mut self, message: GuildBoxMessage) -> bool {
        let GuildBoxMessage {
            admission,
            operation,
            cancel,
            reply,
        } = message;
        let mut claim_fatal = false;
        let result = match operation {
            Operation::Read(target) => self
                .guildbox_read(admission, target.as_deref(), &cancel, reply.is_closed())
                .await
                .map(|value| Answer::Read(Box::new(value))),
            Operation::Claim(mut permit) => {
                let mut result = self
                    .guildbox_claim(admission, &mut permit, &cancel, &reply)
                    .await
                    .map(Box::new)
                    .map_err(|error| {
                        claim_fatal = error.outcome != Outcome::NotSent
                            || matches!(error.cause, Cause::InvalidPacket | Cause::Disconnected);
                        (error.outcome, error.to_string())
                    });
                if let Err((Outcome::NotSent, cause)) = &mut result {
                    // No handoff occurred; persistent not_sent is only for this live owner.
                    if let Err(save) = permit.unsent() {
                        *cause = format!("{cause}; same-live not-sent receipt failed: {save}");
                    }
                }
                Ok(Answer::Claim {
                    permit,
                    result: result.map_err(|(_, cause)| cause),
                })
            }
        };
        let fatal = claim_fatal
            || matches!(&result,Err(error) if error.outcome!=Outcome::NotSent
            || matches!(error.cause,Cause::InvalidPacket|Cause::Disconnected));
        let _ = reply.send(result);
        fatal
    }
}

#[cfg(test)]
#[path = "guildwar_box_tests.rs"]
mod tests;
