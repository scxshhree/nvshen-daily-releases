//! Configured recruit uses the held original login Context and Operation.
use super::*;
use std::sync::Arc;
use crate::{economic_callers::ExecutionAdmission,
    free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope},
    transport::recruit_native_read::action::configured180::{InvocationEnd180,InvocationReport180}};
use super::recruit_read_admission::{Purpose,ReadAdmission};
#[cfg(all(test,windows))]
#[path="recruit_service180_fixture.rs"]
pub(crate) mod fixture180;

pub(crate) struct RecruitNativeFacts180 {
    original:ExecutionAdmission,
    admission:ReadAdmission,
    report:InvocationReport180,
}
impl std::fmt::Debug for RecruitNativeFacts180 {
    fn fmt(&self,formatter:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        formatter.debug_struct("RecruitNativeFacts180")
            .field("confirmed_count",&self.report.confirmed_count())
            .field("pending",&self.report.pending())
            .field("daily",&self.admission.daily())
            .finish_non_exhaustive()
    }
}
impl RecruitNativeFacts180 {
    pub(crate) fn require_daily_owner190(&self,owner:&crate::care::runtime_store::daily190::DailyRole190)->Result<(),String> {
        let bound=self.admission.daily_owner190().ok_or("Recruit facts have no original DAILY owner")?;
        if !bound.same(owner)||!self.admission.daily() {return Err("Recruit facts belong to another DAILY owner".into());}
        self.report.original_result_owner(&self.admission)
    }
    pub(crate) fn recorded_at190(&self)->Result<i64,String> {self.report.recorded_at190()}
    pub(crate) fn summary190(&self)->ResultSummary {
        let complete=self.completed()&&self.daily_quest_complete();
        let kind=if self.pending() {Kind::Pending}else if complete {Kind::Completed}else{Kind::Deferred};
        let detail=format!("Native DAILY recruit confirmed {}/{}; {}",self.report.confirmed_count(),
            self.report.planned_count(),self.report.detail());
        ResultSummary {task:"recruit",kind,done:self.report.confirmed_count(),remaining_rewards:usize::from(!complete),
            detail:detail.clone(),evidence:vec![self.evidence()],observations:vec![Observation {label:"Recruit".into(),
                state:if complete {ObservationState::Info}else{ObservationState::Pending},detail}]}
    }
    pub(crate) fn check_original(&self,original:&ExecutionAdmission,account:&str,channel:&str,
        role:&crate::login::gateway::Role)->Result<(),String> {
        // Old results retain their original source and selection. A new execution
        // or an equal-looking serialized summary is never adopted as this result.
        self.original.recruit_same_origin180(original)?;
        if self.admission.account()!=account || self.admission.channel()!=channel
            || self.admission.role().rid!=role.rid || self.admission.role().server_id!=role.server_id
            || self.admission.role().name!=role.name {
            return Err("Foreign original recruit service result".into());
        }
        self.report.original_result_owner(&self.admission)
    }
    pub(crate) fn completed(&self)->bool {self.report.completed()}
    pub(crate) fn pending(&self)->bool {self.report.pending()}
    pub(crate) fn spent(&self)->u64 {self.report.spent()}
    pub(crate) fn daily(&self)->bool {self.admission.daily()}
    pub(crate) fn daily_quest_complete(&self)->bool {self.report.daily_quest_complete()}
    pub(crate) fn evidence(&self)->Value {self.report.evidence()}
}

