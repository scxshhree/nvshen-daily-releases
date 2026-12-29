//! Version eight is additive. Old seven selections and their replay stay fixed.
use super::*;
use crate::daily_complete::{Coverage,PlannerOriginal};
impl Ledger {
    pub(crate) fn plan_native_complete_v8(&self,accounts:&[Summary],settings:&Value,server_now:i64,original:&crate::settings::daily_complete::Original)->Result<Option<Plan>>{
        let checked=care::validate(settings)?;original.current()?;
        if care::validate(original.care())?!=checked{return Err("完整日常care方案与原protected来源不同".into());}
        let mut fences=BTreeMap::new();let mut historical=BTreeMap::new();for account in selected_accounts(accounts)?{
            let row=self.row(&account.identity);let blocked=row.get("daily_finalization_blocked").map_or(Ok(false),|value|value.as_bool().ok_or_else(invalid))?;
            let rows=serde_json::from_value::<BTreeMap<String,String>>(row.get("daily_blocked").cloned().unwrap_or_else(||json!({}))).map_err(|_|invalid())?;
            historical.insert(account.identity.clone(),rows);
            fences.insert(account.identity,blocked);
        }
        let input=PlannerOriginal::capture(original,fences,historical)?;let coverage=Coverage::capture()?;
        let plan=self.plan_complete_v8_mode(accounts,settings,server_now,input,coverage)?;original.current()?;Ok(plan)
    }
    fn plan_complete_v8_mode(&self,accounts:&[Summary],settings:&Value,at:i64,input:PlannerOriginal,coverage:Coverage)->Result<Option<Plan>>{
        input.validate()?;input.check_replay_inputs(&self.value["roles"],accounts,settings)?;coverage.validate()?;
        let mode=Some(native202::Selection202::NativeCompleteDailyV8{coverage});let mut plan=self.plan_inner(accounts,settings,at,mode)?;
        if let Some(plan)=&mut plan{plan.witness=Some(Witness{accounts:accounts.to_vec(),settings:settings.clone(),at,selection202:mode,daily_v8:Some(input)});}
        Ok(plan)
    }
}
impl Witness {
    pub(in crate::care) fn replay_complete_v8(&self,before:&Ledger,coverage:Coverage)->Result<Option<Plan>>{
        let input=self.daily_v8.as_ref().ok_or_else(invalid)?;input.validate()?;
        before.plan_complete_v8_mode(&self.accounts,&self.settings,self.at,input.clone(),coverage)
    }
}
impl Plan {
    pub(crate) fn native_complete_v8(&self)->Result<bool>{Ok(matches!(self.witness()?.selection202,Some(native202::Selection202::NativeCompleteDailyV8{..})))}
    pub(crate) fn complete_profile_v8(&self,identity:&str)->Result<crate::daily_complete::profile::Profile>{
        if self.kind!="daily"||!self.native_complete_v8()?{return Err(invalid());}
        let original=self.witness()?.daily_v8.as_ref().ok_or_else(invalid)?;let account=self.accounts.iter().find(|row|row.identity==identity).ok_or_else(invalid)?;
        let excluded=self.daily_excluded.get(&account.account).ok_or_else(invalid)?;let retry=self.daily_retry.get(&account.account).ok_or_else(invalid)?;
        original.profile(&self.settings,identity,excluded,retry.as_deref())
    }
    pub(crate) fn complete_original_v8(&self,original:&crate::settings::daily_complete::Original)->Result<()>{
        if !self.native_complete_v8()?{return Err(invalid());}self.witness()?.daily_v8.as_ref().ok_or_else(invalid)?.require(original)
    }
}

#[cfg(all(test,windows))]
#[path="planner_daily_v8_tests.rs"]
mod tests;
