//! Exact same-tracker currency history for one sealed quick-battle send.
use super::*;
use crate::quickbattle::{Mode, Wallet, PAID_COST};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredCost {
    pub(crate) before: Wallet,
    pub(crate) after: Wallet,
    pub(crate) before_cursor: u64,
    pub(crate) wire_cursor: u64,
    pub(crate) ack_cursor: u64,
    pub(crate) after_cursor: u64,
    pub(crate) before_full: u64,
    pub(crate) after_full: u64,
    pub(crate) gold_decrease: u64,
    pub(crate) gold_increase: u64,
    pub(crate) red_decrease: u64,
    pub(crate) red_increase: u64,
}
impl StoredCost {
    pub(crate) fn validate(&self, mode: Mode) -> Result<(), DiamondHistoryError> {
        if self.before_full == 0
            || self.before_full > self.before_cursor
            || self.before_cursor > self.wire_cursor
            || self.wire_cursor >= self.ack_cursor
            || self.ack_cursor >= self.after_full
            || self.after_full > self.after_cursor
            || self.before.confirms(&self.after, mode).is_err()
            || self.gold_decrease != u64::from(mode.cost())
            || self.red_decrease != 0
            || mode == Mode::Paid50 && (self.gold_increase != 0 || self.red_increase != 0)
            || u64::from(self.before.gold)
                .checked_add(self.gold_increase)
                .and_then(|n| n.checked_sub(self.gold_decrease))
                != Some(u64::from(self.after.gold))
            || u64::from(self.before.red_gold)
                .checked_add(self.red_increase)
                .and_then(|n| n.checked_sub(self.red_decrease))
                != Some(u64::from(self.after.red_gold))
        {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(())
    }
}

pub(crate) struct CostProof {
    stored: StoredCost,
}
impl CostProof {
    pub(crate) fn observe(
        before: &DiamondSnapshot,
        wire: u64,
        ack: u64,
        after: &DiamondSnapshot,
        mode: Mode,
    ) -> Result<Self, DiamondHistoryError> {
        let window = compare(before, ack, after)?;
        if before.cursor() > wire || wire >= ack {
            return Err(DiamondHistoryError::Window);
        }
        for event in after.history_since(before)? {
            if event.observation.sequence() <= wire && event.before != event.after {
                return Err(DiamondHistoryError::Chain);
            }
        }
        let stored = StoredCost {
            before: Wallet {
                gold: window.before.gold,
                red_gold: window.before.red_gold,
            },
            after: Wallet {
                gold: window.after.gold,
                red_gold: window.after.red_gold,
            },
            before_cursor: before.cursor(),
            wire_cursor: wire,
            ack_cursor: ack,
            after_cursor: after.cursor(),
            before_full: window.original_baseline.sequence(),
            after_full: window.after_baseline.sequence(),
            gold_decrease: window.changes.gold_decrease(),
            gold_increase: window.changes.gold_increase(),
            red_decrease: window.changes.red_gold_decrease(),
            red_increase: window.changes.red_gold_increase(),
        };
        stored.validate(mode)?;
        if mode == Mode::Paid50 && stored.gold_decrease != u64::from(PAID_COST) {
            return Err(DiamondHistoryError::Amounts);
        }
        Ok(Self { stored })
    }
    pub(crate) fn stored(&self) -> &StoredCost {
        &self.stored
    }
}
