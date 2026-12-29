//! Child of the original SavedDispatchPlan. Same DAILY reservation, no caretaker bind.
use super::*;
use crate::care::runtime_store::daily190::DailyDispatchJoint;

impl ExecutionAdmission{
    pub(crate) fn saved_dispatch_complete_daily_v8(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&Role,joint:Arc<DailyDispatchJoint>)->Result<SavedDispatchPlan,String>{
        let step=joint.dispatch();step.original_for(guard,account,channel,role)?;
        step.require_execution_origin(self)?;joint.current(step.nonce())?;
        let binding=RoleBinding::new(account,channel,role.rid,&role.server_id)?;
        if binding.identity()!=step.identity(){return Err("Foreign complete DAILY dispatch selection".into());}
        let original = self.dispatch_plan_original()?;
        let profile = joint.profile()?;
        let plan = match profile.manual_dispatch_refresh() {
            Some(refresh) => {
                if !profile.keys().iter().any(|key| key == "dispatch") {
                    return Err("Manual daily profile did not select dispatch".into());
                }
                original.manual_daily_plan(binding.clone(), refresh)?
            }
            None => original.complete_daily_plan_v8(binding.clone(), profile)?,
        };
        joint.bind_saved_once()?;
        let entry = plan.entry();
        let saved=SavedDispatchPlan{owner:Arc::new(()),execution:self.clone(),binding,role:role.clone(),
            entry,daily:None,plan,caretaker:None,complete_v8:Some(joint)};
        saved.recheck()?;Ok(saved)
    }
}
impl SavedDispatchPlan{
    pub(crate) fn complete_daily_owner_v8(&self)->Option<&Arc<DailyDispatchJoint>>{self.complete_v8.as_ref()}
    pub(super) fn complete_daily_result_plan_v8(&self,original:&Original)->Result<Plan,String>{
        let joint = self.complete_daily_joint()?;
        match (self.entry, joint.profile()?.manual_dispatch_refresh()) {
            (Entry::ManualDaily, Some(refresh)) => original.retained_manual_daily_plan(self.binding.clone(), refresh),
            (Entry::CompleteDailyV8, None) => Ok(self.complete_daily_result_recipe_v8(original)?.into_plan()),
            _ => Err("Daily dispatch result cannot switch source".into()),
        }
    }
    fn complete_daily_joint(&self) -> Result<&DailyDispatchJoint, String> {
        if !matches!(self.entry, Entry::ManualDaily | Entry::CompleteDailyV8)
            || self.caretaker.is_some() || self.daily.is_some()
        {
            return Err("Complete DAILY dispatch cannot borrow another entry or caretaker reservation".into());
        }
        let joint=self.complete_v8.as_ref().ok_or("Complete DAILY dispatch lost its original Step range")?;
        joint.original()?;joint.dispatch().require_execution_origin(&self.execution)?;
        if self.binding.identity()!=joint.dispatch().identity(){return Err("Foreign complete DAILY dispatch result identity".into());}
        Ok(joint)
    }
    fn complete_daily_result_recipe_v8<'a>(&'a self,original:&'a Original)
        ->Result<crate::settings::dispatch_plan::CompleteDailyRecipeReplay<'a>,String>{
        original.retained_complete_daily_recipe_v8(self.binding.clone(),self.complete_daily_joint()?.profile()?)
    }
    pub(super) fn complete_daily_current_plan_v8(&self,original:&Original)->Result<Plan,String>{
        if self.entry == Entry::ManualDaily {
            let joint = self.complete_daily_joint()?;
            joint.current(joint.dispatch().nonce())?;
            let refresh = joint.profile()?.manual_dispatch_refresh()
                .ok_or("Manual daily dispatcher lost its explicit refresh choice")?;
            return original.manual_daily_plan(self.binding.clone(), refresh);
        }
        let recipe=self.complete_daily_result_recipe_v8(original)?;
        let result=recipe.plan().clone();
        let joint=self.complete_v8.as_ref().ok_or("Complete DAILY dispatch lost its original Step range")?;
        joint.current(joint.dispatch().nonce())?;
        let current=recipe.current(self.binding.clone(),joint.profile()?)?;
        if current!=result{return Err("Complete DAILY dispatch result/current recipe changed".into());}Ok(current)
    }
}
