//! Source-bound original PVP selection. Same admission and same operation only.
use super::*;
impl ExecutionAdmission {
 pub(crate) fn pvp_options(&self)->Result<crate::free_rewards::PvpOptions,String>{self.recheck_settings()?;let original=self.festivalclaim_original()?;original.current()?;let options=crate::free_rewards::PvpOptions::from_saved(&original.tasks()["pvp"])?;Ok(if self.full_approval{options.for_full_approval()}else{options})}
 pub(crate) fn pvp_child(&self,key:&'static str)->Result<Self,String>{let options=self.pvp_options()?;if self.pvp_mode.is_some()||!options.writes()||!options.keys().contains(&key){return Err("原PVP总览分类不可执行".into());}let mut selected=self.clone();selected.pvp_mode=Some(key);selected.pvp_options()?;Ok(selected)}
}
