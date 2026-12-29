//! Uses the actual V8 begin and the actual DAILY Element producer, no fake step.
use super::*;
pub(crate) struct ReviewDailyRun {pub(crate) step:Arc<crate::daily_complete::DailyStep>,pub(crate) summary:ResultSummary,pub(crate) facts:Option<DailyElementFacts>}
impl LoginService {
    pub(crate) async fn element_review_run_daily(&self,execution:&ExecutionAdmission,
        owner:Arc<crate::care::runtime_store::daily190::DailyRole190>)->Result<ReviewDailyRun,String>{
        let operation=self.begin()?;
        let work=async {
            let held=self.context.lock().await;let context=held.as_ref().ok_or("Original review Context missing")?;
            let session=context.session.as_ref().ok_or("Original review Session missing")?;
            let role=context.selected.as_ref().ok_or("Original review role missing")?;
            let guard=context.account_guard.as_ref().ok_or("Original review account missing")?;
            let role_lease=context.role_lease.as_ref().ok_or("Original review role lease missing")?;
            owner.original_for(execution,guard,&context.account,context.channel.id(),role)?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
            let step=owner.begin_complete_step_v8("element",execution,guard,&context.account,context.channel.id(),role,session,&clock,&operation.cancel,
                context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease.dispatch_role_witness(role.rid,&role.server_id)?)?;
            let run=self.element_task_daily_boxed(context,&operation,execution,step.clone()).await;
            Ok::<_,String>(ReviewDailyRun{step,summary:run.summary,facts:run.facts})
        }.await;self.finish(&operation);work
    }
}
