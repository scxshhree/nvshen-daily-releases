//! Public and private arena calls share the retained original Actor producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{Constraints,NativeClockUse,RunScope},
    transport::arena235::Report235};
use crate::{free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    care::runtime_store::daily190::DailyRole190};
use std::sync::Arc;

pub(crate) struct ArenaNativeFacts315 {
    execution:ExecutionAdmission,admission:super::arena235::Admission235,report:Report235,
    recorded_at:i64,preview:bool,
}
impl ArenaNativeFacts315 {
    pub(crate) fn check_original(&self,execution:&ExecutionAdmission,account:&str,channel:&str,role:&Role)->Result<(),String> {
        self.execution.arena315_same_origin(execution)?;
        if self.admission.account()!=account||self.admission.channel()!=channel
            ||self.admission.role().rid!=role.rid||self.admission.role().server_id!=role.server_id
            ||self.admission.role().name!=role.name {return Err("Foreign original arena result".into());}
        self.admission.original()
    }
    pub(crate) fn require_daily_owner(&self,owner:&DailyRole190)->Result<(),String> {
        self.admission.daily_owner315().filter(|original|original.same(owner))
            .ok_or("Arena facts belong to another DAILY owner")?;
        self.admission.original()
    }
    pub(crate) fn pending(&self)->bool {self.report.pending||self.report.observation_uncertain}
    fn unfinished(&self)->bool {
        self.pending()||self.report.stopped.is_some()
            ||!self.preview&&!self.completed()&&self.report.idle_reason.is_none()
    }
    pub(crate) fn completed(&self)->bool {!self.preview&&!self.pending()&&self.report.stopped.is_none()&&self.report.goal_reached}
    pub(crate) fn daily_complete(&self)->bool {self.completed()&&self.report.daily_complete}
    pub(crate) fn recorded_at(&self)->i64 {self.recorded_at}
    pub(crate) fn summary(&self)->ResultSummary {
        let no_work=self.report.recorded_at315.is_none()&&self.report.goal_reached&&self.report.settled==0;
        let kind=if self.pending() {Kind::Pending}
            else if self.report.stopped.is_some() {Kind::Failed}
            else if no_work {Kind::Skipped}
            else if self.preview {Kind::Queried}
            else if self.report.idle_reason.is_some() {Kind::Ready}
            else if self.report.settled==0&&!self.report.daily_complete&&self.completed() {Kind::Skipped}
            else if self.completed() {Kind::Completed}else{Kind::Deferred};
        let detail=if self.pending() {format!("競技場已确认{}场，后续结果待核实，原收据保留且未重发：{}",self.report.settled,self.report.stopped.as_deref().unwrap_or("有未结清的操作"))}
            else if let Some(reason)=&self.report.stopped {format!("競技場已确认{}场；{}",self.report.settled,reason)}
            else if no_work {"競技場保存目标或轮数为零，未发起挑战".into()}
            else if self.preview {"競技場条件已查询，未挑战、购买、刷新或领奖".into()}
            else if let Some(reason)=self.report.idle_reason {reason.into()}
            else {format!("競技場已确认{}场、胜{}场；{}",self.report.settled,self.report.wins,
                if self.report.goal_reached {"已达到保存目标"}else{"本轮条件不足，未标记全部完成"})};
        let state=if kind==Kind::Failed {ObservationState::Failed}
            else if matches!(kind,Kind::Pending|Kind::Deferred) {ObservationState::Pending}
            else if kind==Kind::Ready {ObservationState::Ready}else{ObservationState::Info};
        ResultSummary {task:"arena",kind,done:self.report.settled as usize,
            remaining_rewards:usize::from(self.unfinished()),detail:detail.clone(),
            evidence:vec![serde_json::json!({"settled":self.report.settled,"wins":self.report.wins,
                "pending":self.pending(),"goalReached":self.report.goal_reached,"dailyComplete":self.report.daily_complete,
                "preview":self.preview,"recordedAt":self.recorded_at,"nativeFacts":self.report.facts,
                "bought":self.report.bought,"refreshed":self.report.refreshed,"ticketsUsed":self.report.tickets_used,
                "source":self.admission.evidence().ok(),"grantsReplay":false})],
            observations:vec![Observation {label:"競技場".into(),state,detail}]}
    }
}
pub(super) struct ArenaTaskRun315 {
    pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,
    pub(crate) native:Option<ArenaNativeFacts315>,
}
impl ArenaTaskRun315 {
    fn failed(detail:String)->Self {
        Self {summary:ResultSummary::failure("arena",detail),halt:true,incomplete:true,native:None}
    }
}
impl LoginService {
    #[inline(never)]
    pub(super) fn arena315_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,
        execution:&'a ExecutionAdmission,daily_owner:Option<Arc<DailyRole190>>)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=ArenaTaskRun315>+Send+'a>> {
        Box::pin(self.run_arena315_task_in_context(context,operation,execution,daily_owner))
    }
    pub(super) async fn run_arena315_task_in_context(&self,context:&Context,operation:&Operation,
        execution:&ExecutionAdmission,daily_owner:Option<Arc<DailyRole190>>)->ArenaTaskRun315 {
        let work=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("Original arena Session missing")?;
            let role=context.selected.as_ref().ok_or("Original arena role missing")?;
            let guard=context.account_guard.as_ref().ok_or("競技場需要原始已保存账号，临时登录不会自动添加")?;
            execution.arena315_public_preflight(guard,&context.account,context.channel.id(),role)?;
            let options=if daily_owner.is_some() {execution.arena315_daily_options()?}else{execution.arena315_options()?};
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation)
                .await.map_err(|error|error.to_string())?;
            self.active(operation)?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            if let Some(owner)=&daily_owner {
                owner.start_arena315(execution,guard,&context.account,context.channel.id(),role,session.scope_nonce(),now)?;
            }
            let mut admission=self.bind_arena235(context,operation,execution,&scope,&clock,&Constraints::role_day())?;
            if let Some(owner)=daily_owner {admission=admission.bind_daily315(owner,execution,guard)?;}
            let report=session.run_arena235(admission.clone(),&operation.cancel).await.map_err(|error|error.to_string())?;
            let recorded_at=report.recorded_at315.unwrap_or(now);
            let facts=ArenaNativeFacts315 {execution:execution.clone(),admission,report,recorded_at,preview:options.preview()};
            facts.check_original(execution,&context.account,context.channel.id(),role)?;
            let incomplete=facts.unfinished();
            let halt=facts.pending()||facts.report.stopped.is_some()||incomplete;
            Ok::<_,String>(ArenaTaskRun315 {summary:facts.summary(),halt,incomplete,native:Some(facts)})
        }.await;
        work.unwrap_or_else(ArenaTaskRun315::failed)
    }
    pub(crate) async fn run_daily_arena315(&self,generation:u64,execution:ExecutionAdmission,
        owner:Arc<DailyRole190>)->Result<ArenaNativeFacts315,String> {
        let operation=self.begin()?;
        let result=async {
            let mut held=self.context.lock().await;
            let context=held.as_mut().filter(|context|context.generation==generation).ok_or("Original DAILY arena Context changed")?;
            let role=context.selected.clone().ok_or("Original DAILY arena role missing")?;
            let guard=context.account_guard.clone().ok_or("Original DAILY arena account missing")?;
            owner.current_for_arena315(&execution,&guard,&context.account,context.channel.id(),&role)?;
            self.active(&operation)?;self.check_policy(&operation).await?;
            self.license.lock().await.check(&context.account,&role,chrono::Utc::now().timestamp()).map_err(|error|error.to_string())?;
            self.active(&operation)?;
            if !execution.arena315_daily_options()?.non_consuming() {
                context.assets=None;context.activities=None;context.activity_details.clear();
            }
            let run=self.arena315_task_boxed(context,&operation,&execution,Some(owner.clone())).await;
            let facts=run.native.ok_or(run.summary.detail)?;
            facts.check_original(&execution,&context.account,context.channel.id(),&role)?;
            facts.require_daily_owner(&owner)?;Ok(facts)
        }.await;
        self.finish(&operation);result
    }
    pub(crate) async fn run_private_arena235(&self,execution:ExecutionAdmission)->Result<Report235,String> {
        let operation=self.begin()?;
        let result=async {
            self.check_policy(&operation).await?;self.active(&operation)?;
            super::super::legacy_process::ensure_absent()?;
            let context=self.context.lock().await;
            let context=context.as_ref().ok_or("Original arena login Context missing")?;
            let session=context.session.as_ref().ok_or("Original arena Session missing")?;
            let role=context.selected.as_ref().ok_or("Original arena role missing")?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let time=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,time,&clock)?;let constraints=Constraints::role_day();
            let admission=self.bind_arena235(context,&operation,&execution,&scope,&clock,&constraints)?;
            let report=session.run_arena235(admission,&operation.cancel).await.map_err(|e|e.to_string())?;
            self.active(&operation)?;Ok(report)
        }.await;
        self.finish(&operation);result
    }
}

