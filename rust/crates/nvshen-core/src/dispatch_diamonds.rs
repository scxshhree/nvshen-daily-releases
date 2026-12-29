//! Child of assets::diamond_history; reuses its original tracker and exact chain checker.
use super::{compare, DiamondChanges, DiamondHistoryError, DiamondSnapshot};
use crate::dispatch_execute::{ActionKind, ListTransition};
use serde_json::{json, Value};

/// Observed currency changes only; this is not a spending::Debit or its confirmation.
pub(crate) struct DispatchDiamonds {
    transition: ListTransition,
    before: DiamondSnapshot,
    after: DiamondSnapshot,
    gold_before: u32,
    gold_after: u32, red_before: u32, red_after: u32,
}
impl DispatchDiamonds {
    pub(crate) fn observe(
        transition: &ListTransition,
        before: &DiamondSnapshot,
        after: &DiamondSnapshot,
    ) -> Result<Self, DiamondHistoryError> {
        let draft = transition.draft();
        let context = draft.context();
        let original = context.assets().data.as_ref().ok_or(DiamondHistoryError::Baseline)?;
        let original_gold = original.get("gold").and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()).ok_or(DiamondHistoryError::Baseline)?;
        let original_red = original.get("red_gold").and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()).ok_or(DiamondHistoryError::Baseline)?;
        if before.session_nonce() != transition.nonce()
            || before.cursor() < context.orders().sequence()
            || before.cursor() > transition.wire_cursor()
            || after.cursor() < transition.after_cursor()
        {
            return Err(DiamondHistoryError::Window);
        }
        let observed = compare(before, transition.ack_cursor(), after)?;
        if observed.before.gold() != original_gold || observed.before.red_gold() != original_red {
            return Err(DiamondHistoryError::Amounts);
        }
        for event in after.history_since(before)? {
            if event.observation.sequence() <= transition.wire_cursor()
                && event.before != event.after
            {
                return Err(DiamondHistoryError::Amounts);
            }
        }
        let expected = if draft.kind() == ActionKind::DiamondRefresh30 {
            DiamondChanges { gold_decrease: 30, ..DiamondChanges::default() }
        } else {
            DiamondChanges::default()
        };
        let total_before = u64::from(observed.before.gold()) + u64::from(observed.before.red_gold()); let total_after = u64::from(observed.after.gold()) + u64::from(observed.after.red_gold()); let valid_changes = if draft.kind() == ActionKind::DiamondRefresh30 { observed.changes.gold_increase == 0 && observed.changes.red_gold_increase == 0 && observed.changes.gold_decrease.checked_add(observed.changes.red_gold_decrease) == Some(u64::from(draft.configured_diamonds())) } else { observed.changes == expected }; if !valid_changes || total_before.checked_sub(u64::from(draft.configured_diamonds())) != Some(total_after)
            || false
                && false
            || false
        {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(Self {
            transition: transition.clone(), before: before.clone(), after: after.clone(),
            gold_before: observed.before.gold(), gold_after: observed.after.gold(), red_before: observed.before.red_gold(), red_after: observed.after.red_gold(),
        })
    }
    pub(crate) fn amount(&self) -> u32 { (self.gold_before - self.gold_after) + (self.red_before - self.red_after) }
    pub(crate) fn belongs_to(&self, transition: &ListTransition) -> bool {
        self.transition.same(transition)
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"dispatch-original-diamond-history","goldBefore":self.gold_before,
            "goldAfter":self.gold_after,"observedDiamonds":self.amount(),
            "beforeCursor":self.before.cursor(),"wireCursor":self.transition.wire_cursor(),
            "ackCursor":self.transition.ack_cursor(),"afterCursor":self.after.cursor(),
            "redGoldUnchanged":self.red_before == self.red_after,"financialDebitConfirmed":false,
            "durableReceiptConfirmed":false,"grantsReplay":false})
    }
}

#[cfg(test)]
#[path = "dispatch_diamonds_tests.rs"]
mod tests;

#[path = "dispatch_bag_currency.rs"]
mod bag_window;
