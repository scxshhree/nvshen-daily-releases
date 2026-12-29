use crate::{
    codec::Codec,
    run_scope::{NativeClockUse, NativeTime},
};
use super::{
    diagnostics::{CloseContext, ClosePhase, CloseReason, CloseState},
    Actor, Cause, CoinQuery, Effect, Error, Failure, Message, Outcome, Packet, RequestSpec,
    Session, TerminalFailure, TowerQuery,
};
#[cfg(test)]
use super::reservation04_testing;
use serde_json::json;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(crate) struct TowerObservation {
    pub(super) pairing: Arc<CloseState>,
    pub(super) cursor: u64,
    tower: crate::tower::native::TowerSnapshot,
    wallet: crate::assets::WalletSnapshot,
    diamonds: crate::assets::diamond_history::DiamondSnapshot,
}

impl std::fmt::Debug for TowerObservation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TowerObservation")
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

impl TowerObservation {
    pub(crate) fn tower(&self) -> &crate::tower::native::TowerSnapshot {
        &self.tower
    }

    pub(crate) fn wallet(&self) -> &crate::assets::WalletSnapshot {
        &self.wallet
    }

    pub(crate) fn diamonds(&self) -> &crate::assets::diamond_history::DiamondSnapshot {
        &self.diamonds
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn same_actor(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pairing, &other.pairing)
    }

    pub(crate) fn inspection(
        &self,
        codec: &Codec,
        selected: &crate::login::gateway::Role,
        original_day: i64,
    ) -> Result<crate::tower::native::OriginalInspection, crate::tower::native::NativeError> {
        self.tower
            .inspection(codec, selected, original_day, &self.wallet)
    }

    pub(super) fn coherent_for(
        &self,
        nonce: crate::assets::SessionNonce,
        cursor: u64,
        pairing: &Arc<CloseState>,
    ) -> bool {
        if !Arc::ptr_eq(&self.pairing, pairing)
            || self.cursor != cursor
            || self.tower.session_nonce() != nonce
            || self.wallet.session_nonce() != nonce
            || self.diamonds.session_nonce() != nonce
            || self.tower.cursor() != cursor
            || self.diamonds.cursor() != cursor
            || self.wallet.values() != self.diamonds.values()
        {
            return false;
        }
        if let Some(values) = self.wallet.values() {
            let full = values.full_baseline();
            if full.sequence() == 0
                || full.sequence() > cursor
                || [values.gold(), values.red_gold()].iter().any(|value| {
                    let point = value.observation();
                    point.sequence() < full.sequence()
                        || point.sequence() > cursor
                        || point.observed_at() < full.observed_at()
                        || self
                            .diamonds
                            .observed_at()
                            .is_none_or(|at| point.observed_at() > at)
                })
            {
                return false;
            }
        }
        !self.wallet.last_invalidation().is_some_and(|invalid| {
            let point = invalid.observation();
            point.sequence() == 0
                || point.sequence() > cursor
                || self
                    .diamonds
                    .observed_at()
                    .is_none_or(|at| point.observed_at() > at)
        })
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Retain the sealed observer facade; the engine uses the ordered native read set."
    )
)]
impl Session {
    pub(crate) async fn observe_tower(
        &self,
        cancel: &CancellationToken,
    ) -> Result<TowerObservation, Error> {
        self.query_tower(TowerQuery::Current, cancel).await
    }

    pub(crate) async fn refresh_tower_wallet(
        &self,
        cancel: &CancellationToken,
    ) -> Result<TowerObservation, Error> {
        self.query_tower(TowerQuery::RefreshWallet, cancel).await
    }

