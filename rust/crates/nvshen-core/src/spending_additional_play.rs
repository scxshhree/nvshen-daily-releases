//! One original gross diamond reservation in the existing entries transaction.
use super::*;
impl Gate {
    pub(crate) fn reserve_additional_play_in(
        &self,
        db: &Transaction<'_>,
        owner: &crate::transport::additional_play_native::Owner,
    ) -> Result<(), Error> {
        owner.original().map_err(|_| Error::Changed)?;
        let amount = owner.plan().cost();
        if amount == 0
            || owner.path() != self.path
            || owner.admission().identity().map_err(|_| Error::Changed)? != self.identity
            || owner.policy().is_none_or(|policy| {
                serde_json::to_value(policy).ok() != serde_json::to_value(&self.policy).ok()
            })
        {
            return Err(Error::Changed);
        }
        let balance = i64::try_from(
            owner
                .before()
                .resources
                .total(3)
                .map_err(|_| Error::Changed)?,
        )
        .map_err(|_| Error::InvalidAmount)?;
        let amount = i64::try_from(amount).map_err(|_| Error::InvalidAmount)?;
        let day = owner.admission().day().map_err(|_| Error::InvalidDay)?;
        crate::economic::recruit::check_gate_reservation(db, self).map_err(|error| {
            if error == crate::economic::Error::Pending {
                Error::Pending
            } else {
                Error::Storage
            }
        })?;
        self.check_financial_rules_in(db, "other", amount, balance, day, self.options())?;
        let now = chrono::Utc::now().timestamp();
        db.execute(
            "INSERT INTO entries VALUES (?,?,?,?,?,NULL,0,'pending',?,?)",
            params![
                owner.id().simple().to_string(),
                self.identity,
                day,
                "other",
                amount,
                now,
                now
            ],
        )
        .map_err(|_| Error::Storage)?;
        Ok(())
    }
}
