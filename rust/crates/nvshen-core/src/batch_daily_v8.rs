//! V8 uses the existing bounded batch sessions and its same DAILY reservation.
//! Public summaries are retained for history; settlement reads private reports.
use super::*;
use crate::daily_complete::StepDisposition;
impl Controller {
    pub(super) async fn execute_daily_complete_v8(&self,run_id:&str,index:usize,driver:Arc<dyn Driver>,
        account:SelectedLogin,admission:ExecutionAdmission,cancel:CancellationToken,work:Arc<Daily190>)->Result<(),String>{
        let owner=work.roles[index].clone();let binding=account.binding().cloned().ok_or("Original complete DAILY binding missing")?;
        if !owner.native_complete_v8()?{return Err("Original complete DAILY owner/version missing".into());}
        let order=owner.complete_keys_v8()?.to_vec();
        self.update(run_id,index,|row|{row.status=Status::Connecting;row.detail="Connecting original complete DAILY role".into();});
        let outcome=async{
            account.recheck().map_err(|e|e.to_string())?;
            let state=driver.clone().connect_selected(account,cancel.clone()).await?;
            let role=state.selected.as_ref().filter(|role|state.connected&&role.rid==binding.rid&&role.server_id==binding.server_id&&role.name==binding.name).cloned().ok_or("Complete DAILY connected role differs from reservation")?;
            self.update(run_id,index,|row|{row.status=Status::Running;row.connected=true;row.detail="Running complete DAILY native producers".into();});
            let mut results=Vec::new();let mut remaining=order.clone();let mut unresolved=false;let mut failed=false;
            for key in &order{
                if cancel.is_cancelled(){break;}
                if !owner.complete_step_may_begin_v8(key)?{
                    owner.complete_step_not_started_v8(key)?;continue;
                }
                let run=match driver.clone().run_daily_complete_v8(state.clone(),admission.clone(),owner.clone(),key.clone(),cancel.clone()).await{
                    Ok(run)=>run,Err(reason)=>{results.push(crate::free_rewards::ResultSummary::failure("actchain",reason));failed=true;break;},
                };
                results.push(run.summary);if run.pending{unresolved=true;break;}
                let fact=owner.complete_step_reported_v8(key)?.ok_or("Native complete DAILY producer returned without its private report")?;
                // Only facts already accepted by this actual owner determine
                // coverage; no fields in the public summary are consulted.
                let success=matches!(fact.disposition(),StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction)&&fact.remaining()==0;
                failed|=matches!(fact.disposition(),StepDisposition::ReadFailed|StepDisposition::ExplicitRejection|StepDisposition::HistoricalFence);
                if success{remaining.retain(|old|old!=key);}
            }
            if owner.finish_unstarted315().is_err(){unresolved=true;}
            let all_complete=remaining.is_empty()&&!unresolved&&!failed;
            let batch=Batch{role,generation:state.generation,resources:None,results,remaining,
                stop_reason:(!all_complete).then(||"Complete DAILY native chain is unfinished".into()),history_id:None,history_error:None,inventory:None,recruit180:vec![]};
            let record=Record::from_batch(&batch);let outcomes=record.results.clone();let id=record.id.clone();
            let path=admission.reward_admission().journal_path.with_file_name("run-history-v1.sqlite3");
            let saved=tokio::task::spawn_blocking(move||crate::history::Store::new(&path).append(&record)).await;
            let(history_id,history_error)=match saved{Ok(Ok(()))=>(Some(id),None),Ok(Err(reason))=>(None,Some(reason)),Err(_)=>(None,Some("Complete DAILY history persistence did not finish".into()))};
            self.update(run_id,index,|row|{
                row.status=if unresolved{Status::Pending}else if cancel.is_cancelled(){Status::Cancelled}else if failed{Status::Failed}else if all_complete{Status::Completed}else{Status::Incomplete};
                row.detail=if unresolved{"Original complete DAILY write/result remains unresolved; reservation and confirmed prefix retained".into()}else if all_complete{"Complete DAILY native chain confirmed".into()}else{"Complete DAILY confirmed prefix retained; selected steps remain unfinished".into()};
                row.remaining=batch.remaining;row.results=outcomes;row.history_id=history_id;row.history_error=history_error;
            });Ok::<(),String>(())
        }.await;
        if let Err(reason)=outcome{
            let(history_id,history_error)=save_failure(&binding,order,reason.clone(),&admission).await;
            self.update(run_id,index,|row|{row.status=if cancel.is_cancelled(){Status::Cancelled}else{Status::Failed};row.detail=reason;row.history_id=history_id;row.history_error=history_error;});
        }
        driver.disconnect().await?;self.update(run_id,index,|row|row.connected=false);Ok(())
    }
}
