use super::{
    diagnostics::{CloseContext, ClosePhase, CloseReason, CloseStage, FaultKind, WireFault},
    Actor, Cause, CoinQuery, Effect, Error, Failure, Message, Outcome, Packet, RequestSpec,
    Session, TerminalFailure,
};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub(crate) struct DonationObservation {
    donation: crate::donation::native::DonationSnapshot,
    coin: crate::assets::CoinSnapshot,
}

impl DonationObservation {
    pub(crate) fn donation(&self) -> &crate::donation::native::DonationSnapshot {
        &self.donation
    }

    pub(crate) fn coin(&self) -> &crate::assets::CoinSnapshot {
        &self.coin
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.coin.cursor()
    }
}

impl Session {
    pub(crate) async fn donation_observation(
        &self,
        cancel: &CancellationToken,
    ) -> Result<DonationObservation, Error> {
        self.query_donation_observation(CoinQuery::Snapshot, cancel)
            .await
    }

    pub(crate) async fn refresh_donation_coin(
        &self,
        cancel: &CancellationToken,
    ) -> Result<DonationObservation, Error> {
        self.query_donation_observation(CoinQuery::Refresh, cancel)
            .await
    }

    async fn query_donation_observation(
        &self,
        query: CoinQuery,
        cancel: &CancellationToken,
    ) -> Result<DonationObservation, Error> {
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::DonationObservation {
                query, cancel: cancel.clone(), reply,
            }) => {
                sent.map_err(|_| Error::before(Cause::Disconnected))?;
            },
        }
        let observation = receive
            .await
            .unwrap_or_else(|_| Err(query.reply_error(Cause::Disconnected)))?;
        if cancel.is_cancelled() {
            return Err(query.reply_error(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(query.reply_error(Cause::Disconnected));
        }
        if observation.donation.session_nonce() != self.session_nonce
            || observation.coin.session_nonce() != self.session_nonce
            || observation.donation.cursor() != observation.coin.cursor()
            || observation.cursor() == 0
        {
            return Err(query.reply_error(Cause::InvalidPacket));
        }
        Ok(observation)
    }
}

impl Actor {
    pub(super) fn capture_donation_observation(
        &self,
        coin: crate::assets::CoinSnapshot,
        cancel: &CancellationToken,
    ) -> Result<DonationObservation, Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        let donation = self.donation.snapshot();
        if donation.session_nonce() != self.session_nonce
            || coin.session_nonce() != self.session_nonce
            || donation.cursor() != self.sequence
            || coin.cursor() != self.sequence
        {
            return Err(Cause::InvalidPacket);
        }
        if self.sequence == 0 {
            return Err(Cause::ScopeChanged);
        }
        donation
            .retained_inspection(&self.codec)
            .map_err(|_| Cause::ScopeChanged)?;
        let values = coin.values().ok_or(Cause::ScopeChanged)?;
        let full = values.full_baseline().sequence();
        let current = values.coin().observation().sequence();
        if full == 0
            || current < full
            || current > coin.cursor()
            || !coin
                .history()
                .iter()
                .any(|event| event.is_full() && event.observation().sequence() == full)
            || coin.history_after(full).is_err()
        {
            return Err(Cause::ScopeChanged);
        }
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        Ok(DonationObservation { donation, coin })
    }

    pub(super) async fn observe_donation_observation(
        &mut self,
        query: CoinQuery,
        cancel: &CancellationToken,
    ) -> Result<DonationObservation, Error> {
        let coin = self.observe_coin(query, cancel).await?;
        // No await or separate getter can interleave these two native snapshots.
        let result = self.capture_donation_observation(coin, cancel);
        match query {
            CoinQuery::Snapshot => result.map_err(|cause| {
                if matches!(cause, Cause::InvalidPacket | Cause::Disconnected) {
                    let mut context = CloseContext::passive(
                        ClosePhase::Request,
                        Failure::from(cause).reason(),
                        cause,
                        None,
                    );
                    context.outcome = Some(Outcome::NotSent);
                    self.record_close(context);
                }
                Error::before(cause)
            }),
            CoinQuery::Refresh => self.terminal_result(
                ClosePhase::Request,
                RequestSpec {
                    command: 10300,
                    expected: 10302,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                result.map_err(|cause| {
                    if cause == Cause::Cancelled {
                        TerminalFailure::cancelled(
                            if self.stop.is_cancelled() {
                                self.diagnostic.stop_reason()
                            } else {
                                CloseReason::RequestCancelled
                            },
                            Effect::ReadOnly,
                        )
                    } else {
                        TerminalFailure::after(cause.into(), Effect::ReadOnly)
                    }
                }),
            ),
        }
    }
}