    async fn query_tower(
        &self,
        query: TowerQuery,
        cancel: &CancellationToken,
    ) -> Result<TowerObservation, Error> {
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
            sent = self.messages.send(Message::TowerObservation {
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
        if !observation.coherent_for(self.session_nonce, observation.cursor, &self.diagnostic) {
            return Err(query.reply_error(Cause::InvalidPacket));
        }
        Ok(observation)
    }
}

impl Actor {
    pub(super) fn capture_tower_observation(
        &self,
        cancel: &CancellationToken,
    ) -> Result<TowerObservation, Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        let observation = TowerObservation {
            pairing: self.diagnostic.clone(),
            cursor: self.sequence,
            tower: self.tower.snapshot(),
            wallet: self.wallet.snapshot(),
            diamonds: self.diamonds.snapshot(),
        };
        if !observation.coherent_for(self.session_nonce, self.sequence, &self.diagnostic) {
            return Err(Cause::InvalidPacket);
        }
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        Ok(observation)
    }

    pub(super) async fn observe_tower_observation(
        &mut self,
        query: TowerQuery,
        cancel: &CancellationToken,
    ) -> Result<TowerObservation, Error> {
        let coin = self
            .observe_coin(
                match query {
                    TowerQuery::Current => CoinQuery::Snapshot,
                    TowerQuery::RefreshWallet => CoinQuery::Refresh,
                },
                cancel,
            )
            .await?;
        // No await or separately queued getter can interleave this actor-owned pair.
        let result = self
            .capture_tower_observation(cancel)
            .and_then(|observation| {
                if matches!(query, TowerQuery::RefreshWallet) {
                    let full = coin.values().ok_or(Cause::ScopeChanged)?.full_baseline();
                    if observation
                        .wallet
                        .values()
                        .is_none_or(|values| values.full_baseline() != full)
                        || observation
                            .diamonds
                            .values()
                            .is_none_or(|values| values.full_baseline() != full)
                    {
                        return Err(Cause::ScopeChanged);
                    }
                }
                Ok(observation)
            });
        match query {
            TowerQuery::Current => result.map_err(|cause| {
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
            TowerQuery::RefreshWallet => self.terminal_result(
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

pub(crate) struct TowerBuyReceipt {
    guard: crate::tower::native::first_buy::FirstBuyGuard,
    pairing: Arc<CloseState>,
    codec: Arc<Codec>,
    ack: Packet,
}
impl TowerBuyReceipt {
    pub(crate) fn reserved_clock(&self) -> Option<&NativeTime> {
        self.guard.reserved_clock()
    }
    pub(crate) fn quote_hash(&self) -> Result<String, crate::economic::Error> {
        self.guard.quote_hash()
    }
    pub(crate) fn prove(
        self,
        original: &crate::tower::native::first_buy::TowerFirstBuy,
        after: &TowerObservation,
    ) -> Result<crate::tower::native::first_buy::StoredTerminal, crate::economic::Error> {
        if !Arc::ptr_eq(&self.pairing, &after.pairing) || !self.guard.is_original(original) {
            return Err(crate::economic::Error::Proof);
        }
        self.guard.post(&self.codec, &self.ack, after)
    }
}

impl Session {
    pub(crate) async fn prepare_first_tower_buy(
        &self,
        preparation: crate::tower::native::first_buy::FirstBuyPreparation,
        cancel: &CancellationToken,
    ) -> Result<crate::tower::native::first_buy::FirstBuyGuard, Error> {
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
            sent = self.messages.send(Message::PrepareFirstTowerBuy {
                preparation, cancel: cancel.clone(), reply,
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
    pub(crate) async fn request_first_tower_buy(
        &self,
        handoff: crate::economic::tower::TowerHandoff,
        cancel: &CancellationToken,
    ) -> Result<TowerBuyReceipt, Error> {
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
            sent = self.messages.send(Message::FirstTowerBuy {
                handoff, cancel: cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}

impl Actor {
    pub(super) async fn tower_reservation_clock(
        &mut self,
        original: &NativeTime,
        day: i64,
        time: i64,
        cancel: &CancellationToken,
    ) -> Result<(NativeTime, bool), Error> {
        // An idle heartbeat may advance the native sample during journal admission.
        // Only preparation can adopt it; the caller rechecks the reserved observation.
        let (projected, aged) = match original.tower_reservation_age(self.session_nonce, self.native_clock.as_ref()) {
            Ok(pair) => pair,
            Err(cause) => {
                let sample = self.native_clock.as_ref().ok_or_else(|| Error::before(cause))?;
                let current = sample.observation(self.session_nonce)
                    .and_then(|next| next.continue_from(original)).map_err(Error::before)?;
                let (now, expired) = current.tower_reservation_age(self.session_nonce, Some(sample))
                    .map_err(Error::before)?;
                if expired || crate::spending::server_day(now).ok()!=Some(day) || now<time {
                    return Err(Error::before(Cause::ScopeChanged));
                }
                return Ok((current, true));
            }
        };
        if crate::spending::server_day(projected).ok() != Some(day) || projected < time {
            return Err(Error::before(Cause::ScopeChanged));
        }
        if !aged {
            return Ok((original.clone(), false));
        }
        let clock = self
            .observe_native_clock_for(cancel, NativeClockUse::MutationPreparation)
            .await?
            .continue_from(original)
            .map_err(Error::before)?;
        let (projected, still_aged) = clock
            .tower_reservation_age(self.session_nonce, self.native_clock.as_ref())
            .map_err(Error::before)?;
        if still_aged
            || crate::spending::server_day(projected).ok() != Some(day)
            || projected < time
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Ok((clock, true))
    }

    pub(super) async fn prepare_first_tower_native(
        &mut self,
        mut preparation: crate::tower::native::first_buy::FirstBuyPreparation,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<crate::tower::native::first_buy::FirstBuyGuard, Error>>,
    ) -> Result<crate::tower::native::first_buy::FirstBuyGuard, Error> {
        #[cfg(test)]
        reservation04_testing::checkpoint(
            self.session_nonce,
            "buy-native-before-admission",
            &self.stop,
        );
        let reserved = preparation.reserved_clock().cloned();
        if let Some(original) = &reserved {
            preparation.recheck_admission().map_err(Error::before)?;
            self.drain_scope_input()
                .map_err(|failure| Error::before(failure.cause))?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Error::before(Cause::Cancelled));
            }
            let paired = self
                .capture_tower_observation(cancel)
                .map_err(Error::before)?;
            preparation
                .check_reserved_observation(&self.codec, &paired)
                .map_err(Error::before)?;
            let (day, time) = preparation.reserved_time();
            let (clock, refreshed) = self
                .tower_reservation_clock(original, day, time, cancel)
                .await?;
            if refreshed {
                preparation.recheck_admission().map_err(Error::before)?;
            }
            preparation
                .keep_reserved_clock(clock)
                .map_err(Error::before)?;
        }
        let result = (|| -> Result<_, Failure> {
            if reserved.is_none() {
                preparation.recheck_admission().map_err(Failure::from)?;
            }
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
                .capture_tower_observation(cancel)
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
    pub(super) async fn perform_first_tower(
        &mut self,
        handoff: &crate::economic::tower::TowerHandoff,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<TowerBuyReceipt, Error>>,
    ) -> Result<TowerBuyReceipt, Error> {
        #[cfg(test)]
        reservation04_testing::checkpoint(
            self.session_nonce,
            "buy-before-wire-admission",
            &self.stop,
        );
        let guard = handoff.guard();
        let spec = RequestSpec {
            command: 11321,
            expected: 11321,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        let body = self
            .codec
            .encode(11321, &json!({}))
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let checked = (|| -> Result<_, Failure> {
            guard.recheck_admission().inspect_err(|e|eprintln!("通天塔购买前角色资格复核失败：{e:?}")).map_err(Failure::from)?;
            self.drain_scope_input()?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            guard
                .native()
                .check_assets(self.latest_assets.as_ref())
                .inspect_err(|e|eprintln!("通天塔购买前余额复核失败：{e:?}")).map_err(Failure::from)?;
            guard
                .native()
                .check_ack_window(&self.cache, self.sequence)
                .inspect_err(|e|eprintln!("通天塔购买前应答窗口复核失败：{e:?}")).map_err(Failure::from)?;
            let native = guard
                .native()
                .recheck(
                    &self.codec,
                    self.session_nonce,
                    self.latest_role.as_ref(),
                    self.native_clock.as_ref(),
                    self.activity_epoch.load(Ordering::SeqCst),
                )
                .inspect_err(|e|eprintln!("通天塔购买前时钟与活动复核失败：{e:?}")).map_err(Failure::from)?;
            let paired = self
                .capture_tower_observation(cancel)
                .inspect_err(|e|eprintln!("通天塔购买前塔状态复核失败：{e:?}")).map_err(Failure::from)?;
            guard
                .check(&self.codec, &native, &paired)
                .inspect_err(|e|eprintln!("通天塔购买前购买条件复核失败：{e:?}")).map_err(Failure::from)?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            native
                .record_wire_assets(self.sequence, self.latest_assets.as_ref())
                .inspect_err(|e|eprintln!("通天塔购买前发送余额复核失败：{e:?}")).map_err(Failure::from)?;
            guard.record_wire(paired, &native).inspect_err(|e|eprintln!("通天塔购买前发送记录复核失败：{e:?}")).map_err(Failure::from)?;
            Ok(())
        })();
        if let Err(failure) = checked {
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
                spec.timeout, self.perform(11321, &body, 11321, None),
            ) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::Mutation)),
                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        let ack = self.terminal_result(ClosePhase::GuardedRequest, spec, result)?;
        Ok(TowerBuyReceipt {
            guard: guard.clone(),
            pairing: self.diagnostic.clone(),
            codec: self.codec.clone(),
            ack,
        })
    }
}
