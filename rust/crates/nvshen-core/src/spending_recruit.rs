//! A draw-only same-transaction debit, bound to the sealed original policy owner.
use super::*;
use crate::economic::recruit::ReservationQuote;

impl Gate {
    pub(crate) fn recruit_role_owner(
        &self,
    ) -> Result<&crate::economic::role_owner::RoleOwner,Error> {
        if self.role_owner.identity() != self.identity { return Err(Error::Changed); }
        Ok(&self.role_owner)
    }

    pub(crate) fn reserve_original_recruit_in(
        &self, db: &Transaction<'_>, path: &Path, debit_id: &str,
        quote: &ReservationQuote<'_>,
    ) -> Result<(),Error> {
        quote.validate().map_err(|_| Error::InvalidAmount)?;
        let origin = quote.policy().map_err(|_| Error::InvalidPolicy)?;
        let policy = serde_json::to_vec(&self.policy).map_err(|_| Error::InvalidPolicy)?;
        if self.path != path || self.identity != quote.identity().map_err(|_| Error::Changed)?
            || !self.recruit_role_owner()?.matches_role(quote.rid(),quote.server())
            || crate::settings::recruit_policy::digest_policy(&self.policy)
                .map_err(|_| Error::InvalidPolicy)? != origin.policy_sha256()
            || serde_json::to_vec(origin.policy()).map_err(|_| Error::InvalidPolicy)? != policy
            || server_day(quote.timestamp())? != quote.day()
        { return Err(Error::Changed); }
        let balance = quote.balance().map_err(|_| Error::InvalidAmount)?;
        if balance < 220 { return Err(Error::InvalidAmount); }
        // No unlimited/accounted override: explicit other/day/reserve apply.
        self.reserve_in(db,debit_id,"other",220,i64::from(balance),quote.day(),self.options())
    }
}
