//! Four adapters reuse the same Context/Operation and their existing senders.
use super::*;
use std::sync::Arc;
use crate::{daily_complete::DailyStep,daily_four::Facts,economic_callers::ExecutionAdmission,free_rewards::{Engine,Kind,ResultSummary},run_scope::{Constraints,NativeClockUse,RunScope}};
pub(crate) struct BeforeFacts{step:Arc<DailyStep>,reason:String,at:i64}
impl BeforeFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{if !self.step.same(step)||self.reason.is_empty(){return Err("Foreign original DAILY before-request failure".into());}step.read_original(step.nonce())?;step.check_native_time(self.at)}
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
}
impl LoginService{
    #[inline(never)]
    pub(super) fn run_complete_four_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<DailyStep>)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<super::daily_complete_service::CompleteDailyStepRun,String>>+Send+'a>>{Box::pin(self.run_complete_four(context,operation,execution,step))}
    async fn run_complete_four(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,step:Arc<DailyStep>)->Result<super::daily_complete_service::CompleteDailyStepRun,String>{
        self.active(operation)?;let role=context.selected.as_ref().ok_or("Original DAILY role missing")?;let account=context.account_guard.as_ref().ok_or("Original DAILY saved account missing")?;
        let session=context.session.as_ref().ok_or("Original DAILY connection missing")?;step.original_for(account,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;
        let selected=execution.bind_complete_four(step.clone())?;let checkpoint=session.actchain_checkpoint()?;
        session.complete_four_scope(Some(step.clone())).await.map_err(|e|e.to_string())?;
        let child:Result<(ResultSummary,Result<Facts,String>),String>=async{
            let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let at=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            step.check_native_time(at)?;let scope=RunScope::from_native(session,role,at,&sampled)?;
            match step.key(){
                "tower"=>{
                    let constraints=Constraints::role_day();constraints.hold_complete_daily(step.clone())?;
                    scope.prepare(session,&constraints,&operation.cancel).await.map_err(|e|e.to_string())?;
                    let engine=crate::tower::engine::TowerEngine::new(crate::tower::engine::Context{session,role,scope:&scope,clock:&sampled,admission:&selected,account:&context.account,channel:context.channel.id(),cancel:&operation.cancel})?;
                    let(summary,native)=engine.run_daily(step.clone()).await;Ok((summary,native.map(Facts::Tower)))
                },
                "fastcombat"=>{
                    let admission=selected.quickbattle_origin(&context.account,context.channel.id(),role,session,&scope,&sampled,Some(account))?;
                    let run=session.run_quickbattle_answer(admission,&operation.cancel).await?;
                    Ok((run.summary,run.daily.and_then(|facts|facts.ok_or("Original DAILY quick-battle facts missing".into())).map(Facts::Quick)))
                },
                "date"=>{
                    let admission=selected.hotel_date_origin(&context.account,context.channel.id(),role,session,&scope,&sampled)?;
                    let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
                    let journal=crate::receipts::Journal::new(&selected.reward_admission().journal_path).with_role_aliases(account.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?)?.with_helper_source(selected.reward_admission().legacy_source.as_deref())?.with_guildsecret_cross(selected.reward_admission().legacy_source.as_deref())?;
                    let engine=Engine::new(session,&journal,&identity,&operation.cancel)?;let(summary,native)=engine.hotel_date_answer(admission).await;
                    Ok((summary,native.and_then(|facts|facts.ok_or("Original DAILY date facts missing".into())).map(Facts::Date)))
                },
                "stonedun"=>{
                    let run=self.run_stonedun_task_in_context(context,operation,&selected).await;
                    let native=run.native.ok_or_else(||run.summary.detail.clone()).and_then(|report|report.into_daily(step.clone())).map(Facts::Stone);Ok((run.summary,native))
                },
                _=>Err("Foreign complete DAILY native adapter".into()),
            }
        }.await;
        let scope_closed=session.complete_four_scope(None).await.is_ok();
        let(mut summary,native)=match child{Ok((summary,native))=>(summary,native),Err(reason)=>{
            let task=crate::daily_four::KEYS.iter().copied().find(|key|*key==step.key()).ok_or("Original DAILY key missing")?;
            let facts=if checkpoint.unchanged(session){let facts=BeforeFacts{step:step.clone(),reason:reason.clone(),at:step.started_at()};facts.require_step(&step).map(|_|Facts::Before(facts))}else{Err(reason.clone())};
            (ResultSummary::failure(task,reason),facts)
        }};
        let reported=if scope_closed{native.and_then(|facts|step.report_four(facts))}else{Err("Original DAILY connection ended before native report".into())};
        let pending=reported.is_err();if let Err(reason)=reported{summary.kind=Kind::Pending;summary.remaining_rewards=summary.remaining_rewards.max(1);summary.detail.push_str(&format!("; original DAILY native facts unresolved: {reason}"));}
        Ok(super::daily_complete_service::CompleteDailyStepRun{summary,pending})
    }
}
