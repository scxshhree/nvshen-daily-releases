//! Saved account/manual and typed DAILY use the same actual Element producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
use std::sync::Arc;
pub(super) struct ElementTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,
    pub(crate) facts:Option<DailyElementFacts>}
enum ElementFactProof{Native(crate::transport::element_native::NativeDailyElementFacts),BeforeActor{step:Arc<crate::daily_complete::DailyStep>,
    original:crate::settings::element::Original,guard:crate::accounts::AccountGuard,account:String,channel:String,role:Role,reason:String,at:i64}}
pub(crate) struct DailyElementFacts{proof:ElementFactProof}
impl DailyElementFacts{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{match &self.proof{
        ElementFactProof::Native(facts)=>facts.require_step(step),
        ElementFactProof::BeforeActor{step:held,original,guard,account,channel,role,reason,at}=>{
            if !held.same(step)||step.key()!="element"||reason.is_empty(){return Err("Foreign original Element preflight failure".into());}
            step.original_for(guard,account,channel,role)?;step.read_original(step.nonce())?;original.original()?;if step.original_parameters()?!=original.options(){return Err("Original Element DAILY before-actor row differs".into());}crate::element::Options::replay(original.options(),Some(step.parameters()?))?;step.check_native_time(*at)
        },}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match &self.proof{ElementFactProof::Native(f)=>f.recheck_original(),ElementFactProof::BeforeActor{step,..}=>self.require_step(step)}}
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{ElementFactProof::Native(f)=>f.recorded_at(),ElementFactProof::BeforeActor{at,..}=>*at}}
    pub(crate) fn pending(&self)->bool{match &self.proof{ElementFactProof::Native(f)=>f.pending(),ElementFactProof::BeforeActor{..}=>false}}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{match &self.proof{ElementFactProof::Native(f)=>f.outcome(),ElementFactProof::BeforeActor{..}=>crate::daily_complete::StepDisposition::ReadFailed}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn element_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=ElementTaskRun>+Send+'a>> {Box::pin(self.run_element_context(context,operation,execution,None))}
    #[inline(never)]
    pub(super) fn element_task_daily_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<crate::daily_complete::DailyStep>)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=ElementTaskRun>+Send+'a>> {Box::pin(self.run_element_context(context,operation,execution,Some(step)))}
    async fn run_element_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>)->ElementTaskRun {
        let mut result=ResultSummary {task:"element",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut pending=false;let mut dry=false;let mut facts=None;let mut fights=0;let mut sweeps=0;let mut bought=0;let mut before_actor=true;
        let work=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("陣營秘境原始连接缺失")?;
            let role=context.selected.as_ref().ok_or("陣營秘境原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("陣營秘境需要原始已保存账号")?;
            if let Some(step)=&daily{execution.element_daily_preflight(guard,&context.account,context.channel.id(),role,step)?;}else{execution.element_public_preflight(guard,&context.account,context.channel.id(),role)?;}
            let original=execution.element_original()?;let options=if let Some(step)=&daily {
                if step.key()!="element"||step.original_parameters()?!=original.options(){return Err("Original Element DAILY settings row differs".into());}
                step.original_for(guard,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;
                crate::element::Options::replay(original.options(),Some(step.parameters()?))?
            }else{execution.element_options()?};dry=options.dry;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if options.writes(){let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.element_pending().map_err(|e|e.to_string())?{pending=true;return Err("陣營秘境原生尝试待核实，未查询或重发".into());}}
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{
                command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let constraints=Constraints::role_day();if let Some(step)=&daily{constraints.hold_complete_daily(step.clone())?;}
            let admission=self.bind_element(context,operation,execution,&scope,&clock,&constraints,daily.clone())?;
            before_actor=false;
            let mut report=match session.run_element(admission.clone(),&operation.cancel).await{Ok(report)=>report,Err(error)=>{
                if error.outcome==crate::transport::Outcome::NotSent{before_actor=true;}else{pending=true;}return Err(error.to_string());}};
            fights=report.fights;sweeps=report.sweeps;bought=report.bought;result.done=report.used as usize;pending=report.pending;facts=report.daily.take().map(|native|DailyElementFacts{proof:ElementFactProof::Native(native)});
            let stages=report.facts.iter().filter(|fact|fact["phase"]=="Fight"&&fact["done"]==1).map(|fact|fact["boss_id"].clone()).collect::<Vec<_>>();
            let mode_result=json!({"fights":fights,"sweeps":sweeps,"bought":bought,"stages":stages,"attemptedCommands":report.attempted,"temple":report.temple,
                "remaining":report.last.as_ref().map(|s|s["element"]["num"].clone()),"before":report.initial.as_ref().map(|s|s["element"].clone()),"after":report.last.as_ref().map(|s|s["element"].clone()),
                "actualLoss":report.facts.iter().any(|fact|fact["actualLoss"]==true)});
            result.evidence.push(json!({"kind":"element-native-full-owner-v1","fights":fights,"sweeps":sweeps,"bought":bought,"goldSpent":report.gold,
                "redGoldSpent":report.red_gold,"modeResult":mode_result,"nativeFacts":report.facts,"lastState":report.last,"pending":pending,"source":admission.evidence().ok(),"grantsReplay":false}));
            if let Some(reason)=report.stopped{return Err(reason);}if pending{return Err("陣營秘境尝试待核实，未继续".into());}
            admission.current()?;self.active(operation)?;Ok::<(),String>(())
        }.await;
        if let(Some(step),Err(reason))=(&daily,&work){if before_actor&&!pending{
            // This constructor is private to the actual service before it hands anything to the native Actor.
            let original=execution.element_original();let guard=context.account_guard.as_ref();let role=context.selected.as_ref();
            if let(Ok(original),Some(guard),Some(role))=(original,guard,role){let at=step.started_at();let failed=DailyElementFacts{proof:ElementFactProof::BeforeActor{step:step.clone(),original,guard:guard.clone(),account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),reason:reason.clone(),at}};
                if failed.require_step(step).is_ok(){facts=Some(failed);}}
        }}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);
        result.kind=if pending{Kind::Pending}else if work.is_err(){Kind::Failed}else if dry{Kind::Queried}else if result.done==0{Kind::Ready}else{Kind::Completed};
        result.detail=match work{Err(reason)=>format!("陣營秘境确认挑战{fights}关、扫荡{sweeps}次、购买{bought}次；{reason}"),Ok(())=>format!("陣營秘境确认挑战{fights}关、扫荡{sweeps}次、购买{bought}次")};
        result.observations.push(Observation{label:"陣營秘境".into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        ElementTaskRun{summary:result,halt:incomplete,incomplete,facts}
    }
}

#[cfg(all(test,windows))]
#[path="element_review_fixture.rs"]
mod review_fixture;
