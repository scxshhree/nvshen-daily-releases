//! The original saved-account public task and batch route; no DAILY registration.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{Constraints,NativeClockUse,RunScope},
    free_rewards::{Kind,Observation,ObservationState,ResultSummary}};
pub(super) struct GiftTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl GiftTaskRun {
    fn failed(detail:String)->Self {Self {summary:ResultSummary::failure("usegift",detail),halt:true,incomplete:true}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn usegift_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=GiftTaskRun>+Send+'a>> {
        Box::pin(self.run_usegift_context(context,operation,execution))
    }
    async fn run_usegift_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->GiftTaskRun {
        let result=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("自選禮包原始连接缺失")?;
            let role=context.selected.as_ref().ok_or("自選禮包原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("自選禮包需要原始已保存账号，临时登录不会自动添加")?;
            execution.usegift_public_preflight(guard,&context.account,context.channel.id(),role)?;
            let options=execution.usegift_options()?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            self.active(operation)?;let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let admission=self.bind_usegift(context,operation,execution,&scope,&clock,&Constraints::role_day())?;
            let mut report=session.run_usegift(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            // A later refusal never erases an already confirmed prefix.
            if let Err(reason)=admission.original() {report.stopped.get_or_insert(reason);}
            let incomplete=report.pending||report.stopped.is_some();
            let kind=if report.pending {Kind::Pending}else if report.stopped.is_some() {Kind::Failed}
                else if options.dry {Kind::Skipped}else if report.used==0 {Kind::Queried}else{Kind::Completed};
            let detail=if report.pending {format!("自選禮包已确认{}个；后续原生尝试待核实，原记录保留且未重发",report.used)}
                else if let Some(reason)=&report.stopped {format!("自選禮包未完成：{}；已确认{}个",reason,report.used)}
                else if !options.writes() {format!("自選信物{}个；仅查看，未使用",report.available)}
                else if report.used==0 {"没有可用的自選信物，未使用".into()}
                else {format!("自選信物已确认使用{}个",report.used)};
            let state=if report.pending {ObservationState::Pending}else if report.stopped.is_some() {ObservationState::Failed}else{ObservationState::Info};
            let summary=ResultSummary {task:"usegift",kind,done:report.used as usize,remaining_rewards:usize::from(incomplete),detail:detail.clone(),
                evidence:vec![serde_json::json!({"kind":"usegift","used":report.used,"available":report.available,"supported":[39158],
                    "rewards":report.rewards,"lastState":report.last,"nativeFacts":report.facts,"pending":report.pending,
                    "source":admission.evidence().ok(),"grantsReplay":false})],
                observations:vec![Observation {label:"自選禮包".into(),state,detail}]};
            Ok::<_,String>(GiftTaskRun {summary,halt:incomplete,incomplete})
        }.await;
        result.unwrap_or_else(GiftTaskRun::failed)
    }
}
