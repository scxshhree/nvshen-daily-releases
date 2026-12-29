//! Exact raw parent selection; child rows remain original and narrowing only disables new challenges.
use super::*;use crate::{accounts::AccountGuard,login::gateway::Role};
impl ExecutionAdmission{
 pub(crate) fn actchain_options(&self)->Result<crate::actchain::Options,String>{self.recheck_settings()?;let original=self.festivalclaim_aggregate_original()?;original.current()?;crate::actchain::Options::parse(original.tasks())}
 pub(crate) fn actchain_public_preflight(&self,guard:&AccountGuard,account:&str,channel:&str,role:&Role)->Result<(),String>{let options=self.actchain_options()?;let original=self.festivalclaim_aggregate_original()?;if options.writes()&&original.source().is_none(){return Err("一条龙执行需要已保存的工作区或旧导入来源".into());}guard.require_original(account,channel,role).map_err(|e|e.to_string())?;let custody=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;custody.check_current()?;guard.recheck().map_err(|e|e.to_string())?;original.current()?;custody.check_current()}
 pub(crate) fn bind_actchain_parent(&self,parent:crate::login::service::actchain_binding::Binding)->Result<Self,String>{parent.current()?;if self.actchain_parent.is_some()||!parent.original().same(&self.festivalclaim_aggregate_original()?)||parent.options()!=&self.actchain_options()?{return Err(crate::actchain::bad());}let mut selected=self.clone();selected.actchain_parent=Some(parent);selected.actchain_rewards_only=false;selected.actchain_current()?;Ok(selected)}
 pub(crate) fn actchain_current(&self)->Result<(),String>{if let Some(parent)=&self.actchain_parent{parent.current()?;if parent.options()!=&self.actchain_options()?{return Err(crate::actchain::bad());}}self.recheck_settings()}
 pub(crate) fn actchain_parent(&self)->Option<&crate::login::service::actchain_binding::Binding>{self.actchain_parent.as_ref()}
 pub(crate) fn actchain_rewards_only(&self)->bool{self.actchain_rewards_only}
 pub(crate) fn actchain_dispatch_plan(&self,plan:crate::dispatch_plan::Plan)->Result<crate::dispatch_plan::Plan,String>{if let Some(parent)=&self.actchain_parent{parent.current()?;let headroom=parent.options().tasks["hangji"].get("idle_headroom").map_or(Ok(2000),|v|v.as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v<=100000).ok_or_else(crate::actchain::bad))?;return plan.with_actchain_headroom(headroom);}Ok(plan)}
 pub(crate) fn actchain_stonedun_rewards_only(&self)->Result<Self,String>{self.actchain_current()?;let parent=self.actchain_parent.as_ref().ok_or_else(crate::actchain::bad)?;if parent.options().tasks["stonedun"]["clear_free"]!=true{return Err(crate::actchain::bad());}let mut selected=self.clone();selected.actchain_rewards_only=true;Ok(selected)}

 pub(crate) fn actchain_historical_pass(&self,guard:&AccountGuard,account:&str,channel:&str,role:&Role)->Result<Option<crate::legacy_admission::battlepass::PassGuard>,String>{
     self.actchain_current()?;
     guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
     let original=self.actchain_parent().ok_or_else(crate::actchain::bad)?.original();
     let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|e|e.to_string())?;
     crate::legacy_admission::battlepass::PassGuard::actchain_historical(original,&identity,role.rid,&role.server_id)
 }
}
