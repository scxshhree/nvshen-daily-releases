//! Complete original optional task; the saved-account route owns every sender.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{Constraints,NativeClockUse,RunScope},
    free_rewards::{Kind,Observation,ObservationState,ResultSummary}};
pub(super) struct SweepTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl SweepTaskRun {
    fn failed(detail:String)->Self {Self {summary:ResultSummary::failure("sweep",detail),halt:true,incomplete:true}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn story_sweep_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=SweepTaskRun>+Send+'a>> {
        Box::pin(self.run_story_sweep_context(context,operation,execution))
    }
    async fn run_story_sweep_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->SweepTaskRun {
        let result=async {
            self.active(operation)?;let options=execution.story_sweep_options()?;
            // Original times0 returns before reader/session/receipts or queries.
            if options.times==0 {
                return Ok::<_,String>(SweepTaskRun {summary:ResultSummary {task:"sweep",kind:Kind::Skipped,done:0,remaining_rewards:0,
                    detail:"副本掃蕩次数为零，未查询或操作".into(),
                    evidence:vec![serde_json::json!({"kind":"storySweep","swept":0,"free":0,"tickets":0,"unknownWrite":false,"grantsReplay":false})],observations:vec![]},halt:false,incomplete:false});
            }
            super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("副本掃蕩原始连接缺失")?;
            let role=context.selected.as_ref().ok_or("副本掃蕩原始角色缺失")?;
            let account=context.account_guard.as_ref().ok_or("副本掃蕩需要原始已保存账号，临时登录不会自动添加")?;
            execution.story_sweep_public_preflight(account,&context.account,context.channel.id(),role)?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            self.active(operation)?;let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let admission=self.bind_story_sweep(context,operation,execution,&scope,&clock,&Constraints::role_day())?;
            let mut report=session.run_story_sweep(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            if let Err(reason)=admission.original(){report.stopped.get_or_insert(reason);}
            let preview=options.dry;let incomplete=report.stopped.is_some()||report.pending&&!preview;
            let kind=if report.pending&&!preview {Kind::Pending}else if report.stopped.is_some(){Kind::Failed}
                else if preview {Kind::Skipped}else if report.swept==0 {Kind::Queried}else{Kind::Completed};
            let detail=if report.pending&&!preview {format!("副本掃蕩已确认{}次；原生或旧收据仍待核实，原记录保留且未重发",report.swept)}
                else if let Some(reason)=&report.stopped {format!("副本掃蕩未完成：{}；已确认{}次",reason,report.swept)}
                else if preview {format!("副本掃蕩仅预览；未扫蕩剧情关卡或通天塔{}",if report.pending{"；有历史待核实请求，执行已锁定"}else{""})}
                else if report.selected.is_none(){"副本掃蕩没有符合条件的已通关Boss关卡；未挑战新关".into()}
                else{format!("副本掃蕩确认{}次；免费{}、扫荡券{}，未购买或使用钻石",report.swept,report.free,report.tickets)};
            let observation=if report.pending{ObservationState::Pending}else if report.stopped.is_some(){ObservationState::Failed}else{ObservationState::Info};
            let summary=ResultSummary {task:"sweep",kind,done:report.swept as usize,remaining_rewards:usize::from(incomplete),detail:detail.clone(),
                evidence:vec![serde_json::json!({"kind":"storySweep","swept":report.swept,"free":report.free,"tickets":report.tickets,
                    "unknownWrite":report.pending,"before":report.before,"selected":report.selected,"after":report.last,
                    "nativeFacts":report.facts,"source":admission.evidence().ok(),"grantsReplay":false})],
                observations:vec![Observation {label:"副本掃蕩".into(),state:observation,detail}]};
            Ok(SweepTaskRun {summary,halt:incomplete,incomplete})
        }.await;
        result.unwrap_or_else(SweepTaskRun::failed)
    }
}
