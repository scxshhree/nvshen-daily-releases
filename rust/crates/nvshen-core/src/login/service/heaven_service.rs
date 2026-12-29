//! Saved account/manual and typed DAILY share the actual sealed Heaven producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
use std::sync::Arc;
pub(super) struct HeavenTaskRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,pub(crate) facts:Option<DailyHeavenFacts>}
enum Proof{Native(crate::transport::heaven_native::NativeDailyHeavenFacts),BeforeActor{step:Arc<crate::daily_complete::DailyStep>,original:crate::settings::heaven::Original,
    guard:crate::accounts::AccountGuard,account:String,channel:String,role:Role,reason:String,at:i64}}
pub(crate) struct DailyHeavenFacts{proof:Proof}
impl DailyHeavenFacts{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{match &self.proof{Proof::Native(f)=>f.require_step(step),
        Proof::BeforeActor{step:held,original,guard,account,channel,role,reason,at}=>{if !held.same(step)||step.key()!="heaven"||reason.is_empty(){return Err("Foreign original Heaven preflight failure".into());}
            step.original_for(guard,account,channel,role)?;step.read_original(step.nonce())?;original.original()?;if step.original_parameters()?!=original.options(){return Err("Original Heaven DAILY before-actor row differs".into());}crate::heaven::Options::replay(original.options(),Some(step.parameters()?))?;step.check_native_time(*at)}}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match &self.proof{Proof::Native(f)=>f.recheck_original(),Proof::BeforeActor{step,..}=>self.require_step(step)}}
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{Proof::Native(f)=>f.recorded_at(),Proof::BeforeActor{at,..}=>*at}}
    pub(crate) fn pending(&self)->bool{match &self.proof{Proof::Native(f)=>f.pending(),Proof::BeforeActor{..}=>false}}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{match &self.proof{Proof::Native(f)=>f.outcome(),Proof::BeforeActor{..}=>crate::daily_complete::StepDisposition::ReadFailed}}
}
impl LoginService{
    #[inline(never)]
    pub(super) fn heaven_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=HeavenTaskRun>+Send+'a>>{
        Box::pin(self.run_heaven_route_context(context,operation,execution,None,crate::heaven::Route::Heaven))}
    #[inline(never)]
    pub(super) fn heaven_task_daily_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<crate::daily_complete::DailyStep>)->std::pin::Pin<Box<dyn std::future::Future<Output=HeavenTaskRun>+Send+'a>>{
        Box::pin(self.run_heaven_route_context(context,operation,execution,Some(step),crate::heaven::Route::Heaven))}
    #[inline(never)]
    pub(super) fn heavenruins_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=HeavenTaskRun>+Send+'a>>{Box::pin(self.run_heaven_route_context(context,operation,execution,None,crate::heaven::Route::Ruins))}
    async fn run_heaven_route_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>,route:crate::heaven::Route)->HeavenTaskRun{

        let mut result=ResultSummary {task:route.key(),kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut pending=false;let mut dry=false;let mut facts=None;let mut before_actor=true;let mut counts=(0,0,0,0);
        let work=async{
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("天界副本原始连接缺失")?;let role=context.selected.as_ref().ok_or("天界副本原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("天界副本需要原始已保存账号")?;
            if let Some(step)=&daily{execution.heaven_daily_preflight(guard,&context.account,context.channel.id(),role,step)?;}else{execution.heaven_route_preflight(route,guard,&context.account,context.channel.id(),role)?;}
            let original=execution.heaven_original_for(route)?;let options=if let Some(step)=&daily{if step.key()!="heaven"||step.original_parameters()?!=original.options(){return Err("Original Heaven DAILY row differs".into());}
                step.original_for(guard,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;crate::heaven::Options::replay(original.options(),Some(step.parameters()?))?}else{execution.heaven_options_for(route)?};dry=options.dry;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if options.writes(){let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.heaven_pending().map_err(|e|e.to_string())?{pending=true;return Err("天界副本原生尝试待核实，未查询或重发".into());}}
            // Wait for the asset half of the role reply before the Heaven
            // actor starts collecting its own isolated query windows.
            let role_before=session.native_role_sequence();
            let _=session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let assets=session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10302,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let role_after=session.native_role_sequence();
            if !(role_before<role_after&&role_after<assets.sequence){return Err("天界副本角色读取不完整".into());}
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;let scope=RunScope::from_native(session,role,now,&clock)?;let constraints=Constraints::role_day();
            // HeavenAdmission retains and checks the same typed daily step.
            // Keep its clock scope independent of the redundant disk check.
            let admission=self.bind_heaven_route(context,operation,execution,&scope,&clock,&constraints,daily.clone(),route)?;before_actor=false;
            let mut report=match session.run_heaven(admission.clone(),&operation.cancel).await{Ok(report)=>report,Err(error)=>{if error.outcome==crate::transport::Outcome::NotSent{before_actor=true;}else{pending=true;}return Err(error.to_string());}};
            counts=(report.claims,report.progress_claims,report.draws,report.sweeps);result.done=report.used as usize;pending=report.pending;
            facts=report.daily.take().map(|native|DailyHeavenFacts{proof:Proof::Native(native)});
            result.evidence.push(json!({"kind":"heaven-native-full-owner-v1","route":route.key(),"claims":counts.0,"progressClaims":counts.1,"draws":counts.2,"sweeps":counts.3,
                "modeResult":{"claims":counts.0,"progressClaims":counts.1,"draws":counts.2,"sweeps":counts.3},"nativeFacts":report.facts,"lastState":report.last,"pending":pending,"interruptedCommand":report.interrupted_command,"source":admission.evidence().ok(),"grantsReplay":false}));
            if let Some(reason)=report.stopped{return Err(reason);}if pending{return Err("天界副本尝试待核实，未继续".into());}admission.current()?;self.active(operation)?;Ok::<(),String>(())
        }.await;
        if let(Some(step),Err(reason))=(&daily,&work){if before_actor&&!pending{if let(Ok(original),Some(guard),Some(role))=(execution.heaven_original(),context.account_guard.as_ref(),context.selected.as_ref()){
            let failure=DailyHeavenFacts{proof:Proof::BeforeActor{step:step.clone(),original,guard:guard.clone(),account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),reason:reason.clone(),at:step.started_at()}};
            if failure.require_step(step).is_ok(){facts=Some(failure);}}}}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);result.kind=if pending{Kind::Pending}else if work.is_err(){Kind::Failed}else if dry{Kind::Queried}else if result.done==0{Kind::Ready}else{Kind::Completed};
        result.detail=match work{Ok(())=>format!("天界副本确认章节奖{}、祈祷进度奖{}、免费祈祷{}、扫荡{}",counts.0,counts.1,counts.2,counts.3),Err(reason)=>format!("天界副本确认章节奖{}、祈祷进度奖{}、免费祈祷{}、扫荡{}；{reason}",counts.0,counts.1,counts.2,counts.3)};
        result.observations.push(Observation{label:route.label().into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        if route==crate::heaven::Route::Ruins{result.detail=result.detail.replace("天界副本",route.label());}
        HeavenTaskRun{summary:result,halt:incomplete,incomplete,facts}
    }
}
