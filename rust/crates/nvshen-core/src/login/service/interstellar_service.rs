//! Saved manual/batch execution reaches the same sole native Actor producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
pub(super) struct InterstellarTaskRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    #[inline(never)]
    pub(super) fn interstellar_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=InterstellarTaskRun>+Send+'a>>{
        Box::pin(self.run_interstellar_context(context,operation,execution))
    }
    async fn run_interstellar_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->InterstellarTaskRun{
        self.run_interstellar_selected(context,operation,execution,None).await
    }
    #[inline(never)]pub(super) fn interstellar_group_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,group:crate::settings::cycle_groups::Original)->std::pin::Pin<Box<dyn std::future::Future<Output=InterstellarTaskRun>+Send+'a>>{Box::pin(self.run_interstellar_selected(context,operation,execution,Some(group)))}
    pub(super) fn interstellar_check_prior(
        context: &Context, execution: &ExecutionAdmission,
    ) -> Result<crate::settings::interstellar_legacy::LegacyOrigin, String> {
        let role = context.selected.as_ref().ok_or("星際開拓原角色缺失")?;
        let account = context.account_guard.as_ref().ok_or("星際開拓需要已保存账号")?;
        let original = execution.interstellar_original()?;
        let aliases = account.reward_role_aliases(&context.account, context.channel.id(), role)
            .map_err(|error| error.to_string())?;
        let legacy = crate::settings::interstellar_legacy::LegacyOrigin::capture_role(
            &original, aliases.identities()?.clone(), &role.name,
        )?;
        let identity = crate::spending::identity(&context.account, context.channel.id(), role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        let journal = crate::economic::Journal::for_role(&original.journal_path(), &identity, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        if journal.interstellar_pending().map_err(|error| error.to_string())? &&
            journal.pending_star_team().map_err(|e|e.to_string())?.is_none() {
            return Err("星際開拓原生尝试待核实，未查询或重发".into());
        }
        Ok(legacy)
    }
    async fn run_interstellar_selected(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,group:Option<crate::settings::cycle_groups::Original>)->InterstellarTaskRun{
        let mut result=ResultSummary{task:"interstellar",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:Vec::new(),observations:Vec::new()};
        let mut pending=false;let mut skipped=false;let mut report_data=None;let mut native_report=None;
        #[cfg(all(test,windows))]let mut care_phase="entry";
        let mut work=async{
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            #[cfg(all(test,windows))]{care_phase="effective-options";}
            let mut options=execution.interstellar_options()?;if let Some(group)=&group{group.current()?;if group.options("reset_2day")?.preview{options.dry=true;}}
            // The original registered wrapper returns here before building its
            // reader, checking rounds/other switches or issuing any game query.
            if options.floors==0{skipped=true;result.detail="星際開拓层数上限为0，未执行".into();return Ok::<(),String>(());}
            let session=context.session.as_ref().ok_or("星際開拓原Session缺失")?;
            let role=context.selected.as_ref().ok_or("星際開拓原角色缺失")?;
            let account=context.account_guard.as_ref().ok_or("星際開拓需要已保存账号")?;
            #[cfg(all(test,windows))]{care_phase="saved-account-preflight";}
            execution.interstellar_public_preflight(account,&context.account,context.channel.id(),role)?;
            // A current map or new day cannot resolve a previous exploration.
            #[cfg(all(test,windows))]{care_phase="original-attempts";}
            let _legacy=if options.writes(){pending=true;let legacy=Self::interstellar_check_prior(context,execution)?;pending=false;Some(legacy)}else{None};
            #[cfg(all(test,windows))]{care_phase="selected-role-read";}
            if options.writes() && (group.is_none() || execution.labyrinth_options()?.writes()) && execution.caretaker_exploration("interstellar")?.is_none() {
                let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
                let journal=crate::economic::Journal::for_role(&execution.interstellar_original()?.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.labyrinth_pending().map_err(|e|e.to_string())? {
                    pending=true;
                    let _prior=Self::labyrinth_check_prior(context,execution)?;
                    let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
                    let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                    let scope=RunScope::from_native(session,role,now,&clock)?;
                    let admission=self.bind_labyrinth_selected(context,operation,execution,&scope,&clock,&Constraints::role_day(),group.clone())?.for_readback()?;
                    let check=Box::pin(session.run_labyrinth(admission,&operation.cancel)).await.map_err(|e|e.to_string())?;
                    if check.pending || check.stopped.is_some() || journal.labyrinth_pending().map_err(|e|e.to_string())? {
                        return Err("迷宫旧账未结清，星际开拓未启动".into());
                    }
                    self.active(operation)?;
                    pending=false;
                }
            }
            session.request(crate::codec::Codec::bundled().map_err(|error|error.to_string())?,crate::transport::RequestSpec{
                command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|error|error.to_string())?;
            #[cfg(all(test,windows))]{care_phase="native-time";}
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;let constraints=Constraints::role_day();
            #[cfg(all(test,windows))]{care_phase="bind-native-admission";}
            let admission=self.bind_interstellar_selected(context,operation,execution,&scope,&clock,&constraints,group.clone())?;
            #[cfg(all(test,windows))]{care_phase="native-actor";}
            let report=match session.run_interstellar(admission.clone(),&operation.cancel).await{
                Ok(report)=>report,Err(error)=>{pending=error.outcome!=crate::transport::Outcome::NotSent;return Err(error.to_string());}
            };
            result.done=report.battles as usize;pending=report.pending;skipped=report.preview;
            result.detail=report.detail();report_data=Some(report.evidence());
            let stopped=report.stopped.clone();
            native_report=Some((admission.clone(),report));
            if let Some(reason)=stopped{return Err(reason);}
            if pending{return Err("星際開拓原尝试待核实，未继续".into());}
            admission.current()?;self.active(operation)?;Ok(())
        }.await;
        #[cfg(all(test,windows))]if let Err(error)=&work{eprintln!("[interstellar-caretaker-first-refusal] phase={care_phase} error={error} pending={pending} native_report={}",native_report.is_some());}
        let recorded=(||->Result<(),String>{
            if let Some(owner)=execution.caretaker_exploration("interstellar")?{
                if let Some((admission,report))=&native_report{owner.report_interstellar(admission,report,work.is_ok())?;}
                else if let Some(session)=&context.session{owner.finish_service_failure(session.scope_nonce(),pending)?;}
                else{owner.finish_before_actor(pending)?;}
            }Ok(())
        })();
        if let Err(error)=recorded{pending=true;work=Err(error);}
        if let Some(data)=report_data{result.evidence.push(data);}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);
        let terminal=native_report.as_ref().is_some_and(|(_,report)|report.all_finished);
        result.kind=if pending{Kind::Pending}else if skipped{Kind::Skipped}else if work.is_err(){Kind::Failed}else if result.done==0&&!terminal{Kind::Ready}else{Kind::Completed};
        if let Err(reason)=work{if result.detail.is_empty(){result.detail=reason;}else{result.detail.push_str("；");result.detail.push_str(&reason);}}
        if result.detail.is_empty(){result.detail="星際開拓本次未发起战斗".into();}
        result.observations.push(Observation{label:"星際開拓".into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        InterstellarTaskRun{summary:result,halt:incomplete,incomplete}
    }
}
