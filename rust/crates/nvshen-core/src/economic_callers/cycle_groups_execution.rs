//! Group selection reads the complete saved original, never synthetic child rows.
use super::*;
impl ExecutionAdmission{
 pub(crate) fn cycle_groups_original(&self)->Result<crate::settings::cycle_groups::Original,String>{self.recheck_settings()?;self.origin.cycle_groups.as_ref().map(Clone::clone).map_err(Clone::clone)}
 pub(crate) fn cycle_groups_options(&self,key:&str)->Result<crate::cycle_groups::Options,String>{self.cycle_groups_original()?.options(key)}
 pub(crate) fn cycle_groups_public_preflight(&self,guard:&crate::accounts::AccountGuard,account:&str,channel:&str,role:&crate::login::gateway::Role,key:&str)->Result<(),String>{let original=self.cycle_groups_original()?;let options=original.options(key)?;if options.writes()&&original.base().source().is_none(){return Err("周期执行需要原导入来源".into());}guard.require_original(account,channel,role).map_err(|e|e.to_string())?;let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;original.current()?;custody.check_current()}
}
