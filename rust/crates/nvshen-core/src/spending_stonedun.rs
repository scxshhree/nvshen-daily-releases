//! Narrow same-transaction stargod reservation; not a generic quote bypass.
use super::*;
use crate::economic::stonedun::ReservationQuote;

impl Gate {
    pub(crate) fn stonedun_role_owner(
        &self,
    ) -> Result<&crate::economic::role_owner::RoleOwner,Error> {
        if self.role_owner.identity() != self.identity { return Err(Error::Changed); }
        Ok(&self.role_owner)
    }

    pub(crate) fn reserve_original_stonedun_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        debit_id: &str,
        quote: &ReservationQuote<'_>,
    ) -> Result<(), Error> {
        quote.validate().map_err(|_| Error::InvalidAmount)?;
        let policy = serde_json::to_vec(&self.policy).map_err(|_| Error::InvalidPolicy)?;
        if self.path != path || self.identity != quote.identity().map_err(|_| Error::Changed)?
            || !self.stonedun_role_owner()?.matches_role(quote.rid(),quote.server())
            || format!("{:X}", Sha256::digest(&policy)) != quote.policy_hash()
            || server_day(quote.timestamp())? != quote.day()
        {
            return Err(Error::Changed);
        }
        let amount = quote.amount().map_err(|_| Error::InvalidAmount)?;
        let balance = quote.balance().map_err(|_| Error::InvalidAmount)?;
        if amount == 0 || balance < amount {
            return Err(Error::InvalidAmount);
        }
        self.reserve_in(
            db, debit_id, "stargod", i64::from(amount), i64::from(balance),
            quote.day(), self.options(),
        )
    }
}
