//! The original standalone goldtouch cadence uses the existing reservation.
use super::*;
use crate::{care::runtime_store::exploration::ExplorationRole,economic_callers::ExecutionAdmission,free_rewards::{Engine,Kind,ResultSummary},run_scope::NativeClockUse,assets::SessionNonce,settings::account_source::Custody,login::lease::dispatch_read_life::LeaseWitness};
use std::sync::{Arc,Weak};
pub(crate) struct Scope{owner:Arc<ExplorationRole>,execution:ExecutionAdmission,settings:crate::settings::daily_complete::Original,guard:crate::accounts::AccountGuard,custody:Custody,account:String,channel:String,role:Role,nonce:SessionNonce,day:i64,started:i64,at:tokio::time::Instant,observer:crate::transport::Observer,cancel:CancellationToken,generation:Weak<AtomicU64>,expected_generation:u64,live:Weak<AtomicBool>,account_lease:LeaseWitness,role_lease:LeaseWitness,legacy:Vec<(String,crate::legacy_admission::Guard)>}
impl Scope{
    pub(crate) fn owner(&self)->&Arc<ExplorationRole>{&self.owner}
    pub(crate) fn nonce(&self)->SessionNonce{self.nonce}
    pub(crate) fn identity(&self)->Result<String,String>{crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server_id).map_err(|e|e.to_string())}
    pub(crate) fn original(&self)->Result<(),String>{self.owner.read_original(self.nonce)?;self.owner.require_execution(&self.execution)?;self.settings.original()?;self.guard.require_original(&self.account,&self.channel,&self.role).map_err(|e|e.to_string())?;self.custody.check_result_custody()}
    pub(crate) fn check_time(&self,at:i64)->Result<(),String>{if at<self.started||crate::spending::server_day(at).ok()!=Some(self.day){return Err("Original scheduled point-gold service day changed".into());}Ok(())}
    pub(crate) fn estimated_time(&self)->Result<i64,String>{let at=self.started.checked_add(i64::try_from(self.at.elapsed().as_secs()).map_err(|e|e.to_string())?).ok_or("Original point-gold time overflow")?;self.check_time(at)?;Ok(at)}
    pub(crate) fn current(&self)->Result<(),String>{
        self.original()?;self.owner.read_native_owner(self.nonce)?;self.execution.recheck_settings()?;self.guard.recheck().map_err(|e|e.to_string())?;self.custody.check_current()?;self.account_lease.recheck()?;self.role_lease.recheck()?;
        for(id,guard)in &self.legacy{guard.check_task(id,"goldtouch")?;}
        if self.settings.is_local_workspace(){self.settings.current()?;}
        let now=self.started.checked_add(i64::try_from(self.at.elapsed().as_secs()).map_err(|e|e.to_string())?).ok_or("Original point-gold time overflow")?;
        if self.cancel.is_cancelled()||!self.observer.is_connected()||self.generation.upgrade().is_none_or(|v|v.load(Ordering::SeqCst)!=self.expected_generation)||self.live.upgrade().is_none_or(|v|!v.load(Ordering::SeqCst))||crate::spending::server_day(now).ok()!=Some(self.day){return Err("Original scheduled point-gold owner ended".into());}Ok(())
    }
    pub(crate) fn check_actor(&self,nonce:SessionNonce,packet:Option<&crate::transport::Packet>,clock:Option<&crate::run_scope::NativeClock>)->Result<(),crate::transport::Cause>{
        self.current().map_err(|_|crate::transport::Cause::ScopeChanged)?;let packet=packet.ok_or(crate::transport::Cause::ScopeChanged)?;let codec=crate::codec::Codec::bundled().map_err(|_|crate::transport::Cause::InvalidPacket)?;let role=crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|crate::transport::Cause::InvalidPacket)?;
        if nonce!=self.nonce||packet.command!=10301||role["rid"]!=self.role.rid||role["srv_id"]!=self.role.server_id||role["name"]!=self.role.name||clock.and_then(|clock|clock.server_time()).is_some_and(|at|crate::spending::server_day(at).ok()!=Some(self.day)){return Err(crate::transport::Cause::ScopeChanged);}Ok(())
    }
}
pub(super) struct Run{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    pub(super) async fn run_periodic_gold(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,owner:Arc<ExplorationRole>)->Run{
        let mut summary=ResultSummary::failure("goldtouch","Original scheduled point-gold did not start".into());let mut started=false;let mut scope=None;let mut pending=false;
        let work=async{
            self.active(operation)?;let role=context.selected.as_ref().ok_or("Original point-gold role missing")?;let guard=context.account_guard.as_ref().ok_or("Scheduled point-gold needs saved account")?;let session=context.session.as_ref().ok_or("Original point-gold connection missing")?;
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let at=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let aliases=guard.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;let source=settings.source().ok_or("周期点金缺少原任务资料来源")?;
            let mut legacy=Vec::new();for id in aliases.identities()?{legacy.push((id.clone(),crate::legacy_admission::Guard::acquire_scheduled_gold(&settings,id)?));}
            owner.start_actor(execution,guard,&context.account,context.channel.id(),role,session.scope_nonce(),at)?;started=true;
            let held=Arc::new(Scope{owner:owner.clone(),execution:execution.clone(),settings:settings.clone(),guard:guard.clone(),custody:guard.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?,account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),nonce:session.scope_nonce(),day:crate::spending::server_day(at).map_err(|e|e.to_string())?,started:at,at:tokio::time::Instant::now(),observer:session.observer(),cancel:operation.cancel.clone(),generation:Arc::downgrade(&self.generation),expected_generation:operation.generation,live:Arc::downgrade(&operation.festivalclaim_live),account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease:context.role_lease.as_ref().ok_or("Original point-gold role lease missing")?.dispatch_role_witness(role.rid,&role.server_id)?,legacy});held.current()?;
            session.periodic_gold_scope(Some(held.clone())).await.map_err(|e|e.to_string())?;scope=Some(held.clone());
            let journal=crate::receipts::Journal::new(&execution.reward_admission().journal_path).with_role_aliases(aliases)?.with_helper_source(Some(source))?.with_guildsecret_cross(Some(source))?;let id=held.identity()?;
            let engine=Engine::new(session,&journal,&id,&operation.cancel)?;let(result,facts)=engine.point_gold_caretaker(held.clone(),role).await;summary=result;
            let facts=facts?;facts.require_scope(&held)?;pending=!facts.complete();owner.report_pointgold(&held,&facts)?;Ok::<(),String>(())
        }.await;
        if let Some(scope)=scope{if let Some(session)=&context.session{if session.periodic_gold_scope(None).await.is_err(){pending=true;}}drop(scope);}
        if let Err(reason)=work{pending=true;summary.kind=Kind::Pending;summary.remaining_rewards=summary.remaining_rewards.max(1);summary.detail=reason;if started{if let Some(session)=&context.session{let _=owner.report_actor_failure(session.scope_nonce());}}else{let _=owner.finish_before_actor(false);}}
        if pending{summary.kind=Kind::Pending;summary.remaining_rewards=summary.remaining_rewards.max(1);}
        Run{halt:pending,incomplete:pending,summary}
    }
}
