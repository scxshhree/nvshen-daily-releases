//! DAILY reservations share the existing bounded controller and cleanup lifecycle.
use super::*;
#[path="batch_daily_v8.rs"]
mod complete_v8;
use crate::care::{planner::Plan,runtime_store::{Store,Reservation,daily190::{DailyExecution190,DailyRole190}}};

pub(super) struct Daily190 {
    store:Store,reservation:Reservation,execution:DailyExecution190,
    roles:Vec<Arc<DailyRole190>>,commit:Mutex<()>,
}
impl Daily190 {
    pub(super) fn stop(&self)->Result<(),String> {
        let _commit=self.commit.lock().map_err(|_|"Original DAILY finalizer unavailable")?;
        let snapshot=self.store.snapshot()?;
        if snapshot.is_enabled() {self.store.set_enabled(snapshot.revision.as_deref(),false)?;}
        Ok(())
    }
    pub(super) fn finish(&self)->Result<(),String> {
        let _commit=self.commit.lock().map_err(|_|"Original DAILY finalizer unavailable")?;
        for owner in &self.roles {let _=owner.finish_unstarted315();}
        self.execution.settle(&self.reservation).map(|_|())
    }
}
fn catalog190(keys:&[String])->Result<(),String> {
    let runnable=crate::plan(keys)?.runnable;
    #[cfg(all(test,windows))]
    let runnable=runnable||crate::tasks::recruit_entry180_fixture::admitted(keys);
    if !runnable {return Err("DAILY native task remains disabled until complete qualification".into());}
    Ok(())
}
impl Controller {
    pub(crate) fn start_daily_recruit190(&self,request:Request,store:Store,plan:&Plan)->Result<String,String> {
        self.start_daily_owned190(request,store,plan,None)
    }
    pub(super) fn start_daily_owned190(&self,request:Request,store:Store,plan:&Plan,
        turn:Option<(&str,&crate::login::service::SchedulerTime)>)->Result<String,String> {
        if request.mode!=Mode::LoginOnly||!request.keys.is_empty() {return Err("DAILY batch cannot carry manual task keys".into());}
        request.validate()?;
        let summaries=request.accounts.iter().map(|(summary,_)|summary.clone()).collect::<Vec<_>>();
        plan.daily_accounts190(&summaries)?;
        let mut selected=Vec::with_capacity(request.accounts.len());let mut native_keys=Vec::new();
        for (summary,account) in request.accounts.iter() {
            let binding=account.binding.as_ref().ok_or("DAILY selected role missing")?;
            let role=crate::login::gateway::Role {rid:binding.rid,server_id:binding.server_id.clone(),name:binding.name.clone(),level:0};
            let guard=request.accounts.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or("DAILY original account owner missing")?;
            let identity=crate::spending::identity(&account.account,account.channel.id(),role.rid,&role.server_id).map_err(|error|error.to_string())?;
            let native=plan.daily_native_keys315(&identity)?;
            for key in &native {if !native_keys.contains(key) {native_keys.push(key.clone());}}
            if native.iter().any(|key|key=="recruit") {request.admission.recruit_public_preflight180(&guard,&account.account,account.channel.id(),&role)?;}
            if native.iter().any(|key|key=="arena") {request.admission.arena315_public_preflight(&guard,&account.account,account.channel.id(),&role)?;}
            if native.iter().any(|key|key=="guildboss") {request.admission.guildboss_daily_preflight(&guard,&account.account,account.channel.id(),&role)?;}
            selected.push((guard,account.account.to_string(),account.channel.id().to_owned(),role));
        }
        if native_keys.is_empty() {return Err("This DAILY plan has no native admitted step; no reservation consumed".into());}
        catalog190(&native_keys)?;
        let mut state=self.state.lock().map_err(|_|"Batch state unavailable")?;
        if self.power_is_paused() || state.closing||state.snapshot.active||!state.drivers.is_empty()||state.care_work.is_some()
            ||match (&state.caretaker_turn,turn) {
                (None,None)=>false,
                (Some(owner),Some((id,_)))=>owner.owner!=id||owner.probe.is_some()||owner.run_id.is_some()
                    ||state.caretaker.as_ref().is_none_or(|work|work.id()!=id||work.is_cancelled()),
                _=>true,
            }||state.caretaker.as_ref().is_some_and(|owner|owner.is_cancelled()) {
            return Err("Original batch or caretaker cleanup still owns the sessions".into());
        }
        request.accounts.recheck().map_err(|error|error.to_string())?;
        let mut drivers=Vec::with_capacity(request.accounts.len());
        for _ in request.accounts.iter() {
            let driver=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||(self.factory)()))
                .map_err(|_|"DAILY driver factory panicked")??;
            if turn.is_some() {state.caretaker_turn.as_mut().expect("checked original caretaker turn").unpublished.push(driver.clone());}
            drivers.push(driver);
        }
        let check=|| {
            if let Some((_,clock))=turn {clock.fresh_seconds()?;}
            for (guard,account,channel,role) in &selected {
                let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|error|error.to_string())?;
                let native=plan.daily_native_keys315(&identity)?;
                if native.iter().any(|key|key=="recruit") {
                    request.admission.recruit_public_preflight180(guard,account,channel,role)?;
                }
                if native.iter().any(|key|key=="arena") {request.admission.arena315_public_preflight(guard,account,channel,role)?;}
                if native.iter().any(|key|key=="guildboss") {request.admission.guildboss_daily_preflight(guard,account,channel,role)?;}
            }
            Ok(())
        };
        let snapshot=store.snapshot()?;
        let(reservation,execution)=store.reserve_daily190(snapshot.revision.as_deref(),plan,&request.admission,&request.accounts,&check)?;
        let roles=selected.into_iter().map(|(guard,account,channel,role)|execution.select(guard,&account,&channel,&role))
            .collect::<Result<Vec<_>,_>>()?;
        let work=Arc::new(Daily190 {store,reservation,execution,roles,commit:Mutex::new(())});
        let id=uuid::Uuid::new_v4().to_string();
        state.snapshot=Snapshot {run_id:Some(id.clone()),mode:Some(Mode::Tasks),active:true,holds_sessions:true,
            concurrency:request.concurrency,keys:native_keys,rows:request.accounts.iter().enumerate().map(|(index,(summary,account))|Row {
                id:summary.id.clone(),account:summary.account.clone(),channel:summary.channel,role:account.binding.clone().unwrap(),
                status:Status::Queued,phase:"idle".into(),connected:false,detail:"Waiting for native DAILY step".into(),
                results:vec![],steps:vec![],remaining:work.roles[index].keys().to_vec(),history_id:None,history_error:None,resources_queried:0,
            }).collect(),..Snapshot::default()};
        state.cancel=CancellationToken::new();state.preserve_care_intent=false;state.completion=Some((id.clone(),tokio::sync::watch::channel(false).0));
        state.drivers=drivers.clone();state.care_work=Some(CareWork::Daily190(work.clone()));
        if let Some((owner,_))=turn {
            let current=state.caretaker_turn.as_mut().expect("checked original caretaker turn");
            debug_assert_eq!(current.owner,owner);current.run_id=Some(id.clone());current.unpublished.clear();
        }
        let cancel=state.cancel.clone();let this=self.clone();let run_id=id.clone();
        tokio::spawn(async move {this.dispatch(run_id,request,drivers,cancel,Some(CareWork::Daily190(work))).await;});
        Ok(id)
    }
    pub(super) async fn execute_daily_one190(&self,run_id:&str,index:usize,driver:Arc<dyn Driver>,
        account:SelectedLogin,admission:ExecutionAdmission,cancel:CancellationToken,work:Arc<Daily190>)->Result<(),String> {
        if work.roles[index].native_complete_v8()?{return self.execute_daily_complete_v8(run_id,index,driver,account,admission,cancel,work).await;}
        let owner=work.roles[index].clone();let binding=account.binding().cloned().ok_or("Original DAILY binding missing")?;
        if owner.native_keys315().is_empty() {
            owner.finish_unstarted315()?;driver.disconnect().await?;
            self.update(run_id,index,|row| {row.status=Status::Incomplete;row.connected=false;
                row.detail="Original DAILY excludes native steps; other steps were not started".into();row.remaining=owner.keys().to_vec();});
            return Ok(());
        }
        self.update(run_id,index,|row| {row.status=Status::Connecting;row.detail="Connecting original DAILY role".into();});
        let outcome=async {
            account.recheck().map_err(|error|error.to_string())?;
            let state=driver.clone().connect_selected(account,cancel.clone()).await?;
            let role=state.selected.as_ref().filter(|role|state.connected&&role.rid==binding.rid
                &&role.server_id==binding.server_id&&role.name==binding.name).cloned().ok_or("DAILY connected role differs from reservation")?;
            if cancel.is_cancelled() {return Err("DAILY cancelled before task body".into());}
            self.update(run_id,index,|row| {row.status=Status::Running;row.connected=true;row.detail="Running original native DAILY steps".into();});
            let mut results=Vec::new();let mut remaining=owner.keys().to_vec();let mut recruit180=Vec::new();let mut unresolved=false;
            for key in owner.native_keys315() {
                if cancel.is_cancelled() {break;}
                let step:Result<bool,String>=async {
                let complete=match key.as_str() {
                    "recruit"=>{
                        let facts=driver.clone().run_daily190(state.clone(),admission.clone(),owner.clone(),cancel.clone()).await?;
                        facts.check_original(&admission,owner.account190(),owner.channel190(),&role)?;
                        #[cfg(test)]
                        if !facts.completed()||!facts.daily_quest_complete() {
                            eprintln!("[timer-native-recruit-result] facts={}",facts.evidence());
                        }
                        unresolved=facts.pending();if !unresolved {owner.report(&facts)?;}
                        let complete=!unresolved&&facts.completed()&&facts.daily_quest_complete();
                        results.push(facts.summary190());recruit180.push(facts);complete
                    },
                    "arena"=>{
                        let facts=driver.clone().run_daily_arena315(state.clone(),admission.clone(),owner.clone(),cancel.clone()).await?;
                        facts.check_original(&admission,owner.account190(),owner.channel190(),&role)?;
                        unresolved=facts.pending();if !unresolved {owner.report_arena315(&facts)?;}
                        let complete=!unresolved&&facts.daily_complete();results.push(facts.summary());complete
                    },
                    "guildboss"=>{
                        let facts=driver.clone().run_daily_guildboss(state.clone(),admission.clone(),owner.clone(),cancel.clone()).await?;
                        facts.check_original(&admission,owner.account190(),owner.channel190(),&role)?;
                        unresolved=facts.pending();if !unresolved {owner.report_guildboss(&facts)?;}
                        let complete=!unresolved&&facts.daily_complete();results.push(facts.summary());complete
                    },
                    _=>return Err("Unadmitted DAILY step reached native dispatcher".into()),
                };
                Ok(complete)
                }.await;
                let complete=match step {Ok(complete)=>complete,Err(error)=>{
                    let task=match key.as_str() {"recruit"=>"recruit","arena"=>"arena","guildboss"=>"guildboss",_=>return Err(error)};
                    results.push(crate::free_rewards::ResultSummary::failure(task,error));break;
                }};
                if complete {remaining.retain(|remaining|remaining!=key);}
                if unresolved||!complete {break;}
            }
            let _=owner.finish_unstarted315();
            let all_complete=remaining.is_empty()&&!unresolved;
            let failed=results.iter().any(|row|row.kind==Kind::Failed);
            let batch=Batch {role,generation:state.generation,resources:None,results,remaining,
                stop_reason:(!all_complete).then(||"Other original DAILY steps remain pending".into()),
                history_id:None,history_error:None,inventory:None,recruit180};
            let record=Record::from_batch(&batch);let outcomes=record.results.clone();let history_id=record.id.clone();
            let path=admission.reward_admission().journal_path.with_file_name("run-history-v1.sqlite3");
            let history=tokio::task::spawn_blocking(move ||crate::history::Store::new(&path).append(&record)).await;
            let (history_id,history_error)=match history {Ok(Ok(()))=>(Some(history_id),None),
                Ok(Err(error))=>(None,Some(error)),Err(_)=>(None,Some("DAILY history persistence did not finish".into()))};
            self.update(run_id,index,|row| {row.status=if unresolved{Status::Pending}else if cancel.is_cancelled(){Status::Cancelled}else if failed {Status::Failed}
                    else if all_complete {Status::Completed}else{Status::Incomplete};
                row.detail=if unresolved {"Original native wire unresolved; confirmed prefix retained and DAILY reservation held".into()}
                    else if all_complete {"Original native DAILY steps confirmed".into()}
                    else {"Confirmed native prefix retained; remaining daily steps uncompleted".into()};
                row.remaining=batch.remaining;row.results=outcomes;row.history_id=history_id;row.history_error=history_error;});
            Ok::<(),String>(())
        }.await;
        if let Err(error)=outcome {
            let (history_id,history_error)=save_failure(&binding,owner.native_keys315().to_vec(),error.clone(),&admission).await;
            self.update(run_id,index,|row| {row.status=if cancel.is_cancelled(){Status::Cancelled}else{Status::Failed};row.detail=error;
                row.history_id=history_id;row.history_error=history_error;});
        }
        driver.disconnect().await?;self.update(run_id,index,|row|row.connected=false);Ok(())
    }
}
