//! Saved account/manual and typed DAILY use the same actual Guildsecret producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
use std::sync::Arc;
pub(super) struct GuildsecretTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,
    pub(crate) facts:Option<DailyGuildsecretFacts>}
enum GuildsecretFactProof{Native(crate::transport::guildsecret_native::NativeDailyGuildsecretFacts),BeforeActor{step:Arc<crate::daily_complete::DailyStep>,
    original:crate::settings::guildsecret::Original,guard:crate::accounts::AccountGuard,account:String,channel:String,role:Role,reason:String,at:i64}}
pub(crate) struct DailyGuildsecretFacts{proof:GuildsecretFactProof}
impl DailyGuildsecretFacts{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{match &self.proof{
        GuildsecretFactProof::Native(facts)=>facts.require_step(step),
        GuildsecretFactProof::BeforeActor{step:held,original,guard,account,channel,role,reason,at}=>{
            if !held.same(step)||step.key()!="guildsecret"||reason.is_empty(){return Err("Foreign original Guildsecret preflight failure".into());}
            step.original_for(guard,account,channel,role)?;step.read_original(step.nonce())?;original.original()?;if step.original_parameters()?!=original.options(){return Err("Original Guildsecret before-actor row differs".into());}crate::guildsecret::Options::replay(original.options(),Some(step.parameters()?))?;step.check_native_time(*at)
        },}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match &self.proof{GuildsecretFactProof::Native(f)=>f.recheck_original(),GuildsecretFactProof::BeforeActor{step,..}=>self.require_step(step)}}
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{GuildsecretFactProof::Native(f)=>f.recorded_at(),GuildsecretFactProof::BeforeActor{at,..}=>*at}}
    pub(crate) fn pending(&self)->bool{match &self.proof{GuildsecretFactProof::Native(f)=>f.pending(),GuildsecretFactProof::BeforeActor{..}=>false}}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{match &self.proof{GuildsecretFactProof::Native(f)=>f.outcome(),GuildsecretFactProof::BeforeActor{..}=>crate::daily_complete::StepDisposition::ReadFailed}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn guildsecret_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=GuildsecretTaskRun>+Send+'a>> {Box::pin(self.run_guildsecret_context(context,operation,execution,None))}
    #[inline(never)]
    pub(super) fn guildsecret_task_daily_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<crate::daily_complete::DailyStep>)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=GuildsecretTaskRun>+Send+'a>> {Box::pin(self.run_guildsecret_context(context,operation,execution,Some(step)))}
    async fn run_guildsecret_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>)->GuildsecretTaskRun {
        let mut result=ResultSummary{task:"guildsecret",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut pending=false;let mut dry=false;let mut facts=None;let mut fights=0;let mut claims=0;let mut sweeps=0;let mut opens=0;let mut before_actor=true;
        let work=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("公會秘境原始连接缺失")?;
            let role=context.selected.as_ref().ok_or("公會秘境原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("公會秘境需要原始已保存账号")?;
            if let Some(step)=&daily{execution.guildsecret_daily_preflight(guard,&context.account,context.channel.id(),role,step)?;}else{execution.guildsecret_public_preflight(guard,&context.account,context.channel.id(),role)?;}
            let original=execution.guildsecret_original()?;let options=if let Some(step)=&daily {
                if !step.native_qualified()?||step.key()!="guildsecret"||step.original_parameters()?!=original.options(){return Err("Original Guildsecret DAILY settings row differs".into());}
                step.original_for(guard,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;
                crate::guildsecret::Options::replay(original.options(),Some(step.parameters()?))?
            }else{execution.guildsecret_options()?};dry=options.dry;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if options.writes(){let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.guildsecret_pending().map_err(|e|e.to_string())?{pending=true;return Err("公會秘境原生尝试待核实，未查询或重发".into());}}
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{
                command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let constraints=Constraints::role_day();if let Some(step)=&daily{constraints.hold_complete_daily(step.clone())?;}
            let admission=self.bind_guildsecret(context,operation,execution,&scope,&clock,&constraints,daily.clone())?;
            before_actor=false;
            let mut report=match session.run_guildsecret(admission.clone(),&operation.cancel).await{Ok(report)=>report,Err(error)=>{
                if error.outcome==crate::transport::Outcome::NotSent{before_actor=true;}else{pending=true;}return Err(error.to_string());}};
            fights=report.fights;claims=report.claims;sweeps=report.sweeps;opens=report.opens;result.done=report.used as usize;pending=report.pending;facts=report.daily.take().map(|native|DailyGuildsecretFacts{proof:GuildsecretFactProof::Native(native)});
            result.evidence.push(json!({"kind":"guildsecret-native-full-owner-v1","fights":fights,"claims":claims,"sweeps":sweeps,"opens":opens,"attemptedCommands":report.attempted,"bossId":report.boss,
                "before":report.initial,"after":report.last,"nativeFacts":report.facts,"pending":pending,"source":admission.evidence().ok(),"grantsReplay":false}));
            if let Some(reason)=report.stopped{return Err(reason);}if pending{return Err("公會秘境尝试待核实，未继续".into());}
            admission.current()?;self.active(operation)?;Ok::<(),String>(())
        }.await;
        if let(Some(step),Err(reason))=(&daily,&work){if before_actor&&!pending{
            // This constructor is private to the actual service before it hands anything to the native Actor.
            let original=execution.guildsecret_original();let guard=context.account_guard.as_ref();let role=context.selected.as_ref();
            if let(Ok(original),Some(guard),Some(role))=(original,guard,role){let at=step.started_at();let failed=DailyGuildsecretFacts{proof:GuildsecretFactProof::BeforeActor{step:step.clone(),original,guard:guard.clone(),account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),reason:reason.clone(),at}};
                if failed.require_step(step).is_ok(){facts=Some(failed);}}
        }}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);
        result.kind=if pending{Kind::Pending}else if work.is_err(){Kind::Failed}else if dry{Kind::Skipped}else if result.done==0{Kind::Ready}else{Kind::Completed};
        result.detail=match work{Err(reason)=>format!("公會秘境确认开启{opens}次、挑战{fights}次、扫荡{sweeps}次、领奖{claims}档；{reason}"),Ok(())=>format!("公會秘境确认开启{opens}次、挑战{fights}次、扫荡{sweeps}次、领奖{claims}档")};
        result.observations.push(Observation{label:"公會秘境".into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        GuildsecretTaskRun{summary:result,halt:incomplete,incomplete,facts}
    }
}

