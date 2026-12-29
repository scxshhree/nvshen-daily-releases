//! Fixed one-shot dispatch batch on the existing sole socket actor.
use super::*;
use crate::receipts::dispatch_claim::Handoff;

#[cfg(test)]
std::thread_local! {
    static QUEUED:std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn set_queue_boundary(callback: Box<dyn FnOnce()>) {
    QUEUED.with(|slot| *slot.borrow_mut() = Some(callback));
}
#[cfg(test)]
fn queue_boundary() {
    let callback = QUEUED.with(|slot| slot.borrow_mut().take());
    if let Some(callback) = callback {
        callback();
    }
}
pub(super) struct DispatchMessage {
    handoff: Handoff,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<Packet, Error>>,
}
impl DispatchMessage {
    pub(super) fn disconnected(self) {
        let _ = self
            .reply
            .send(Err(Error::after(Cause::Disconnected, Effect::Mutation)));
    }
}
impl Session {
    pub(crate) async fn send_dispatch_claim(
        &self,
        handoff: Handoff,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::DispatchClaim(Box::new(DispatchMessage {
                handoff,cancel:cancel.clone(),reply,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}
impl Actor {
    pub(super) async fn dispatch_claim_message(&mut self, message: DispatchMessage) -> bool {
        let DispatchMessage {
            handoff,
            cancel,
            reply,
        } = message;
        if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
            let _ = reply.send(Err(Error::before(Cause::Cancelled)));
            return false;
        }
        let spec = RequestSpec {
            command: 23806,
            expected: 23806,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        #[cfg(test)]
        queue_boundary();
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
        let checked = (|| -> Result<(), Failure> {
            handoff
                .recheck_receipt()
                .map_err(|_| Failure::from(Cause::ScopeChanged))?;
            handoff
                .recheck_admission()
                .map_err(|_| Failure::from(Cause::ScopeChanged))?;
            self.drain_scope_input()?;
            if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
                return Err(Cause::Cancelled.into());
            }
            crate::login::legacy_process::ensure_absent()
                .map_err(|_| Failure::from(Cause::ScopeChanged))?;
            let guard = handoff.native();
            guard
                .check_assets(self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            guard
                .check_ack_window(&self.cache, self.sequence)
                .map_err(Failure::from)?;
            let native = guard
                .recheck(
                    &self.codec,
                    self.session_nonce,
                    self.latest_role.as_ref(),
                    self.native_clock.as_ref(),
                    self.activity_epoch.load(Ordering::SeqCst),
                )
                .map_err(Failure::from)?;
            handoff
                .check(
                    self.session_nonce,
                    &self.codec,
                    &self.cache,
                    self.sequence,
                    native.server_time(),
                )
                .map_err(|_| Failure::from(Cause::ScopeChanged))?;
            if cancel.is_cancelled() || reply.is_closed() || self.stop.is_cancelled() {
                return Err(Cause::Cancelled.into());
            }
            native
                .record_wire_assets(self.sequence, self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            Ok(())
        })();
        if let Err(failure) = checked {
            let fatal = matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected);
            let _ = reply.send(Err(Error::before(failure.cause)));
            return fatal;
        }
        let body = match self.codec.encode(23806, &json!({})) {
            Ok(body) if body.is_empty() => body,
            _ => {
                let _ = reply.send(Err(Error::before(Cause::InvalidPacket)));
                return false;
            }
        };
        let stop = self.stop.clone();
        let account_permit = match handoff.native().account_send_permit() {
            Ok(permit) => permit,
            Err(cause) => {
                let _ = reply.send(Err(Error::before(cause)));
                return false;
            }
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::Mutation)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::Mutation)),
            result = tokio::time::timeout(spec.timeout,self.perform_with_account_permit(
                23806,&body,23806,None,account_permit,
            )) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure,Effect::Mutation)),
                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        let result = self.terminal_result(ClosePhase::GuardedRequest, spec, result);
        let failed = result.is_err();
        let _ = reply.send(result);
        failed
    }
}