impl Session {
    pub(crate) async fn prepare_donation_guard(
        &self,
        preparation: crate::donation::send::DonationPreparation,
        cancel: &CancellationToken,
    ) -> Result<crate::donation::send::DonationSendGuard, Error> {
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
            sent = self.messages.send(Message::PrepareDonationGuard {
                preparation, cancel:cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        let guard = receive
            .await
            .unwrap_or_else(|_| Err(Error::before(Cause::Disconnected)))?;
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        Ok(guard)
    }

    pub(crate) async fn request_donation_guarded(
        &self,
        handoff: crate::economic::DonationHandoff,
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
            sent = self.messages.send(Message::GuardedDonation {
                handoff, cancel:cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        // Losing an accepted actor reply is not evidence that mutation bytes were absent.
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}

fn donation_request_spec(action: &crate::economic::Action) -> Result<RequestSpec, Cause> {
    use crate::economic::{Action, Cost};
    let command = match action {
        Action::DonateCoin { .. } if action.costs() == vec![Cost::Coin(20000)] => 13524,
        Action::DonationBox { box_id, .. }
            if (1..=3).contains(box_id) && action.costs().is_empty() =>
        {
            13574
        }
        _ => return Err(Cause::ScopeChanged),
    };
    Ok(RequestSpec {
        command,
        expected: command,
        effect: Effect::Mutation,
        timeout: Duration::from_secs(6),
    })
}

impl Actor {
    pub(super) fn donation_prewire_error(
        &self,
        phase: ClosePhase,
        failure: Failure,
        spec: Option<RequestSpec>,
    ) -> Error {
        let error = Error::before(failure.cause);
        if matches!(failure.cause, Cause::InvalidPacket | Cause::Disconnected) {
            let context = match spec {
                Some(spec) => {
                    CloseContext::active(phase, spec, &error, failure.reason(), failure.wire_fault)
                }
                None => {
                    let mut context = CloseContext::passive(
                        phase,
                        failure.reason(),
                        failure.cause,
                        failure.wire_fault,
                    );
                    context.outcome = Some(Outcome::NotSent);
                    context
                }
            };
            self.record_close(context);
        }
        error
    }

    pub(super) fn prepare_donation_guard_native(
        &mut self,
        preparation: crate::donation::send::DonationPreparation,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<crate::donation::send::DonationSendGuard, Error>>,
    ) -> Result<crate::donation::send::DonationSendGuard, Error> {
        self.trace
            .begin(ClosePhase::GuardPreparation, CloseStage::Draining);
        let result = (|| -> Result<_, Failure> {
            self.drain_scope_input()?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            let constraints = preparation.constraints();
            constraints
                .check_assets(self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            constraints
                .check_ack_window(&self.cache, self.sequence)
                .map_err(Failure::from)?;
            let native = preparation
                .scope()
                .check(
                    &self.codec,
                    self.session_nonce,
                    self.latest_role.as_ref(),
                    self.native_clock.as_ref(),
                    self.activity_epoch.load(Ordering::SeqCst),
                    constraints,
                )
                .map_err(Failure::from)?;
            let paired = self
                .capture_donation_observation(self.coins.snapshot(), cancel)
                .map_err(Failure::from)?;
            let guard = preparation
                .finish(&self.codec, native, &paired)
                .map_err(Failure::from)?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            Ok(guard)
        })();
        result.map_err(|failure| {
            self.donation_prewire_error(ClosePhase::GuardPreparation, failure, None)
        })
    }

    pub(super) async fn perform_donation_guarded(
        &mut self,
        handoff: &crate::economic::DonationHandoff,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<Packet, Error>>,
    ) -> Result<Packet, Error> {
        let guard = handoff.guard();
        let spec = donation_request_spec(guard.action()).map_err(Error::before)?;
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Encoding);
        let body = self
            .codec
            .encode(spec.command, &guard.action().values())
            .map_err(|_| {
                self.donation_prewire_error(
                    ClosePhase::GuardedRequest,
                    Failure::invalid(FaultKind::LocalEncoding, self.buffer.len()),
                    Some(spec),
                )
            })?;
        self.trace
            .begin(ClosePhase::GuardedRequest, CloseStage::Draining);
        let result = (|| -> Result<_, Failure> {
            self.drain_scope_input()?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            guard
                .native_guard()
                .check_assets(self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            guard
                .native_guard()
                .check_ack_window(&self.cache, self.sequence)
                .map_err(Failure::from)?;
            let native = guard
                .native_guard()
                .recheck(
                    &self.codec,
                    self.session_nonce,
                    self.latest_role.as_ref(),
                    self.native_clock.as_ref(),
                    self.activity_epoch.load(Ordering::SeqCst),
                )
                .map_err(Failure::from)?;
            let paired = self
                .capture_donation_observation(self.coins.snapshot(), cancel)
                .map_err(Failure::from)?;
            guard
                .check_current(&self.codec, &native, &paired)
                .map_err(Failure::from)?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            native
                .record_wire_assets(self.sequence, self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            guard.record_wire(paired, native).map_err(Failure::from)?;
            Ok(())
        })();
        if let Err(failure) = result {
            return Err(self.donation_prewire_error(
                ClosePhase::GuardedRequest,
                failure,
                Some(spec),
            ));
        }
        let stop = self.stop.clone();
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                self.diagnostic.stop_reason(), Effect::Mutation,
            )),
            _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                CloseReason::RequestCancelled, Effect::Mutation,
            )),
            result = tokio::time::timeout(
                spec.timeout, self.perform(spec.command, &body, spec.expected, None),
            ) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::Mutation)),
                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        self.terminal_result(ClosePhase::GuardedRequest, spec, result)
    }
}
