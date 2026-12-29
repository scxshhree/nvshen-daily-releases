//! Original saved account Context/Operation; public activation is independent.
use super::*;
use crate::{
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, ResultSummary},
    run_scope::{Constraints, NativeClockUse, RunScope},
};
use serde_json::json;
pub(super) struct GemrealmRun {
    pub(super) summary: ResultSummary,
    pub(super) halt: bool,
    pub(super) incomplete: bool,
}
impl LoginService {
    pub(crate) fn inspect_auto_gem_foreground(
        &self, guard: &crate::accounts::AccountGuard, account: &str, channel: crate::login::Channel,
        binding: &crate::accounts::Binding,
    ) -> Result<Option<(Snapshot, u64)>, String> {
        self.inspect_saved_foreground(guard, account, channel, binding)
    }

    pub(crate) async fn run_auto_gem_foreground(
        &self, generation: u64, revision: u64, role: Role,
        execution: ExecutionAdmission, cancel: CancellationToken,
    ) -> Result<crate::tasks::Batch, String> {
        if execution.gem_auto_occupy().is_none() {
            return Err("前台连接只允许本次自动上宝石操作".into());
        }
        let reward = execution.reward_admission().clone();
        self.run_tasks_inner(vec!["gemrealm".into()], generation, role.rid, role.server_id,
            reward, Some(execution), recruit_read_admission::Purpose::Manual, true, Some(revision),
            Some(cancel)).await
    }

    #[inline(never)]
    pub(super) fn gemrealm_task_boxed<'a>(
        &'a self,
        context: &'a Context,
        operation: &'a Operation,
        execution: &'a ExecutionAdmission,
        task: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = GemrealmRun> + Send + 'a>> {
        Box::pin(self.gemrealm_context(context, operation, execution, task))
    }
    async fn gemrealm_context(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        task: &str,
    ) -> GemrealmRun {
        let mut reported = false;
        let work=async{self.active(operation)?;let options=execution.gemrealm_options(task)?;let role=context.selected.as_ref().ok_or("寶石秘境原角色缺失")?;let account=context.account_guard.as_ref().ok_or("寶石秘境需要原已保存账号")?;
            execution.gemrealm_public_preflight(account,&context.account,context.channel.id(),role,task)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("寶石秘境原Session缺失")?;
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&sampled)?;let admission=self.bind_gemrealm(context,operation,execution,&scope,&sampled,&Constraints::role_day(),task)?;
            let report=session.run_gemrealm(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;if let Some(owner)=execution.caretaker_exploration("gem")?{owner.report_gemrealm(&admission,&report)?;reported=true;}
            let incomplete=report.pending||report.stopped.is_some()||!options.dry&&!report.satisfied;
            let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry{Kind::Queried}else if report.closed||report.idle&&report.fights+report.resumed+report.bought==0{Kind::Skipped}else if report.satisfied{Kind::Completed}else{Kind::Deferred};
            let done=(report.fights+report.resumed) as usize;
            let title=if options.auto_occupy.is_some(){"自动上宝石"}else{"寶石秘境"};
            let detail=format!("{}已确认挑战{}、续战{}、购买次数{}，胜{} / 未通关{}{}",title,report.fights,report.resumed,report.bought,report.wins,report.losses,report.stopped.as_ref().map_or_else(||report.reason.as_ref().map_or(String::new(),|s|format!("；{s}")),|e|format!("；{e}；原不明操作保留且未重发")));
            Ok::<_,String>(GemrealmRun{summary:ResultSummary{task:options.task.key(),kind,done,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"last":report.last,"closed":report.closed,"satisfied":report.satisfied,"pending":report.pending,"resumed":report.resumed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
        }.await;
        if !reported {
            if let Ok(Some(owner)) = execution.caretaker_exploration("gem") {
                if let Some(session) = &context.session {
                    let _ = owner.finish_service_failure(session.scope_nonce(), true);
                } else {
                    let _ = owner.finish_before_actor(true);
                }
            }
        }
        work.unwrap_or_else(|detail| GemrealmRun {
            summary: ResultSummary::failure(
                if task == "gemrealm" {
                    "gemrealm"
                } else {
                    "gemrealm"
                },
                detail,
            ),
            halt: true,
            incomplete: true,
        })
    }

    #[cfg(all(test, windows))]
    pub(crate) async fn gemrealm_original_service_fixture(
        &self,
        execution: ExecutionAdmission,
        task: &str,
    ) -> Result<ResultSummary, String> {
        let operation = self.begin()?;
        let work = async {
            self.active(&operation)?;
            self.check_policy(&operation).await?;
            let held = self.context.lock().await;
            let context = held
                .as_ref()
                .ok_or("Original practise/primus Context missing")?;
            let role = context
                .selected
                .as_ref()
                .ok_or("Original practise/primus role missing")?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.active(&operation)?;
            Ok(self
                .gemrealm_task_boxed(context, &operation, &execution, task)
                .await
                .summary)
        }
        .await;
        self.finish(&operation);
        work
    }
}
