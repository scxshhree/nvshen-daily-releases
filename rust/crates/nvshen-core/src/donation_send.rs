//! Original-plan donation guards; only the socket actor may publish or consume them.
use super::PlannedAction;
use crate::{
    codec::Codec,
    economic::{Action, DonationBinding, Quote},
    run_scope::{Constraints, RunScope, SendGuard},
    transport::{Cause, DonationObservation, Error, Outcome, Session},
};
use std::sync::{Arc, OnceLock};
use tokio_util::sync::CancellationToken;

fn unsent(cause: Cause) -> Error {
    Error {
        cause,
        outcome: Outcome::NotSent,
    }
}

pub(crate) struct DonationPreparation {
    scope: RunScope,
    constraints: Constraints,
    predicate: Arc<super::native::OriginalActionPredicate>,
    binding: DonationBinding,
}

impl PlannedAction {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn prepare_donation_send(
        &self,
        codec: &Codec,
        session: &Session,
        scope: &RunScope,
        mut constraints: Constraints,
        quote: &Quote,
        fresh: &DonationObservation,
        cancel: &CancellationToken,
    ) -> Result<DonationSendGuard, Error> {
        if cancel.is_cancelled() {
            return Err(unsent(Cause::Cancelled));
        }
        if !session.is_connected() {
            return Err(unsent(Cause::Disconnected));
        }
        if fresh.coin().session_nonce() != session.scope_nonce()
            || fresh.donation().session_nonce() != session.scope_nonce()
            || fresh.cursor() != fresh.donation().cursor()
        {
            return Err(unsent(Cause::ScopeChanged));
        }
        let binding = quote
            .donation_binding(self)
            .map_err(|_| unsent(Cause::ScopeChanged))?;
        let selected = crate::login::gateway::Role {
            rid: self.before.selected.rid,
            server_id: self.before.selected.server.clone(),
            name: self.before.selected.name.clone(),
            level: 0,
        };
        let started = scope.selected_start(session, &selected).map_err(unsent)?;
        binding
            .check_start(started)
            .map_err(|_| unsent(Cause::ScopeChanged))?;
        let predicate = self
            .retained_predicate(codec, fresh.donation(), fresh.coin())
            .map_err(|_| unsent(Cause::ScopeChanged))?;
        if predicate.action() != binding.action() {
            return Err(unsent(Cause::ScopeChanged));
        }
        if matches!(self.action(), Action::DonateCoin { .. }) {
            let original_floor = self.before.cursor().max(
                self.coin
                    .as_ref()
                    .ok_or_else(|| unsent(Cause::ScopeChanged))?
                    .cursor(),
            );
            constraints
                .pin_ack_window(13524, original_floor)
                .map_err(|_| unsent(Cause::ScopeChanged))?;
        }
        let preparation = DonationPreparation {
            scope: scope.clone(),
            constraints,
            predicate: Arc::new(predicate),
            binding,
        };
        session.prepare_donation_guard(preparation, cancel).await
    }
}

impl DonationPreparation {
    pub(crate) fn scope(&self) -> &RunScope {
        &self.scope
    }
    pub(crate) fn constraints(&self) -> &Constraints {
        &self.constraints
    }

    pub(crate) fn finish(
        self,
        codec: &Codec,
        native: SendGuard,
        paired: &DonationObservation,
    ) -> Result<DonationSendGuard, Cause> {
        self.binding
            .check_native(&native)
            .map_err(|_| Cause::ScopeChanged)?;
        self.predicate
            .check(codec, paired.donation(), paired.coin())
            .map_err(|_| Cause::ScopeChanged)?;
        Ok(DonationSendGuard {
            native,
            predicate: self.predicate,
            binding: self.binding,
            wire: Arc::new(OnceLock::new()),
        })
    }
}

#[derive(Clone)]
pub(crate) struct DonationSendGuard {
    native: SendGuard,
    predicate: Arc<super::native::OriginalActionPredicate>,
    binding: DonationBinding,
    wire: Arc<OnceLock<DonationWireObservation>>,
}

impl std::fmt::Debug for DonationSendGuard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DonationSendGuard")
            .finish_non_exhaustive()
    }
}

pub(crate) struct DonationWireObservation {
    paired: DonationObservation,
    native: SendGuard,
    predicate: Arc<super::native::OriginalActionPredicate>,
}

impl DonationWireObservation {
    pub(crate) fn observation(&self) -> &DonationObservation {
        &self.paired
    }
    pub(crate) fn cursor(&self) -> u64 {
        self.paired.cursor()
    }
    pub(crate) fn native_guard(&self) -> &SendGuard {
        &self.native
    }
}

impl DonationSendGuard {
    pub(crate) fn action(&self) -> &Action {
        self.binding.action()
    }
    pub(crate) fn native_guard(&self) -> &SendGuard {
        &self.native
    }
    pub(crate) fn check_quote(&self, quote: &Quote) -> Result<(), crate::economic::Error> {
        self.binding.check_quote(quote)
    }
    pub(crate) fn check_current(
        &self,
        codec: &Codec,
        native: &SendGuard,
        paired: &DonationObservation,
    ) -> Result<(), Cause> {
        if self.wire.get().is_some() {
            return Err(Cause::ScopeChanged);
        }
        self.binding
            .check_native(native)
            .map_err(|_| Cause::ScopeChanged)?;
        self.predicate
            .check(codec, paired.donation(), paired.coin())
            .map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn record_wire(
        &self,
        paired: DonationObservation,
        native: SendGuard,
    ) -> Result<(), Cause> {
        let original_wire = self.native.wire_assets().ok_or(Cause::ScopeChanged)?;
        let final_wire = native.wire_assets().ok_or(Cause::ScopeChanged)?;
        if !std::ptr::eq(original_wire, final_wire)
            || paired.cursor() < self.predicate.captured_cursor()
            || final_wire.sequence() != paired.cursor()
            || paired.donation().cursor() != paired.cursor()
            || paired.coin().session_nonce() != self.predicate.planned_coin().session_nonce()
            || paired.donation().session_nonce() != paired.coin().session_nonce()
        {
            return Err(Cause::ScopeChanged);
        }
        self.wire
            .set(DonationWireObservation {
                paired,
                native,
                predicate: Arc::clone(&self.predicate),
            })
            .map_err(|_| Cause::ScopeChanged)
    }
    pub(crate) fn wire_observation(&self) -> Option<&DonationWireObservation> {
        self.wire.get()
    }
}

// Append inside donation::send after the narrow private field/initializer additions.
impl DonationWireObservation {
    pub(crate) fn check_planned(&self, planned: &PlannedAction) -> Result<(), Cause> {
        self.predicate
            .check_planned(planned)
            .map_err(|_| Cause::ScopeChanged)
    }
}
