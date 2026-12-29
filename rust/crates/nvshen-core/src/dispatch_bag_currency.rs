//! Child of assets::diamond_history::dispatch_execute_diamonds; no new wallet.
use super::*;
use crate::transport::dispatch_bag_native::{BagObservation, BagWire};

impl DispatchDiamonds {
    pub(crate) fn check_dispatch_bag_window(
        &self, transition: &ListTransition, wire: &BagWire, after: &BagObservation,
    ) -> Result<(), DiamondHistoryError> {
        if !self.belongs_to(transition) || self.before != *wire.currency()
            || self.after != *after.currency()
            || self.before.cursor() != wire.cursor()
            || self.after.cursor() != after.cursor()
            || self.after.values().is_none_or(|values|
                values.full_baseline().sequence() <= after.end_cursor())
        {
            return Err(DiamondHistoryError::Foreign);
        }
        let expected = transition.draft().configured_diamonds();
        if self.amount() != expected
            || transition.draft().kind() != crate::dispatch_execute::ActionKind::DiamondRefresh30
                && self.amount() != 0
        {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(())
    }
}
