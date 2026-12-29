//! Only the exact retained manual buy owner may reserve the original guild budget.
use super::*;
impl Gate {
    pub(crate) fn reserve_guild_modes_in(
        &self,
        db: &Transaction<'_>,
        owner: &crate::transport::guild_modes_native::GuildModesOwner,
    ) -> Result<(), Error> {
        owner.original().map_err(|_| Error::Changed)?;
        let admission = owner.admission();
        let plan = owner.plan();
        if !matches!(plan.quote.kind.as_str(), "race_buy" | "race_real_buy")
            || plan.total == 0
            || owner.path() != self.path
            || admission.identity().map_err(|_| Error::Changed)? != self.identity
            || owner.policy().is_none_or(|policy| {
                serde_json::to_value(policy).ok() != serde_json::to_value(&self.policy).ok()
            })
        {
            return Err(Error::Changed);
        }
        plan.allowed(owner.snapshot(), admission.options())
            .map_err(|_| Error::Changed)?;
        self.reserve_in(
            db,
            &format!("{}-guildboss", owner.attempt().simple()),
            "guildboss",
            i64::from(plan.total),
            i64::from(
                owner
                    .snapshot()
                    .balance()
                    .map_err(|_| Error::InvalidAmount)?,
            ),
            admission.day().map_err(|_| Error::InvalidDay)?,
            self.options(),
        )
    }
}