pub(super) struct RecruitTaskRun180 {
    pub(super) summary:ResultSummary,
    pub(super) halt:bool,
    pub(super) incomplete:bool,
    pub(crate) native:Option<RecruitNativeFacts180>,
}
impl RecruitTaskRun180 {
    fn failed(detail:String)->Self {
        Self {summary:ResultSummary::failure("recruit",detail),halt:true,incomplete:true,native:None}
    }
    fn from_original(original:ExecutionAdmission,admission:ReadAdmission,report:InvocationReport180)
        ->Result<Self,String> {
        report.original_result_owner(&admission)?;
        let halt=report.must_stop();
        let incomplete=halt;
        let kind=if report.pending() {Kind::Pending}else{match report.end() {
            InvocationEnd180::Preview=>Kind::Queried,
            InvocationEnd180::NoWork if !halt=>Kind::Skipped,
            InvocationEnd180::ConfiguredLimit if !halt=>Kind::Completed,
            InvocationEnd180::Pending=>Kind::Pending,
            InvocationEnd180::NoWork|InvocationEnd180::ConfiguredLimit|InvocationEnd180::Blocked=>Kind::Deferred,
            InvocationEnd180::Cancelled|InvocationEnd180::Deadline|InvocationEnd180::Failed=>Kind::Failed,
        }};
        let detail=if report.planned_count()==0 && kind==Kind::Failed {report.detail().to_owned()}
            else {format!("招募已确认 {}/{}；{}",report.confirmed_count(),report.planned_count(),report.detail())};
        let state=if kind==Kind::Failed {ObservationState::Failed}
            else if matches!(kind,Kind::Pending|Kind::Deferred|Kind::Skipped) {ObservationState::Pending}
            else {ObservationState::Info};
        let summary=ResultSummary {task:"recruit",kind,done:report.confirmed_count(),remaining_rewards:usize::from(incomplete),
            detail:detail.clone(),evidence:vec![report.evidence()],
            observations:vec![Observation {label:"Recruit".into(),state,detail}]};
        Ok(Self {summary,halt,incomplete,native:Some(RecruitNativeFacts180 {original,admission,report})})
    }
}
impl LoginService {
    pub(super) async fn check_daily_recruit(
        &self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
    )->Result<(),String>{
        let role=context.selected.as_ref().ok_or("缺少原角色")?;
        let guard=context.account_guard.as_ref().ok_or("缺少已保存账号")?;
        let channel=context.channel.id();
        if execution.recruit_needs_recheck(guard,&context.account,channel,role)? {
            self.recheck_daily_free_draw(context,operation,execution).await?;
            execution.recruit_public_preflight180(guard,&context.account,channel,role)?;
        }
        Ok(())
    }

    pub(crate) async fn run_admitted_daily_tasks180(&self,keys:Vec<String>,generation:u64,rid:u32,server_id:String,
        execution:ExecutionAdmission)->Result<crate::tasks::Batch,String> {
        let reward=execution.reward_admission().clone();
        self.run_tasks_inner(keys,generation,rid,server_id,reward,Some(execution),Purpose::Daily,false,None,None).await
    }

