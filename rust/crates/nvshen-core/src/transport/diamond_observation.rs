use super::{
    diagnostics::{CloseContext, ClosePhase, CloseReason},
    Actor, Cause, CoinQuery, Effect, Error, Failure, Message, Outcome, RequestSpec, Session,
    TerminalFailure,
};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

impl Session {
    pub(crate) async fn diamond_snapshot(
        &self,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::diamond_history::DiamondSnapshot, Error> {
        self.query_diamonds(CoinQuery::Snapshot, cancel).await
    }

    pub(crate) async fn refresh_diamonds(
        &self,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::diamond_history::DiamondSnapshot, Error> {
        self.query_diamonds(CoinQuery::Refresh, cancel).await
    }

    async fn query_diamonds(
        &self,
        query: CoinQuery,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::diamond_history::DiamondSnapshot, Error> {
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
            sent = self.messages.send(Message::DiamondObservation {
                query, cancel: cancel.clone(), reply,
            }) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        let snapshot = receive
            .await
            .unwrap_or_else(|_| Err(query.reply_error(Cause::Disconnected)))?;
        if cancel.is_cancelled() {
            return Err(query.reply_error(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(query.reply_error(Cause::Disconnected));
        }
        if snapshot.session_nonce() != self.session_nonce || snapshot.cursor() == 0 {
            return Err(query.reply_error(Cause::InvalidPacket));
        }
        Ok(snapshot)
    }
}

impl Actor {
    pub(crate) fn capture_diamond_observation(
        &self,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::diamond_history::DiamondSnapshot, Cause> {
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        let snapshot = self.diamonds.snapshot();
        if snapshot.session_nonce() != self.session_nonce || snapshot.cursor() != self.sequence {
            return Err(Cause::InvalidPacket);
        }
        let baseline = self.diamond_full.as_ref().ok_or(Cause::ScopeChanged)?;
        let values = snapshot.values().ok_or(Cause::ScopeChanged)?;
        let full = values.full_baseline();
        let original = baseline.values().ok_or(Cause::ScopeChanged)?;
        if full.sequence() == 0
            || full.sequence() != baseline.cursor()
            || full != original.full_baseline()
            || full.sequence() > snapshot.cursor()
            || snapshot
                .observed_at()
                .is_none_or(|at| full.observed_at() > at)
            || [values.gold(), values.red_gold()].iter().any(|value| {
                let point = value.observation();
                point.sequence() < full.sequence()
                    || point.sequence() > snapshot.cursor()
                    || point.observed_at() < full.observed_at()
                    || snapshot
                        .observed_at()
                        .is_none_or(|at| point.observed_at() > at)
            })
            || snapshot.last_invalidation() != baseline.last_invalidation()
            || snapshot.history_since(baseline).is_err()
        {
            return Err(Cause::ScopeChanged);
        }
        if cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        Ok(snapshot)
    }

    pub(super) async fn observe_diamonds(
        &mut self,
        query: CoinQuery,
        cancel: &CancellationToken,
    ) -> Result<crate::assets::diamond_history::DiamondSnapshot, Error> {
        // Reuse the existing native read/drain policy, not its coin cost authority.
        self.observe_coin(query, cancel).await?;
        // No await or public getter can interleave the actor's diamond capture.
        let result = self.capture_diamond_observation(cancel);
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
