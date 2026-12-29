//! Child of run_scope; retain its exact private guard lineage, not an evidence projection.
use super::{SendGuard, WireAssetObservation};
use crate::dispatch_execute::{Draft, ListTransition};

#[derive(Clone)]
pub(crate) struct WireBinding {
    draft: Draft,
    guard: SendGuard,
}
impl WireBinding {
    pub(crate) fn capture(draft: &Draft, guard: &SendGuard) -> Result<Self, String> {
        let context = draft.context();
        let role = context.role();
        if guard.scope.nonce != draft.nonce()
            || guard.scope.rid != role.rid
            || guard.scope.server != role.server_id
            || guard.scope.name != role.name
            || guard.scope.day != context.service_day()
            || guard.checked.time < context.native_time()
            || guard.wire_assets.get().is_some()
        {
            return Err("Dispatch wire binding belongs to another actor, role, day or attempt".into());
        }
        Ok(Self { draft:draft.clone(), guard:guard.clone() })
    }
    pub(crate) fn guard(&self) -> &SendGuard { &self.guard }
    pub(crate) fn wire_assets(&self, transition: &ListTransition) -> Result<&WireAssetObservation, String> {
        if !transition.belongs_to(&self.draft)
            || transition.nonce() != self.guard.scope.nonce
        {
            return Err("Dispatch transition is not this original guard's captured action".into());
        }
        let observation = self.guard.wire_assets()
            .ok_or("The original bound actor guard has no recorded wire assets")?;
        if observation.sequence() != transition.wire_cursor() {
            return Err("The original bound wire cursor differs from the dispatch transition".into());
        }
        Ok(observation)
    }
}

#[path = "dispatch_receipt_wire.rs"]
pub(crate) mod receipt_lineage;

#[path = "dispatch_read_wire.rs"]
mod actor_read_lineage;
