//! Child of original spending; same financial rules, no debit reservation.
use super::*;
use crate::transport::recruit_native_read::cleanup::funding::CleanupBudgetQuote;

impl Gate {
    // Financial checks only; the economic preflight validates scope and CURRENT.
    pub(crate) fn check_original_cleanup_financial_in(&self,db:&Connection,quote:&CleanupBudgetQuote<'_>)->Result<(),Error> {
        #[cfg(test)]
        let _deep_paid_financial=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.paid-financial");
        #[cfg(test)]
        let deep_paid_policy=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.paid-policy-proof");
        let origin=quote.retained_paid_policy().map_err(|_|Error::InvalidPolicy)?.ok_or(Error::InvalidPolicy)?;
        let policy=serde_json::to_vec(&self.policy).map_err(|_|Error::InvalidPolicy)?;
        if self.path!=quote.journal_path() || self.identity!=quote.identity()
            || !self.recruit_role_owner()?.matches_role(quote.rid(),quote.server())
            || crate::settings::recruit_policy::digest_policy(&self.policy).map_err(|_|Error::InvalidPolicy)?!=origin.policy_sha256()
            || serde_json::to_vec(origin.policy()).map_err(|_|Error::InvalidPolicy)?!=policy
            || server_day(quote.timestamp().map_err(|_|Error::Changed)?)?!=quote.day().map_err(|_|Error::Changed)? {
            return Err(Error::Changed);
        }
        #[cfg(test)]
        drop(deep_paid_policy);
        #[cfg(test)]
        let _deep_paid_rules=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.financial-rules");
        self.check_financial_rules_in(db,"other",220,i64::from(quote.balance().map_err(|_|Error::Reserve)?),
            quote.day().map_err(|_|Error::Changed)?,self.options())?;
        Ok(())
    }
    #[cfg(all(test,windows))]
    pub(crate) fn recruit130_old_gate_reserve_fixture_in(&self,db:&Transaction<'_>,id:&str,amount:u32,
        balance:u32,timestamp:i64)->Result<(),Error> {
        self.reserve_in(db,id,"other",i64::from(amount),i64::from(balance),server_day(timestamp)?,self.options())
    }
}
