//! Saved account/manual and typed DAILY share the actual sealed Endless producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
use std::sync::Arc;
pub(super) struct EndlessTaskRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,pub(crate) facts:Option<DailyEndlessFacts>}
enum Proof{Native(crate::transport::endless2_native::NativeDailyEndlessFacts),BeforeActor{step:Arc<crate::daily_complete::DailyStep>,original:crate::settings::endless2::Original,
    guard:crate::accounts::AccountGuard,account:String,channel:String,role:Role,reason:String,at:i64}}
pub(crate) struct DailyEndlessFacts{proof:Proof}
impl DailyEndlessFacts{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{match &self.proof{Proof::Native(f)=>f.require_step(step),
        Proof::BeforeActor{step:held,original,guard,account,channel,role,reason,at}=>{if !held.same(step)||step.key()!="endless2"||reason.is_empty(){return Err("Foreign original Endless preflight failure".into());}
            step.original_for(guard,account,channel,role)?;step.read_original(step.nonce())?;original.original()?;if step.original_parameters()?!=original.options(){return Err("Original Endless DAILY before-actor row differs".into());}crate::endless2::Options::replay(original.options(),Some(step.parameters()?))?;step.check_native_time(*at)}}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match &self.proof{Proof::Native(f)=>f.recheck_original(),Proof::BeforeActor{step,..}=>self.require_step(step)}}
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{Proof::Native(f)=>f.recorded_at(),Proof::BeforeActor{at,..}=>*at}}
    pub(crate) fn pending(&self)->bool{match &self.proof{Proof::Native(f)=>f.pending(),Proof::BeforeActor{..}=>false}}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{match &self.proof{Proof::Native(f)=>f.outcome(),Proof::BeforeActor{..}=>crate::daily_complete::StepDisposition::ReadFailed}}
}
impl LoginService{
    #[inline(never)]
    pub(super) fn endless2_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)->std::pin::Pin<Box<dyn std::future::Future<Output=EndlessTaskRun>+Send+'a>>{
        Box::pin(self.run_endless2_context(context,operation,execution,None))}
    #[inline(never)]
    pub(super) fn endless2_task_daily_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<crate::daily_complete::DailyStep>)->std::pin::Pin<Box<dyn std::future::Future<Output=EndlessTaskRun>+Send+'a>>{
        Box::pin(self.run_endless2_context(context,operation,execution,Some(step)))}
    async fn run_endless2_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>)->EndlessTaskRun{
        let mut result=ResultSummary{task:"endless2",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:Vec::new(),observations:Vec::new()};let mut pending=false;let mut dry=false;let mut facts=None;let mut before_actor=true;let mut counts=(0,0);
        let mut skipped=None;
        let work=async{
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("無盡試煉原始连接缺失")?;let role=context.selected.as_ref().ok_or("無盡試煉原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("無盡試煉需要原始已保存账号")?;
            if let Some(step)=&daily{execution.endless2_daily_preflight(guard,&context.account,context.channel.id(),role,step)?;}else{execution.endless2_public_preflight(guard,&context.account,context.channel.id(),role)?;}
            let original=execution.endless2_original()?;let options=if let Some(step)=&daily{if step.key()!="endless2"||step.original_parameters()?!=original.options(){return Err("Original Endless DAILY row differs".into());}
                step.original_for(guard,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;crate::endless2::Options::replay(original.options(),Some(step.parameters()?))?}else{execution.endless2_options()?};dry=options.dry;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if options.writes(){let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.endless2_pending().map_err(|e|e.to_string())?{pending=true;return Err("無盡試煉原生尝试待核实，未查询或重发".into());}}
            // Capture the original task-specific legacy owner before even the
            // first role/clock read, and retain that exact owner into admission.
            let legacy=if options.writes(){
                Some(Arc::new(crate::legacy_admission::endless2::EndlessGuard::capture(&original,&identity)?))
            }else{None};
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;let scope=RunScope::from_native(session,role,now,&clock)?;let constraints=Constraints::role_day();
            if let Some(step)=&daily{constraints.hold_complete_daily(step.clone())?;}
            let admission=self.bind_endless2(context,operation,execution,&scope,&clock,&constraints,daily.clone(),legacy)?;before_actor=false;
            let mut report=match session.run_endless2(admission.clone(),&operation.cancel).await{Ok(report)=>report,Err(error)=>{if error.outcome==crate::transport::Outcome::NotSent{before_actor=true;}else{pending=true;}return Err(error.to_string());}};
            counts=(report.participations,report.settlements);result.done=report.used as usize;pending=report.pending;
            facts=report.daily.take().map(|native|DailyEndlessFacts{proof:Proof::Native(native)});
            result.evidence.push(json!({"kind":"endless2-native-full-owner-v1","participations":counts.0,"settlements":counts.1,
                "modeResult":{"participations":counts.0,"settlements":counts.1},"nativeFacts":report.facts,"lastState":report.last,"pending":pending,"source":admission.evidence().ok(),"grantsReplay":false}));
            if pending{return Err(report.stopped.unwrap_or_else(||"無盡試煉尝试待核实，未继续".into()));}
            if let Some(reason)=report.stopped{
                if !(execution.endless2_is_lobby()&&report.rotation_closed){return Err(reason);}
                skipped=Some(reason);
            }
            admission.current()?;self.active(operation)?;Ok::<(),String>(())
        }.await;
        if let(Some(step),Err(reason))=(&daily,&work){if before_actor&&!pending{if let(Ok(original),Some(guard),Some(role))=(execution.endless2_original(),context.account_guard.as_ref(),context.selected.as_ref()){
            let failure=DailyEndlessFacts{proof:Proof::BeforeActor{step:step.clone(),original,guard:guard.clone(),account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),reason:reason.clone(),at:step.started_at()}};
            if failure.require_step(step).is_ok(){facts=Some(failure);}}}}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);result.kind=if pending{Kind::Pending}else if work.is_err(){Kind::Failed}else if skipped.is_some(){Kind::Skipped}else if dry{Kind::Queried}else if result.done==0{Kind::Ready}else{Kind::Completed};
        result.detail=match work{Ok(())=>skipped.unwrap_or_else(||format!("無盡試煉确认日常参与{}、完整结算{}",counts.0,counts.1)),Err(reason)=>format!("無盡試煉确认日常参与{}、完整结算{}；{reason}",counts.0,counts.1)};
        result.observations.push(Observation{label:"無盡試煉".into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        EndlessTaskRun{summary:result,halt:incomplete,incomplete,facts}
    }
}