/// Constructed in the original owning producer module from its concrete native
/// result. No Summary, Value, done count, or caller supplied bool is accepted.
pub(crate) struct DailyArenaFactsV8{step:Arc<crate::daily_complete::DailyStep>,native:ArenaNativeFacts315}
impl ArenaNativeFacts315{
    pub(super) fn into_complete_v8(self,step:Arc<crate::daily_complete::DailyStep>)->Result<DailyArenaFactsV8,String>{
        let value=DailyArenaFactsV8{step,native:self};value.require_step(&value.step)?;
        if value.native.pending(){return Err("Original native DAILY result remains unknown".into());}Ok(value)
    }
}
impl DailyArenaFactsV8{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="arena"||self.native.admission.nonce()!=step.nonce(){return Err("Foreign complete DAILY arena native fact".into());}
        let owner=self.native.admission.daily_owner315().ok_or("Native arena has no original DAILY owner")?;step.require_role_owner(owner)?;self.native.require_daily_owner(owner)?;
        step.check_native_time(self.native.recorded_at())?;if self.native.pending(){return Err("Original native DAILY arena result remains unknown".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.native.recorded_at()}
    pub(crate) fn remaining(&self)->u32{u32::from(!(self.native.daily_complete()))}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{use crate::daily_complete::StepDisposition;if self.native.preview{StepDisposition::Preview}else if self.native.report.stopped.is_some(){StepDisposition::ReadFailed}
            else if self.native.completed(){if self.native.report.settled==0{StepDisposition::AlreadySatisfied}else{StepDisposition::Confirmed}}else{StepDisposition::Deferred}}
    pub(crate) fn report_original_owner(&self,owner:&crate::care::runtime_store::daily190::DailyRole190)->Result<(),String>{
        self.step.require_role_owner(owner)?;self.require_step(&self.step)?;owner.report_arena315(&self.native)
    }
}
