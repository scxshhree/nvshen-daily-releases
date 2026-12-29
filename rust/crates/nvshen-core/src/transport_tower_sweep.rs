//! Private fixed Tower messages; no caller command/body or receipt constructor.
use super::*;
use crate::{
    economic::tower::sweep::TowerSweepHandoff,
    tower::native::sweep::{SweepGuard, SweepPreparation, SweepTerminalProof, TowerSweep},
};

pub(crate) struct TowerSweepReceipt {
    guard: SweepGuard,
    pairing: Arc<CloseState>,
    codec: Arc<Codec>,
    ack: Packet,
}
impl TowerSweepReceipt {
    pub(crate) fn reserved_clock(&self) -> Option<&NativeTime> {
        self.guard.reserved_clock()
    }
    pub(crate) fn quote_hash(&self) -> Result<String, crate::economic::Error> {
        self.guard.quote_hash()
    }
    pub(crate) fn prove(
        self,
        original: &TowerSweep,
        after: &TowerObservation,
    ) -> Result<SweepTerminalProof, crate::economic::Error> {
        if !Arc::ptr_eq(&self.pairing, &after.pairing) || !self.guard.is_original(original) {
            return Err(crate::economic::Error::Proof);
        }
        self.guard.post(&self.codec, &self.ack, after)
    }
}

pub(crate) struct TowerReadSet {
    observation: TowerObservation,
    clock: NativeTime,
}
impl TowerReadSet {
    pub(crate) fn into_parts(self) -> (TowerObservation, NativeTime) {
        (self.observation, self.clock)
    }
}

