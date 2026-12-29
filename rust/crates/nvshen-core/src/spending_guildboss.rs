//! The original Actor owner is the only producer accepted by this budget path.
use super::*;
impl Gate {
    pub(crate) fn reserve_guildboss_in(
        mut self,
        scope: &crate::economic::role_owner::RoleOwner,
        db: &Transaction<'_>,
        owner: &crate::transport::guildboss::AttemptOwner,
    ) -> Result<(), Error> {
        owner.original().map_err(|_| Error::Changed)?;
        if owner.plan().action != crate::guildboss::Action::PaidSweep
            || owner.identity().map_err(|_| Error::Changed)? != self.identity
            || owner.path() != self.path
            || owner.policy().is_none_or(|p| {
                serde_json::to_value(p).ok() != serde_json::to_value(&self.policy).ok()
            })
        {
            return Err(Error::Changed);
        }
        if scope.identity() != self.identity || !scope.matches_role(owner.role().rid, &owner.role().server_id) {
            return Err(Error::Changed);
        }
        self.role_owner = scope.clone();
        self.reserve_in(
            db,
            &owner.attempt().simple().to_string(),
            "guildboss",
            20,
            i64::from(owner.balance().map_err(|_| Error::InvalidAmount)?),
            owner.day().map_err(|_| Error::InvalidDay)?,
            self.options(),
        )
    }
}