    pub(super) async fn run_recruit_task_in_context180(&self,context:&Context,operation:&Operation,
        execution:&ExecutionAdmission,purpose:Purpose)->RecruitTaskRun180 {
        self.run_recruit_task_in_context190(context,operation,execution,purpose,None).await
    }
    pub(super) async fn run_recruit_task_in_context190(&self,context:&Context,operation:&Operation,
        execution:&ExecutionAdmission,purpose:Purpose,
        daily_owner:Option<Arc<crate::care::runtime_store::daily190::DailyRole190>>)->RecruitTaskRun180 {
        let work=async {
            self.active(operation)?;
            super::super::legacy_process::ensure_absent()?;
            let role=context.selected.as_ref().ok_or("Original recruit role missing")?;
            let session=context.session.as_ref().ok_or("Original recruit Session missing")?;
            let account=context.account_guard.as_ref().ok_or("Recruit requires the original saved account selection")?;
            if purpose==Purpose::Daily && daily_owner.is_some() && execution.full_approval() {
                self.check_daily_recruit(context,operation,execution).await?;
            } else {
                execution.recruit_public_preflight180(account,&context.account,context.channel.id(),role)?;
            }
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation)
                .await.map_err(|error|error.to_string())?;
            self.active(operation)?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let constraints=Constraints::role_day();
            if let Some(owner)=&daily_owner {
                if purpose!=Purpose::Daily {return Err("DAILY native owner requires the exact Daily purpose".into());}
                owner.start_for(execution,account,&context.account,context.channel.id(),role,session.scope_nonce(),now)?;
            }
            // Three singles each require two complete roster passes and an
            // independent post-read. Set the budget once; never renew it on a draw.
            let manual_daily=daily_owner.as_ref().map(|owner|owner.manual_recruit_options()).transpose()?.flatten().is_some();
            let mut admission=self.bind_recruit_read_with_budget(context,operation,execution,&scope,&clock,&constraints,purpose,
                if manual_daily {120} else {60})?;
            if let Some(owner)=daily_owner {admission=admission.bind_daily190(owner)?;}
            let report=session.run_recruit_configured180(admission.clone(),&operation.cancel)
                .await.map_err(|error|error.to_string())?;
            RecruitTaskRun180::from_original(execution.clone(),admission,report)
        }.await;
        work.unwrap_or_else(RecruitTaskRun180::failed)
    }

    async fn recheck_daily_free_draw(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->Result<(),String>{
        let role=context.selected.as_ref().ok_or("缺少原角色")?;
        let session=context.session.as_ref().ok_or("缺少原连接")?;
        let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
        let at=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
        let scope=RunScope::from_native(session,role,at,&clock)?;
        let read=self.bind_recruit_read_in_context(context,operation,execution,&scope,&clock,&Constraints::role_day(),Purpose::Daily)?;
        let journal=crate::economic::Journal::for_role(&read.journal_path()?,read.identity(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
        let pending=journal.recruit_pending().map_err(|e|e.to_string())?;
        let [row]=pending.as_slice() else {return Ok(())};
        let original=&row["before"];
        if row["family"]=="cleanup" && matches!(row["state"].as_str(),Some("wire_entered"|"ack")) && original["amount"]==0
            && original["command"]==11076 && original["day"]==read.day().map_err(|e|e.to_string())?
            && original["original_before"]["pendingIntent"]["options"]["allow_gold"]==false {
            let before=session.capture_recruit_before(read,&operation.cancel).await.map_err(|e|format!("读取伙伴名单失败：{e}"))?;
            self.active(operation)?;
            return journal.observe_free_daily_draw(session,&before).map_err(|e|format!("分解前后伙伴名单尚未核实：{e:?}"));
        }
        if !matches!(row["state"].as_str(),Some("wire_entered"|"ack"|"known")) || original["amount"]!=0
            || !(original["request"]["recruit_type"]==1 || (original["request"]["recruit_type"]==4 && (matches!(row["state"].as_str(),Some("ack"|"known")) || (matches!(original["request"]["group_id"].as_u64(),Some(100|300)) && original["request"]["times"]==1))))
            || original["original_before"]["daily"]["command"]!=10400 || original["day"]!=read.day().map_err(|e|e.to_string())?
            || original["proposal"]["originalOptions"]["allow_gold"]!=false {return Ok(());}
        let before=session.capture_recruit_before(read,&operation.cancel).await.map_err(|e|format!("读取招募进度失败：{e}"))?;
        self.active(operation)?;
        journal.observe_free_daily_draw(session,&before).map_err(|e|format!("招募待核对，保留原回执：{e:?}"))
    }
}

/// Constructed in the original owning producer module from its concrete native
/// result. No Summary, Value, done count, or caller supplied bool is accepted.
pub(crate) struct DailyRecruitFactsV8{step:Arc<crate::daily_complete::DailyStep>,native:RecruitNativeFacts180}
impl RecruitNativeFacts180{
    pub(super) fn into_complete_v8(self,step:Arc<crate::daily_complete::DailyStep>)->Result<DailyRecruitFactsV8,String>{
        let value=DailyRecruitFactsV8{step,native:self};value.require_step(&value.step)?;
        if value.native.pending(){return Err("Original native DAILY result remains unknown".into());}Ok(value)
    }
}
impl DailyRecruitFactsV8{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="recruit"||self.native.admission.nonce()!=step.nonce(){return Err("Foreign complete DAILY recruit native fact".into());}
        let owner=self.native.admission.daily_owner190().ok_or("Native recruit has no original DAILY owner")?;step.require_role_owner(owner)?;self.native.require_daily_owner190(owner)?;
        step.check_native_time(self.native.recorded_at190()?)?;if self.native.pending(){return Err("Original native DAILY recruit result remains unknown".into());}Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->Result<i64,String>{self.native.recorded_at190()}
    pub(crate) fn remaining(&self)->u32{u32::from(!(self.native.completed()&&self.native.daily_quest_complete()))}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{use crate::daily_complete::StepDisposition;match self.native.report.end(){InvocationEnd180::Preview=>StepDisposition::Preview,
            InvocationEnd180::Cancelled|InvocationEnd180::Deadline|InvocationEnd180::Failed=>StepDisposition::ReadFailed,
            _=>if self.native.completed()&&self.native.daily_quest_complete(){if self.native.report.confirmed_count()==0{StepDisposition::AlreadySatisfied}else{StepDisposition::Confirmed}}else{StepDisposition::Deferred}}}
    pub(crate) fn report_original_owner(&self,owner:&crate::care::runtime_store::daily190::DailyRole190)->Result<(),String>{
        self.step.require_role_owner(owner)?;self.require_step(&self.step)?;owner.report(&self.native)
    }
}
