//! The retained shop_purchase owner reserves all selected categories in one transaction.
use super::*;
impl Gate {
    pub(crate) fn reserve_shop_purchase_in(
        &self,
        db: &Transaction<'_>,
        owner: &crate::transport::shop_purchase_native::ShopPurchaseOwner,
    ) -> Result<(), Error> {
        owner.original().map_err(|_| Error::Changed)?;
        let admission = owner.admission();
        let plan = owner.plan();
        if plan.total == 0
            || owner.path() != self.path
            || admission.identity().map_err(|_| Error::Changed)? != self.identity
            || owner.policy().is_none_or(|p| {
                serde_json::to_value(p).ok() != serde_json::to_value(&self.policy).ok()
            })
        {
            return Err(Error::Changed);
        }
        plan.allowed(owner.snapshot(), admission.options())
            .map_err(|_| Error::Changed)?;
        let balance = i64::from(
            owner
                .snapshot()
                .balance()
                .map_err(|_| Error::InvalidAmount)?,
        );
        let day = admission.day().map_err(|_| Error::InvalidDay)?;
        let total = i64::from(plan.total);
        if !self.full_approval && balance
            .checked_sub(total)
            .is_none_or(|left| left < self.policy.reserve as i64)
        {
            return Err(Error::Reserve);
        }
        // Validate the original complete entries schema and every foreign role
        // before inserting any own category. Never exempt a foreign pending row.
        if !self.full_approval {
            crate::economic::recruit::check_gate_reservation(db, self).map_err(|e| {
                if e == crate::economic::Error::Pending {
                    Error::Pending
                } else {
                    Error::Storage
                }
            })?;
        }
        for (category, amount) in &plan.cost {
            self.check_financial_rules_in(
                db,
                category,
                i64::from(*amount),
                balance,
                day,
                self.options(),
            )?;
        }
        let existing:i64=db.query_row("SELECT COALESCE(SUM(spent),0) FROM entries WHERE identity=? AND day=? AND state IN ('confirmed','accounted')",
            params![self.identity,day],|row|row.get(0)).map_err(|_|Error::Storage)?;
        if !self.full_approval && existing
            .checked_add(total)
            .is_none_or(|amount| amount < 0 || amount as u64 > self.policy.day_limit)
        {
            return Err(Error::Limit);
        }
        let now = chrono::Utc::now().timestamp();
        for (category, amount) in &plan.cost {
            let id = format!("{}-{category}", owner.attempt().simple());
            db.execute(
                "INSERT INTO entries VALUES (?,?,?,?,?,NULL,0,'pending',?,?)",
                params![id, self.identity, day, category, amount, now, now],
            )
            .map_err(|_| Error::Storage)?;
        }
        Ok(())
    }
}
