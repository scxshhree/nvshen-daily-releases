//! Saved-account login stages retain their original source through the Actor queue.
use super::*;

pub(super) struct AccountStageMessage {
    spec: RequestSpec,
    body: Vec<u8>,
    after_sequence: Option<u64>,
    guard: crate::accounts::AccountGuard,
    source: Option<crate::login::auth::AdmittedSourceGuard>,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<Packet, Error>>,
}

impl AccountStageMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

impl Session {
    pub(crate) async fn request_account_stage(
        &self,
        spec: RequestSpec,
        body: Vec<u8>,
        after_sequence: Option<u64>,
        cancel: &CancellationToken,
        guard: Option<&crate::accounts::AccountGuard>,
    ) -> Result<Packet, Error> {
        self.request_admitted_account_stage(spec, body, after_sequence, cancel, guard, None).await
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn request_admitted_account_stage(
        &self,
        spec: RequestSpec,
        body: Vec<u8>,
        after_sequence: Option<u64>,
        cancel: &CancellationToken,
        guard: Option<&crate::accounts::AccountGuard>,
        source: Option<&crate::login::auth::AdmittedSourceGuard>,
    ) -> Result<Packet, Error> {
        if source.is_some_and(|source| source.is_cancelled()) {
            return Err(Error::before(Cause::Cancelled));
        }
        let Some(guard) = guard else {
            if source.is_some() {
                return Err(Error::before(Cause::ScopeChanged));
            }
            return self.request_after(spec, body, after_sequence, cancel).await;
        };
        if let Some(source) = source {
            source.recheck_account(guard).map_err(|_| Error::before(Cause::ScopeChanged))?;
        }
        let allowed = match spec.command {
            1110 | 10300 => spec.effect == Effect::ReadOnly,
            10102 => spec.effect == Effect::Mutation,
            _ => false,
        };
        if !allowed || body.len() > MAX_BODY {
            return Err(Error::before(Cause::InvalidPacket));
        }
        guard
            .recheck()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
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
            sent = self.messages.send(Message::AccountStage(Box::new(AccountStageMessage {
                spec, body, after_sequence, guard: guard.clone(), source: source.cloned(),
                cancel: cancel.clone(), reply,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, spec.effect)))
    }
}

impl Actor {
    pub(super) async fn account_stage_message(&mut self, message: AccountStageMessage) -> bool {
        let AccountStageMessage {
            spec,
            body,
            after_sequence,
            guard,
            source,
            cancel,
            reply,
        } = message;
        if cancel.is_cancelled()
            || source.as_ref().is_some_and(|source| source.is_cancelled())
            || reply.is_closed()
            || self.stop.is_cancelled()
        {
            let _ = reply.send(Err(Error::before(Cause::Cancelled)));
            return false;
        }
        let permit = match guard.send_permit() {
            Ok(permit) => permit,
            Err(error) => {
                let cause = match error {
                    crate::accounts::Error::Changed | crate::accounts::Error::Busy => {
                        Cause::ScopeChanged
                    }
                    crate::accounts::Error::Storage
                    | crate::accounts::Error::Invalid
                    | crate::accounts::Error::Redirect
                    | crate::accounts::Error::Duplicate
                    | crate::accounts::Error::Missing
                    | crate::accounts::Error::Credential
                    | crate::accounts::Error::LegacyProtected
                    | crate::accounts::Error::ImportSelection => Cause::Disconnected,
                };
                #[cfg(debug_assertions)]
                eprintln!("[account-stage] guard.send_permit failed: {error}");
                let _ = reply.send(Err(Error::before(cause)));
                return false;
            }
        };
        if source.as_ref().is_some_and(|source| source.recheck_account(&guard).is_err()) {
            let _ = reply.send(Err(Error::before(Cause::ScopeChanged)));
            return false;
        }
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), spec.effect)),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, spec.effect)),
            result = tokio::time::timeout(spec.timeout, self.perform_with_account_permit(
                spec.command, &body, spec.expected, after_sequence, Some(permit),
            )) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, spec.effect)),
                Err(_) => Err(TerminalFailure::timeout(spec.effect)),
            },
        };
        let result = self.terminal_result(ClosePhase::Request, spec, result);
        let failed = result.is_err();
        let _ = reply.send(result);
        failed
    }
}

#[cfg(all(test, windows))]
#[path = "account_stage_tests.rs"]
mod tests;
