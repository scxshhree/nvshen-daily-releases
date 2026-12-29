//! A bound DAILY role runs the same original recruit task body and native Actor.
use super::*;
use std::sync::Arc;
use crate::care::runtime_store::daily190::DailyRole190;
impl LoginService {
    #[inline(never)]
    pub(crate) fn run_daily_recruit190(
        &self,
        generation: u64,
        execution: crate::tasks::ExecutionAdmission,
        owner: Arc<DailyRole190>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<RecruitNativeFacts180, String>> + Send + '_>> {
        Box::pin(self.run_daily_recruit190_owned(generation, execution, owner))
    }

    async fn run_daily_recruit190_owned(&self,generation:u64,execution:crate::tasks::ExecutionAdmission,
        owner:Arc<DailyRole190>)->Result<RecruitNativeFacts180,String> {
        let operation=self.begin()?;
        let result=async {
            let mut held=self.context.lock().await;
            let context=held.as_mut().filter(|context|context.generation==generation).ok_or("Original DAILY Context changed")?;
            let role=context.selected.clone().ok_or("Original DAILY role missing")?;
            let guard=context.account_guard.clone().ok_or("Original DAILY saved account guard missing")?;
            owner.current_for(&execution,&guard,&context.account,context.channel.id(),&role)?;
            super::super::legacy_process::ensure_absent()?;
            self.active(&operation)?;self.check_policy(&operation).await?;
            self.license.lock().await.check(&context.account,&role,chrono::Utc::now().timestamp())
                .map_err(|error|error.to_string())?;
            self.active(&operation)?;
            if execution.recruit_options()?.normalized_values()["dry_run"]!=true {
                context.assets=None;context.activities=None;context.activity_details.clear();
            }
            let run=self.run_recruit_task_in_context190(context,&operation,&execution,recruit_read_admission::Purpose::Daily,Some(owner.clone())).await;
            let facts=run.native.ok_or_else(||run.summary.detail.clone())?;
            facts.check_original(&execution,&context.account,context.channel.id(),&role)?;
            facts.require_daily_owner190(&owner)?;Ok(facts)
        }.await;
        self.finish(&operation);result
    }
}
