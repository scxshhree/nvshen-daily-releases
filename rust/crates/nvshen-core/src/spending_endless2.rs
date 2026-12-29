//! Only the retained native paid owner can mint this reservation on the caller's existing transaction.
use super::*;
impl Gate {
    pub(crate) fn reserve_endless2_in(&self,db:&Transaction<'_>,owner:&crate::transport::endless2_native::EndlessOwner)->Result<(),Error> {
        owner.original().map_err(|_|Error::Changed)?;let admission=owner.admission();let plan=owner.plan();
        if plan.cost==0||owner.path()!=self.path||admission.identity().map_err(|_|Error::Changed)?!=self.identity
            ||owner.policy().is_none_or(|p|serde_json::to_value(p).ok()!=serde_json::to_value(&self.policy).ok()) {return Err(Error::Changed);}
        plan.allowed(owner.snapshot(),admission.options()).map_err(|_|Error::Changed)?;
        self.reserve_in(db,&owner.attempt().simple().to_string(),plan.category(),i64::from(plan.cost),
            i64::from(owner.snapshot().balance(plan).map_err(|_|Error::InvalidAmount)?),admission.day().map_err(|_|Error::InvalidDay)?,self.options())
    }
}
