//! Saved-account first-free producer and concrete DAILY facts.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{Constraints,NativeClockUse,NativeTime,RunScope},
    free_rewards::{Kind,Observation,ObservationState,ResultSummary},daily_complete::{DailyStep,StepDisposition}};
use std::sync::Arc;
enum Proof {
    Native {admission:super::pyramid::PyramidAdmission,conclusion:crate::transport::pyramid_native::PyramidConclusion},
    NoAction {original:crate::settings::pyramid::Original,options:crate::pyramid::Options},
    BeforeActor {original:crate::settings::pyramid::Original,guard:crate::accounts::AccountGuard,
        account:String,channel:String,role:Role,reason:String},
}
/// Fields and construction belong to the actual producer. Summary/evidence JSON
/// is never accepted as a replacement for NativeOwner or the original DailyStep.
pub(crate) struct DailyPyramidFacts {step:Arc<DailyStep>,nonce:crate::assets::SessionNonce,day:i64,at:i64,pending:bool,proof:Proof}
impl DailyPyramidFacts {
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.step.same(step)||self.nonce!=step.nonce()||self.day!=step.day()?||step.key()!="actclaim"{return Err("Foreign DAILY pyramid facts".into());}
        step.read_original(self.nonce)?;step.check_native_time(self.at)?;
        match &self.proof {
            Proof::Native {admission,conclusion}=>{if admission.daily().is_none_or(|held|!held.same(step)){return Err("Foreign pyramid admission step".into());}conclusion.require(admission)?;},
            Proof::NoAction {original,options}=>{original.original()?;if !options.no_query()||original.options()!=step.original_parameters()?
                ||options.saved()!=step.parameters()?||crate::pyramid::daily_options(original.options())?!=*options.saved(){return Err("Pyramid no-action proof changed".into());}},
            Proof::BeforeActor {original,guard,account,channel,role,reason}=>{
                if reason.is_empty()||original.options()!=step.original_parameters()?||crate::pyramid::daily_options(original.options())?!=*step.parameters()? {return Err("Pyramid original preflight proof changed".into());}
                original.original()?;step.original_for(guard,account,channel,role)?;
            },
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn pending(&self)->bool{self.pending}
    pub(crate) fn outcome(&self)->StepDisposition{match &self.proof{Proof::Native{conclusion,..}=>conclusion.outcome(),Proof::NoAction{..}=>StepDisposition::ConfiguredNoAction,Proof::BeforeActor{..}=>StepDisposition::ReadFailed}}
}
pub(super) struct PyramidTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,pub(crate) daily:Option<DailyPyramidFacts>}
impl PyramidTaskRun {
    fn failed(detail:String)->Self{Self{summary:ResultSummary::failure("actclaim",detail),halt:true,incomplete:true,daily:None}}
    fn no_action()->Self{Self{summary:ResultSummary{task:"actclaim",kind:Kind::Skipped,done:0,remaining_rewards:0,
        detail:"首次免费祈願已关闭或活动范围为空，未查询或抽取".into(),evidence:vec![],observations:vec![]},halt:false,incomplete:false,daily:None}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn pyramid_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=PyramidTaskRun>+Send+'a>>{
        Box::pin(self.run_pyramid_context(context,operation,execution,None,None))
    }
    #[inline(never)]
    pub(super) fn daily_pyramid_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<DailyStep>,clock:&'a NativeTime)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=PyramidTaskRun>+Send+'a>>{
        Box::pin(self.run_pyramid_context(context,operation,execution,Some(step),Some(clock)))
    }
    async fn run_pyramid_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,daily:Option<Arc<DailyStep>>,supplied_clock:Option<&NativeTime>)->PyramidTaskRun{
        let mut before_actor=true;let mut possibly_written=false;
        let result=async{
            self.active(operation)?;
            let original=match &daily {
                Some(step)=>execution.pyramid_daily_original(step)?,
                None=>execution.pyramid_original()?,
            };
            original.current()?;
            let options=if let Some(step)=&daily {crate::pyramid::Options::parse(Some(step.parameters()?))?}else{execution.pyramid_options()?};
            // Preserve the Python zero-query exit; DAILY uses its original held
            // clock observation and does not request a new server time here.
            if options.no_query(){
                let mut run=PyramidTaskRun::no_action();if let Some(step)=daily.clone() {
                    let session=context.session.as_ref().ok_or("Original pyramid DAILY Session missing")?;
                    let role=context.selected.as_ref().ok_or("Original pyramid DAILY role missing")?;
                    let guard=context.account_guard.as_ref().ok_or("Original pyramid DAILY account missing")?;
                    step.original_for(guard,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;
                    let at=supplied_clock.ok_or("Original DAILY clock missing")?.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                    step.check_native_time(at)?;let nonce=step.nonce();let day=step.day()?;
                    let fact=DailyPyramidFacts{step,nonce,day,at,pending:false,proof:Proof::NoAction{original,options}};
                    fact.require_step(&fact.step)?;run.daily=Some(fact);
                }return Ok(run);
            }
            super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("首次免费祈願原连接缺失")?;
            let role=context.selected.as_ref().ok_or("首次免费祈願原角色缺失")?;
            let account=context.account_guard.as_ref().ok_or("首次免费祈願需要原保存账号")?;
            if let Some(step)=&daily{execution.pyramid_daily_preflight(account,&context.account,context.channel.id(),role,step)?;}else{execution.pyramid_public_preflight(account,&context.account,context.channel.id(),role)?;}
            let sampled;if let Some(clock)=supplied_clock{sampled=clock.clone();}else{sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;}
            self.active(operation)?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&sampled)?;
            let constraints=Constraints::role_day();if let Some(step)=&daily{constraints.hold_complete_daily(step.clone())?;}
            let admission=self.bind_pyramid(context,operation,execution,&scope,&sampled,&constraints,daily.clone())?;
            before_actor=false;
            let mut report=match session.run_pyramid(admission.clone(),&operation.cancel).await {
                Ok(report)=>report,
                Err(error)=>{if error.outcome==crate::transport::Outcome::NotSent {before_actor=true;}else{possibly_written=true;}return Err(error.to_string());},
            };
            if let Err(reason)=admission.original(){report.stopped.get_or_insert(reason);}
            let facts=if let(Some(step),Some(conclusion))= (daily.clone(),report.conclusion.take()){
                let validated=(||->Result<DailyPyramidFacts,String>{conclusion.require(&admission)?;let fact=DailyPyramidFacts{nonce:step.nonce(),day:step.day()?,at:conclusion.recorded_at(),step,pending:report.pending,proof:Proof::Native{admission:admission.clone(),conclusion}};
                // A historical fence retains pending. An unknown write without
                // a durable terminal never obtains a completed DAILY fact.
                fact.require_step(&fact.step)?;Ok(fact)})();match validated{Ok(fact)=>Some(fact),Err(reason)=>{report.stopped.get_or_insert(reason);None}}
            }else{None};
            let incomplete=report.stopped.is_some()||report.pending&&!options.dry;
            let kind=if report.pending&&!options.dry{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry{Kind::Skipped}else if report.draws==0{Kind::Queried}else{Kind::Completed};
            let detail=if report.pending{format!("首次免费祈願已确认{}次；原待核实记录保留，未重发",report.draws)}else if let Some(reason)=&report.stopped{format!("首次免费祈願未完成：{reason}；已确认{}次",report.draws)}else if options.dry{"首次免费祈願仅预览，未抽取".into()}else if report.draws==1{"首次免费祈願1次及奖池奖励已独立确认；后续抽取保留手动".into()}else{"首次免费祈願当前未开放、已结束或免费已用，未抽取".into()};
            let state=if report.pending{ObservationState::Pending}else if report.stopped.is_some(){ObservationState::Failed}else{ObservationState::Info};
            let summary=ResultSummary{task:"actclaim",kind,done:report.draws as usize,remaining_rewards:usize::from(incomplete),detail:detail.clone(),
                evidence:vec![serde_json::json!({"kind":"pyramidFirstFree","draws":report.draws,"unknownWrite":report.pending,"before":report.before,"event":report.selected,"after":report.last,"nativeFacts":report.facts,"source":admission.evidence().ok(),"grantsReplay":false})],
                observations:vec![Observation{label:"首次免费祈願".into(),state,detail}]};
            Ok::<_,String>(PyramidTaskRun{summary,halt:incomplete,incomplete,daily:facts})
        }.await;
        match result {Ok(run)=>run,Err(reason)=>{
            let mut run=PyramidTaskRun::failed(reason.clone());
            if possibly_written {run.summary.kind=Kind::Pending;}
            if before_actor&&!possibly_written {if let Some(step)=&daily {
                if let(Ok(original),Some(guard),Some(role),Ok(day))=(execution.pyramid_daily_original(step),context.account_guard.as_ref(),context.selected.as_ref(),step.day()) {
                    let fact=DailyPyramidFacts{step:step.clone(),nonce:step.nonce(),day,at:step.started_at(),pending:false,
                        proof:Proof::BeforeActor{original,guard:guard.clone(),account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),reason}};
                    if fact.require_step(step).is_ok(){run.daily=Some(fact);}
                }
            }}run
        }}
    }
}

#[cfg(all(test,windows))]
#[path="pyramid_review_fixture.rs"]
mod review_fixture;
