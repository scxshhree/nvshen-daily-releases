//! Child of original run_scope::dispatch_execute_wire, exposing no new mutation authority.
use super::*;

impl WireBinding {
    pub(crate) fn read_recorded_cursor(&self, draft: &Draft) -> Result<u64, String> {
        if !self.draft.same(draft) || self.guard.scope.nonce != draft.nonce()
            || self.guard.scope.day != draft.context().service_day()
        {
            return Err("The post-ACK read belongs to another original wire binding".into());
        }
        let observation = self.guard.wire_assets()
            .ok_or("The original wire-assets OnceLock has not been recorded")?;
        if observation.snapshot().is_none_or(|snapshot|
            snapshot.data.is_none() || snapshot.data != draft.context().assets().data)
        {
            return Err("The original wire-assets baseline differs from the read capture".into());
        }
        Ok(observation.sequence())
    }

    pub(crate) fn read_same_lineage(&self, other: &Self) -> bool {
        self.draft.same(&other.draft)
            && std::sync::Arc::ptr_eq(&self.guard.wire_assets, &other.guard.wire_assets)
    }
}
