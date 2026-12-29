//! Saved manual/batch execution reaches the same sole native Actor producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
pub(super) struct LabyrinthTaskRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    #[inline(never)]
    pub(super) fn labyrinth_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=LabyrinthTaskRun>+Send+'a>>{
        Box::pin(self.run_labyrinth_context(context,operation,execution))
    }
    async fn run_labyrinth_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->LabyrinthTaskRun{
        self.run_labyrinth_selected(context,operation,execution,None).await
    }
    #[inline(never)]pub(super) fn labyrinth_group_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,group:crate::settings::cycle_groups::Original)->std::pin::Pin<Box<dyn std::future::Future<Output=LabyrinthTaskRun>+Send+'a>>{Box::pin(self.run_labyrinth_selected(context,operation,execution,Some(group)))}
    pub(super) fn labyrinth_check_prior(
        context: &Context, execution: &ExecutionAdmission,
    ) -> Result<crate::settings::labyrinth_legacy::LegacyOrigin, String> {
        let role = context.selected.as_ref().ok_or("隕落迷宮原角色缺失")?;
        let account = context.account_guard.as_ref().ok_or("隕落迷宮需要已保存账号")?;
        let original = execution.labyrinth_original()?;
        let aliases = account.reward_role_aliases(&context.account, context.channel.id(), role)
            .map_err(|error| error.to_string())?;
        let legacy = crate::settings::labyrinth_legacy::LegacyOrigin::capture(
            &original, aliases.identities()?.clone(),
        )?;
        let identity = crate::spending::identity(&context.account, context.channel.id(), role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let journal = crate::economic::Journal::for_role(&original.journal_path(), &identity, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        journal.labyrinth_preflight().map_err(|error|match error {
            crate::economic::Error::Pending=>"隕落迷宮原生尝试待核实，未查询或重发".into(),
            other=>other.to_string(),
        })?;
        Ok(legacy)
    }
    async fn run_labyrinth_selected(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,group:Option<crate::settings::cycle_groups::Original>)->LabyrinthTaskRun{
        let mut result=ResultSummary{task:"labyrinth",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:Vec::new(),observations:Vec::new()};
        let mut pending=false;let mut skipped=false;let mut report_data=None;let mut native_report=None;
        let mut work=async{
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let mut options=execution.labyrinth_options()?;if let Some(group)=&group{group.current()?;if group.options("reset_2day")?.preview{options.dry=true;}}
            // The original registered wrapper returns here before building its
            // reader, checking event switches or issuing any game query.
            if options.max_rooms==0{skipped=true;result.detail="隕落迷宮房间上限为0，未执行".into();return Ok::<(),String>(());}
            let session=context.session.as_ref().ok_or("隕落迷宮原Session缺失")?;
            let role=context.selected.as_ref().ok_or("隕落迷宮原角色缺失")?;
            let account=context.account_guard.as_ref().ok_or("隕落迷宮需要已保存账号")?;
            execution.labyrinth_public_preflight(account,&context.account,context.channel.id(),role)?;
            // A current map or new day cannot resolve a previous exploration.
            let _legacy=if options.writes(){pending=true;let legacy=Self::labyrinth_check_prior(context,execution)?;pending=false;Some(legacy)}else{None};
            if options.writes() && (group.is_none() || execution.interstellar_options()?.writes()) && execution.caretaker_exploration("labyrinth")?.is_none() {
                let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
                let journal=crate::economic::Journal::for_role(&execution.labyrinth_original()?.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.interstellar_pending().map_err(|e|e.to_string())? {
                    pending=true;
                    let _prior=Self::interstellar_check_prior(context,execution)?;
                    let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
                    let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                    let scope=RunScope::from_native(session,role,now,&clock)?;
                    let admission=self.bind_interstellar_selected(context,operation,execution,&scope,&clock,&Constraints::role_day(),group.clone())?.for_readback()?;
                    let check=Box::pin(session.run_interstellar(admission,&operation.cancel)).await.map_err(|e|e.to_string())?;
                    if check.pending || check.stopped.is_some() || journal.interstellar_pending().map_err(|e|e.to_string())? {
                        return Err("星际开拓旧账未结清，迷宫未启动".into());
                    }
                    self.active(operation)?;
                    pending=false;
                }
            }
            session.request(crate::codec::Codec::bundled().map_err(|error|error.to_string())?,crate::transport::RequestSpec{
                command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|error|error.to_string())?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;let constraints=Constraints::role_day();
            let admission=self.bind_labyrinth_selected(context,operation,execution,&scope,&clock,&constraints,group.clone())?;
            let report=match session.run_labyrinth(admission.clone(),&operation.cancel).await{
                Ok(report)=>report,Err(error)=>{pending=error.outcome!=crate::transport::Outcome::NotSent;return Err(error.to_string());}
            };
            result.done=report.done();pending=report.pending;skipped=report.preview;
            result.detail=report.detail();report_data=Some(report.evidence());
            let partial = (!report.preview && !report.idle && options.advance && !report.all_finished
                && !report.pending && report.stopped.is_none()).then(|| report.incomplete_reason().to_owned());
            let stopped=report.stopped.clone();
            native_report=Some((admission.clone(),report));
            if let Some(reason) = partial { return Err(reason); }
            if let Some(reason)=stopped{return Err(reason);}
            if pending{return Err("隕落迷宮原尝试待核实，未继续".into());}
            admission.current()?;self.active(operation)?;Ok(())
        }.await;
        let recorded=(||->Result<(),String>{
            if let Some(owner)=execution.caretaker_exploration("labyrinth")?{
                if let Some((admission,report))=&native_report{owner.report_labyrinth(admission,report,work.is_ok())?;}
                else if let Some(session)=&context.session{owner.finish_service_failure(session.scope_nonce(),pending)?;}
                else{owner.finish_before_actor(pending)?;}
            }Ok(())
        })();
        if let Err(error)=recorded{pending=true;work=Err(error);}
        if let Some(data)=report_data{result.evidence.push(data);}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);
        // Entering the final floor can finish a run without adding a room or a chest.
        result.kind = if pending {
            Kind::Pending
        } else if skipped {
            Kind::Skipped
        } else if work.is_err() {
            Kind::Failed
        } else if result.done > 0 || native_report.as_ref().is_some_and(|(_, report)| report.all_finished) {
            Kind::Completed
        } else {
            Kind::Ready
        };
        if let Err(reason)=work{if result.detail.is_empty(){result.detail=reason;}else{result.detail.push_str("；");result.detail.push_str(&reason);}}
        if result.detail.is_empty(){result.detail="隕落迷宮本次未发起战斗".into();}
        result.observations.push(Observation{label:"隕落迷宮".into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        LabyrinthTaskRun{summary:result,halt:incomplete,incomplete}
    }
}
