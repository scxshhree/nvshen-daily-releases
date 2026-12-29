//! Real V8 reservation fixture entry; never constructs a DailyStep itself.
use super::*;
pub(crate) struct ReviewDailyRun {
    pub(crate) step:Arc<DailyStep>,pub(crate) foreign:Arc<DailyStep>,
    pub(crate) summary:ResultSummary,pub(crate) facts:Option<DailyPyramidFacts>,
}
impl LoginService {
    pub(crate) async fn pyramid_review_run_daily(&self,execution:&ExecutionAdmission,
        owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel_before_actor:bool)->Result<ReviewDailyRun,String> {
        let operation=self.begin()?;
        let work=async {
            let held=self.context.lock().await;let context=held.as_ref().ok_or("Original review Context missing")?;
            let session=context.session.as_ref().ok_or("Original review Session missing")?;
            let role=context.selected.as_ref().ok_or("Original review role missing")?;
            let guard=context.account_guard.as_ref().ok_or("Original review account missing")?;
            let role_lease=context.role_lease.as_ref().ok_or("Original review role lease missing")?;
            owner.original_for(execution,guard,&context.account,context.channel.id(),role)?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
            let finalizer=owner.begin_complete_step_v8("$finalizer",execution,guard,&context.account,context.channel.id(),role,session,&clock,&operation.cancel,
                context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease.dispatch_role_witness(role.rid,&role.server_id)?)?;
            let journal=crate::receipts::Journal::new(&execution.reward_admission().journal_path);
            let engine=crate::free_rewards::Engine::new(session,&journal,finalizer.identity(),&operation.cancel)?;
            let finalized=engine.run_daily_finalizer(finalizer.clone(),role).await;
            finalizer.report_finalizer(finalized.native?)?;
            if !owner.complete_step_may_begin_v8("actclaim")? {return Err(format!("Real finalizer did not permit original pyramid tail: kind={:?} done={} detail={} evidence={}",finalized.summary.kind,finalized.summary.done,finalized.summary.detail,serde_json::to_string(&finalized.summary.evidence).unwrap_or_default()));}
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
            let step=owner.begin_complete_step_v8("actclaim",execution,guard,&context.account,context.channel.id(),role,session,&clock,&operation.cancel,
                context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease.dispatch_role_witness(role.rid,&role.server_id)?)?;
            if cancel_before_actor {operation.cancel.cancel();}
            let run=self.daily_pyramid_task_boxed(context,&operation,execution,step.clone(),&clock).await;
            Ok::<_,String>(ReviewDailyRun{step,foreign:finalizer,summary:run.summary,facts:run.daily})
        }.await;self.finish(&operation);work
    }
}