impl Session {
    pub(crate) async fn prepare_tower_sweep(
        &self,
        preparation: SweepPreparation,
        cancel: &CancellationToken,
    ) -> Result<SweepGuard, Error> {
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
            sent = self.messages.send(Message::PrepareTowerSweep {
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

    pub(crate) async fn request_tower_sweep(
        &self,
        handoff: TowerSweepHandoff,
        cancel: &CancellationToken,
    ) -> Result<TowerSweepReceipt, Error> {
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
            sent = self.messages.send(Message::TowerSweep {
                handoff, cancel: cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }

    pub(crate) async fn read_tower_set(
        &self,
        cancel: &CancellationToken,
    ) -> Result<TowerReadSet, Error> {
        self.read_tower_set_with_wallet(cancel, false).await
    }
    pub(crate) async fn read_tower_set_with_wallet(
        &self,
        cancel: &CancellationToken,
        daily_wallet: bool,
    ) -> Result<TowerReadSet, Error> {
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
            sent = self.messages.send(Message::ReadTowerSet {
                daily_wallet,
                cancel: cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        let set = receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::ReadOnly)))?;
        if cancel.is_cancelled() {
            return Err(Error::after(Cause::Cancelled, Effect::ReadOnly));
        }
        if !self.is_connected() {
            return Err(Error::after(Cause::Disconnected, Effect::ReadOnly));
        }
        if !set.observation.coherent_for(
            self.session_nonce,
            set.observation.cursor,
            &self.diagnostic,
        ) {
            return Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly));
        }
        Ok(set)
    }
}

impl Actor {
    pub(super) async fn prepare_tower_sweep_native(
        &mut self,
        mut preparation: SweepPreparation,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<SweepGuard, Error>>,
    ) -> Result<SweepGuard, Error> {
        #[cfg(test)]
        reservation04_testing::checkpoint(
            self.session_nonce,
            "sweep-native-before-admission",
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

    pub(super) async fn perform_tower_sweep(
        &mut self,
        handoff: &TowerSweepHandoff,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<TowerSweepReceipt, Error>>,
    ) -> Result<TowerSweepReceipt, Error> {
        #[cfg(test)]
        reservation04_testing::checkpoint(
            self.session_nonce,
            "sweep-before-wire-admission",
            &self.stop,
        );
        let guard = handoff.guard();
        let spec = RequestSpec {
            command: 11324,
            expected: 11324,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(6),
        };
        let body = self
            .codec
            .encode(11324, &guard.values())
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let checked = (|| -> Result<(), Failure> {
            guard.recheck_admission().map_err(Failure::from)?;
            self.drain_scope_input()?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            guard
                .native()
                .check_assets(self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            guard
                .native()
                .check_ack_window(&self.cache, self.sequence)
                .map_err(Failure::from)?;
            let native = guard
                .native()
                .recheck(
                    &self.codec,
                    self.session_nonce,
                    self.latest_role.as_ref(),
                    self.native_clock.as_ref(),
                    self.activity_epoch.load(Ordering::SeqCst),
                )
                .map_err(Failure::from)?;
            let paired = self
                .capture_tower_observation(cancel)
                .map_err(Failure::from)?;
            guard
                .check(&self.codec, &native, &paired)
                .map_err(Failure::from)?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Cause::Cancelled.into());
            }
            native
                .record_wire_assets(self.sequence, self.latest_assets.as_ref())
                .map_err(Failure::from)?;
            guard.record_wire(paired, &native).map_err(Failure::from)?;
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
                spec.timeout, self.perform(11324, &body, 11324, None),
            ) => match result {
                Ok(Ok(packet)) => Ok(packet),
                Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::Mutation)),
                Err(_) => Err(TerminalFailure::timeout(Effect::Mutation)),
            },
        };
        let ack = self.terminal_result(ClosePhase::GuardedRequest, spec, result)?;
        Ok(TowerSweepReceipt {
            guard: guard.clone(),
            pairing: self.diagnostic.clone(),
            codec: self.codec.clone(),
            ack,
        })
    }

    pub(super) async fn read_tower_native_set(
        &mut self,
        cancel: &CancellationToken,
        reply: &oneshot::Sender<Result<TowerReadSet, Error>>,
        daily_wallet: bool,
    ) -> Result<TowerReadSet, Error> {
        for (command, expected) in [
            (11320, 11320),
            (10400, 10400),
            (20030, 20030),
            (10300, 10302),
            (1199, 1199),
        ] {
            self.drain_scope_input()
                .map_err(|failure| Error::before(failure.cause))?;
            if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
                return Err(Error::before(Cause::Cancelled));
            }
            let spec = RequestSpec {
                command,
                expected,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            };
            let body = self
                .codec
                .encode(command, &json!({}))
                .map_err(|_| Error::before(Cause::InvalidPacket))?;
            let stop = self.stop.clone();
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => Err(TerminalFailure::cancelled(
                    self.diagnostic.stop_reason(), Effect::ReadOnly,
                )),
                _ = cancel.cancelled() => Err(TerminalFailure::cancelled(
                    CloseReason::RequestCancelled, Effect::ReadOnly,
                )),
                result = tokio::time::timeout(
                    spec.timeout, async {
                        if command == 10300 {
                            let source = if daily_wallet { AssetRead::WalletOnly } else { AssetRead::Server };
                            self.read_wallet(&body, None, source).await
                        } else {
                            self.perform(command, &body, expected, None).await
                        }
                    },
                ) => match result {
                    Ok(Ok(packet)) => Ok(packet),
                    Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                    Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
                },
            };
            self.terminal_result(ClosePhase::Request, spec, result).inspect_err(|err| eprintln!("爬塔读取 {command} 等待 {expected}：{err}"))?;
        }
        self.drain_scope_input()
            .map_err(|failure| Error::after(failure.cause, Effect::ReadOnly))?;
        if cancel.is_cancelled() || self.stop.is_cancelled() || reply.is_closed() {
            return Err(Error::after(Cause::Cancelled, Effect::ReadOnly));
        }
        let observation = self
            .capture_tower_observation(cancel)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        let clock = self
            .native_clock
            .as_ref()
            .ok_or_else(|| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?
            .observation(self.session_nonce)
            .map_err(|cause| Error::after(cause, Effect::ReadOnly))?;
        Ok(TowerReadSet { observation, clock })
    }
}

#[cfg(test)]
#[path = "tower_sweep_tests.rs"]
pub(crate) mod tests;
