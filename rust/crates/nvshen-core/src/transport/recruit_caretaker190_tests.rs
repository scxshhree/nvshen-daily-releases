//! Real existing scheduler reservation + queued native TCP tests, authored UNRUN.
use super::*;
#[path="recruit_timer202_tests.rs"]
mod timer202;
#[path="recruit_mixed210_tests.rs"]
mod mixed210;
use crate::care::runtime_store::{Store as RuntimeStore,daily190::{DailyExecution190,DailyRole190}};

fn timer_recruit_seed315()->Value {
    // This peer begins a FRESH daily round. A same-day done row without a retry
    // correctly has no DAILY work, so it cannot seed this recruitment-only test.
    // Keep every unsupported step. This recruitment-only TCP peer explicitly
    // excludes the other two now-available native consumers.
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let previous=chrono::DateTime::from_timestamp(i64::from(NOW).checked_sub(86400).unwrap(),0).unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut state=json!({"schema":1,"enabled":true,"roles":{}});
    state["roles"][identity]=json!({"daily_day":previous,"daily_state":"done","daily_next_at":NOW-1,
        "daily_attempts":0,"daily_attempt_day":previous,"daily_blocked":{"arena":"Original recruitment-only peer excludes arena","guildboss":"Original recruitment-only peer excludes guildboss"}});
    state
}
fn timer_recruit315(root:&Path)->RuntimeStore {
    let mut state=timer_recruit_seed315();
    // Current V8 has all 27 producers. This saved same-day retry selects the
    // real sign read and recruitment; unrelated native producers stay outside
    // this focused peer rather than being called "unsupported".
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let today=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    state["roles"][&identity]["daily_day"]=json!(today);
    state["roles"][&identity]["daily_attempt_day"]=json!(today);
    state["roles"][&identity]["daily_retry"]=json!(["sign","recruit"]);
    state["roles"][&identity]["daily_finalization_blocked"]=json!(true);
    let path=root.join("caretaker.protected");
    fs::write(&path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":state,"pending":null})).unwrap()).unwrap()).unwrap();
    RuntimeStore::new(path).unwrap()
}

fn assert_timer_recruit_first_plan315(runtime:&RuntimeStore,accounts:&Path,settings:&Store) {
    let accounts=AccountStore::new(accounts.to_path_buf()).snapshot().unwrap();
    let care=settings.snapshot().unwrap().care;
    let snapshot=runtime.snapshot().unwrap();
    let before=snapshot.ledger.value().clone();
    let plan=snapshot.plan_native315(&accounts.accounts,&care,i64::from(NOW)).unwrap().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    assert_eq!(plan.kind(),"daily","the original first turn must be DAILY, not maintenance");
    assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["recruit"]);
    assert!(plan.daily_keys190(&identity).unwrap().iter().any(|key|key=="sign"));
    assert!(!plan.daily_keys190(&identity).unwrap().iter().any(|key|key=="arena"));
    assert!(!plan.daily_keys190(&identity).unwrap().iter().any(|key|key=="guildboss"));
    assert_eq!(snapshot.ledger.value()["roles"][&identity]["daily_blocked"]["guildboss"],"Original recruitment-only peer excludes guildboss");
    assert_eq!(snapshot.ledger.value(),&before,"planning cannot mutate original runtime state");
}

fn timer_recruit_care315(dispatch:bool)->Value {
    let mut care=crate::care::defaults();
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for kind in ["gem","goldtouch","exploration"] {care[kind]["enabled"]=json!(false);}
    care["dispatch"]["enabled"]=json!(dispatch);care["dispatch"]["idle_enabled"]=json!(false);care
}
fn timer_recruit_account315()->crate::accounts::Summary {
    crate::accounts::Summary {id:"recruit-timer315".into(),account:"recruit71".into(),channel:Channel::Gjx,
        note:String::new(),enabled:true,has_password:true,primary_role:Some(crate::accounts::Binding {
            rid:7,server_id:"ns_300".into(),name:"Fixture".into()})}
}
#[test]
fn timer315_fresh_original_seed_keeps_all_daily_steps_and_excludes_only_native_arena() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let account=timer_recruit_account315();let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    for dispatch in [false,true] {
        let care=timer_recruit_care315(dispatch);let state=timer_recruit_seed315();
        let before=state.clone();let ledger=crate::care::planner::Ledger::from_value(state).unwrap();
        let plan=ledger.plan_native315(std::slice::from_ref(&account),&care,i64::from(NOW)).unwrap().unwrap();
        assert_eq!(plan.kind(),"daily");assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["recruit"]);
        let baseline=crate::care::planner::Ledger::from_value(json!({"schema":1,"enabled":true,"roles":{}})).unwrap()
            .plan(std::slice::from_ref(&account),&care,i64::from(NOW)).unwrap().unwrap();
        let expected=baseline.daily_keys190(&identity).unwrap().into_iter().filter(|key|key!="arena"&&key!="guildboss").collect::<Vec<_>>();
        assert_eq!(plan.daily_keys190(&identity).unwrap(),expected,"all original unsupported steps remain pending");
        assert!(!plan.daily_keys190(&identity).unwrap().iter().any(|key|key=="guildboss"));
        assert_eq!(ledger.value()["roles"][&identity]["daily_blocked"]["guildboss"],"Original recruitment-only peer excludes guildboss");
        assert!(plan.evidence()["daily_retry"]["recruit71"].is_null(),"first daily is fresh, not a fabricated retry subset");
        assert_eq!(ledger.value(),&before);
    }
}
#[test]
fn timer315_same_day_done_without_retry_cannot_authorize_recruit_or_arena() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let account=timer_recruit_account315();let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let today=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    for dispatch in [false,true] {
        let mut state=timer_recruit_seed315();state["roles"][&identity]["daily_day"]=json!(today);
        state["roles"][&identity]["daily_attempt_day"]=json!(today);
        assert!(state["roles"][&identity].get("daily_retry").is_none());
        let before=state.clone();let ledger=crate::care::planner::Ledger::from_value(state).unwrap();
        let plan=ledger.plan_native315(std::slice::from_ref(&account),&timer_recruit_care315(dispatch),i64::from(NOW)).unwrap();
        if dispatch {let plan=plan.unwrap();assert_eq!(plan.kind(),"maintenance");assert!(plan.daily_keys190(&identity).is_err());}
        else{assert!(plan.is_none());}
        assert_eq!(ledger.value(),&before,"same-day done history stays unchanged");
    }
}

#[derive(Clone,Copy)]
struct ScenarioClock315 {epoch:u32,origin:Instant}
impl ScenarioClock315 {
    fn original()->Self {Self {epoch:NOW,origin:Instant::now()}}
    fn behind(self,seconds:u32)->Self {Self {epoch:self.epoch.checked_sub(seconds).unwrap(),..self}}
}
#[inline(never)]
fn fixture190_clock315(options:Value,clock:ScenarioClock315)->std::pin::Pin<Box<dyn std::future::Future<Output=Fixture>>> {
    Box::pin(async move {
        let first=fixture190(options).await;
        let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;
        drop((authority,actor,peer));
        Box::pin(Fixture::bind_server_origin315(root,source,accounts,settings,Purpose::Daily,clock.epoch,clock.origin)).await
    })
}

#[inline(never)]
fn fixture190(options: Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Fixture>>> {
    Box::pin(fixture190_inner(options))
}

async fn fixture190_inner(options:Value)->Fixture {
    let first=fixture180(options,Purpose::Daily).await;
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;
    drop((authority,actor,peer));
    let snapshot=settings.snapshot().unwrap();let mut care=snapshot.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for kind in ["gem","goldtouch","exploration"] {care[kind]["enabled"]=json!(false);}
    care["dispatch"]["enabled"]=json!(false);care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(snapshot.revision.as_deref(),None,care).unwrap();
    Fixture::bind(root,source,accounts,settings,Purpose::Daily).await
}
struct DailyFixture190 {
    runtime:RuntimeStore,reservation:crate::care::runtime_store::Reservation,execution:DailyExecution190,
    owner:Arc<DailyRole190>,selection:Option<crate::accounts::BatchSelection>,
    plan:crate::care::planner::Plan,
}
fn bind190(root:&Path,account_path:&Path,settings:&Store,execution:&ExecutionAdmission)->DailyFixture190 {
    let accounts=AccountStore::new(account_path.into());let snapshot=accounts.snapshot().unwrap();
    let id=snapshot.accounts[0].id.clone();let selection=accounts.select_batch(snapshot.revision.as_deref(),&[id]).unwrap();
    let runtime=RuntimeStore::new(root.join("caretaker.protected")).unwrap();
    let enabled=runtime.set_enabled(None,true).unwrap();let saved=settings.snapshot().unwrap();
    let plan=enabled.plan(&snapshot.accounts,&saved.care,i64::from(NOW)).unwrap().unwrap();assert_eq!(plan.kind(),"daily");
    let reservation=runtime.reserve_selected(enabled.revision.as_deref(),&plan,&selection).unwrap();
    let native=runtime.bind_daily190(&reservation,&plan,execution,&selection).unwrap();
    let guard=selection.guard_for(&snapshot.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let owner=native.select(guard,"recruit71","gjx",&role).unwrap();
    assert!(runtime.bind_daily190(&reservation,&plan,execution,&selection).is_err(),"original binding consumed once");
    DailyFixture190 {runtime,reservation,execution:native,owner,selection:Some(selection),plan}
}
struct Run190 {facts:Result<crate::login::service::RecruitNativeFacts180,String>,trace:Vec<Request111>}
async fn run190(fixture:Fixture,world:World180,fault:Fault180,stop_after_first:bool)
    ->(Run190,DailyFixture190,tempfile::TempDir,PathBuf) {
    let journal=fixture.journal();
    // The actual ExecutionAdmission produced by the retained initial selection
    // is used by both real runtime binding and service, never a second load.
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,admission,http)=authority.recruit180_into_service();
    let mut binding=bind190(root.path(),&accounts,&settings,&admission);
    let (_,selected)=binding.selection.take().unwrap().into_iter().next().unwrap();
    service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let mut peer=peer.unwrap();let mut world=world;let cancel=CancellationToken::new();
    let queued=async {
        let future=service.run_daily_recruit190(7,admission,binding.owner.clone());tokio::pin!(future);
        let result=tokio::select! {biased;result=&mut future=>result,
            _=cancel.cancelled()=>{service.cancel();future.await}};
        service.disconnect().await;result
    };
    let server=serve180(&mut peer,&mut world,fault,&cancel,native_started,&source,&settings,&journal);
    let stop=async {
        if stop_after_first {
            loop {
                if draw_rows(&journal).iter().any(|row|row.state=="complete") {break;}
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let current=binding.runtime.snapshot().unwrap();
            binding.runtime.set_enabled(current.revision.as_deref(),false).unwrap();
        }
    };
    let (facts,(),trace,())=tokio::join!(queued,actor.unwrap().run(),server,stop);
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);
    (Run190 {facts,trace},binding,root,journal)
}

#[tokio::test]
async fn recruit190_actual_daily_reservation_is_bound_before_native_deficit_and_settles_only_recruit_step() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":1,"normal_times":0})).await;
    let (run,binding,_root,journal)=run190(fixture,World180::new(1,2,2),Fault180::None,false).await;
    let facts=run.facts.unwrap();assert!(facts.daily_quest_complete());assert!(facts.completed());
    binding.owner.report(&facts).unwrap();assert!(binding.owner.report(&facts).is_err());
    let result=binding.execution.settle(&binding.reservation).unwrap();assert!(result.pending_id.is_none());
    let role=&result.ledger.value()["roles"][crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap()];
    assert_eq!(role["daily_state"],"done");assert!(role["daily_success_at"].is_null(),"other daily modules did not run");
    assert!(!role["daily_retry"].as_array().unwrap().iter().any(|key|key=="recruit"));
    assert!(role["daily_retry"].as_array().unwrap().iter().any(|key|key=="sign"));
    assert_eq!(draw_rows(&journal).len(),1);assert_eq!(run.trace.iter().filter(|request|request.command==23201).count(),1);
}
#[tokio::test]
async fn recruit190_actual_already_complete90003_settles_recruit_without_any_draw_or_cleanup() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":3,"normal_times":2})).await;
    let (run,binding,_root,journal)=run190(fixture,World180::new(1,2,3),Fault180::None,false).await;
    let facts=run.facts.unwrap();assert!(facts.daily_quest_complete());binding.owner.report(&facts).unwrap();
    assert!(binding.execution.settle(&binding.reservation).unwrap().pending_id.is_none());
    assert!(draw_rows(&journal).is_empty());assert!(!run.trace.iter().any(|request|matches!(request.command,23201|11075|11076)));
}
#[tokio::test]
async fn recruit190_actual_zero_configured_budget_does_not_claim_native90003_or_full_daily_completion() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":0,"normal_times":0,"friend_times":0})).await;
    let (run,binding,_root,journal)=run190(fixture,World180::new(1,2,0),Fault180::None,false).await;
    let facts=run.facts.unwrap();assert!(facts.completed());assert!(!facts.daily_quest_complete());
    binding.owner.report(&facts).unwrap();let result=binding.execution.settle(&binding.reservation).unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let row=&result.ledger.value()["roles"][identity];
    assert!(row["daily_success_at"].is_null());assert!(row["daily_blocked"]["recruit"].is_string());
    assert!(draw_rows(&journal).is_empty());assert!(!run.trace.iter().any(|request|request.command==23201));
}
#[tokio::test]
async fn recruit190_actual_unknown_wire_preserves_same_runtime_and_gameplay_pending_after_restart() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":3,"normal_times":0})).await;
    let (run,binding,root,journal)=run190(fixture,World180::new(1,2,0),Fault180::MissingSecondAck,false).await;
    let facts=run.facts.unwrap();assert!(facts.pending());assert!(binding.owner.report(&facts).is_err());
    assert!(binding.execution.settle(&binding.reservation).is_err());
    let before=binding.runtime.snapshot().unwrap();assert_eq!(before.pending_id.as_deref(),Some(binding.reservation.id()));
    let reopened=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();let after=reopened.snapshot().unwrap();
    assert_eq!(before.pending_id,after.pending_id);assert_eq!(before.revision,after.revision);
    assert_eq!(draw_rows(&journal).iter().filter(|row|row.terminal.is_none()).count(),1);
    assert_eq!(run.trace.iter().filter(|request|request.command==23201).count(),2);
}
#[tokio::test]
async fn recruit190_actual_stopped_runtime_disallows_next_draw_but_keeps_late_original_prefix_attribution() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":3,"normal_times":0})).await;
    let (run,binding,_root,journal)=run190(fixture,World180::new(1,2,0),Fault180::None,true).await;
    assert!(!binding.runtime.snapshot().unwrap().is_enabled());
    let facts=run.facts.unwrap();assert!(!facts.daily_quest_complete());binding.owner.report(&facts).unwrap();
    let settled=binding.execution.settle(&binding.reservation).unwrap();assert!(!settled.is_enabled());
    let rows=draw_rows(&journal);assert!(rows.iter().any(|row|row.state=="complete"));
    assert!(run.trace.iter().filter(|request|request.command==23201).count()<3);
}
#[tokio::test]
async fn recruit190_actual_source_cancel_native_role_calendar_day_time_and_ready_input_changes_keep_prefix_only() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    for fault in [Fault180::SourceAfterFirst,Fault180::OptionsAfterFirst,Fault180::CancelAfterFirst,
        Fault180::ForeignRoleAfterFirst,Fault180::DayAfterFirst,Fault180::RollbackAfterFirst,Fault180::InputAfterFirst] {
        let fixture=fixture190(json!({"high_times":2,"normal_times":0})).await;
        let (run,binding,_root,journal)=run190(fixture,World180::new(1,2,0),fault,false).await;
        let facts=run.facts.unwrap();assert!(!facts.daily_quest_complete(),"{fault:?}");
        assert_eq!(facts.evidence()["confirmedPrefix"],1,"{fault:?}");
        assert_eq!(run.trace.iter().filter(|request|request.command==23201).count(),1,"{fault:?}");
        assert_eq!(draw_rows(&journal).len(),1);assert_eq!(draw_rows(&journal)[0].state,"complete");
        binding.owner.report(&facts).unwrap();let settled=binding.execution.settle(&binding.reservation).unwrap();
        assert!(settled.pending_id.is_none());let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
        assert!(settled.ledger.value()["roles"][identity]["daily_blocked"]["recruit"].is_string());
    }
}
#[tokio::test]
async fn recruit190_actual_runtime_rejects_foreign_execution_guard_kind_and_second_binding_without_writes() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":1,"normal_times":0})).await;
    let saved=fixture.settings.snapshot().unwrap();
    let execution=ExecutionAdmission::load(&fixture.settings,saved.revision.as_deref(),
        &fixture.root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let binding=bind190(fixture.root.path(),&fixture.accounts,&fixture.settings,&execution);
    let accounts=AccountStore::new(fixture.accounts.clone());let snapshot=accounts.snapshot().unwrap();let id=&snapshot.accounts[0].id;
    let foreign=accounts.select_batch(snapshot.revision.as_deref(),std::slice::from_ref(id)).unwrap();
    let foreign_guard=foreign.guard_for(id).unwrap().unwrap();let role=crate::login::gateway::Role {
        rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    assert!(binding.execution.select(foreign_guard,"recruit71","gjx",&role).is_err());
    let original_guard=binding.selection.as_ref().unwrap().guard_for(id).unwrap().unwrap();
    let another=ExecutionAdmission::load(&fixture.settings,saved.revision.as_deref(),
        &fixture.root.path().join("free-rewards-v1.sqlite3")).unwrap();
    assert!(binding.owner.original_for(&another,&original_guard,"recruit71","gjx",&role).is_err());
    let mut changed_role=role.clone();changed_role.rid=8;
    assert!(binding.owner.original_for(&execution,&original_guard,"recruit71","gjx",&changed_role).is_err());
    assert!(binding.runtime.bind_maintenance(&binding.reservation,&binding.plan,
        execution.settings_revision().unwrap()).is_err());
    assert!(draw_rows(&fixture.journal()).is_empty());assert!(binding.runtime.snapshot().unwrap().pending_id.is_some());
}
#[tokio::test]
async fn recruit190_actual_daily_without_caretaker_owner_cannot_close_reserved_daily_step() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":1,"normal_times":0})).await;let journal=fixture.journal();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,admission,http)=authority.recruit180_into_service();
    let mut binding=bind190(root.path(),&accounts,&settings,&admission);
    let (_,selected)=binding.selection.take().unwrap().into_iter().next().unwrap();
    service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,2);let cancel=CancellationToken::new();
    let queued=async {
        let result=service.run_admitted_daily_tasks180(vec!["recruit".into()],7,7,"ns_300".into(),admission).await;
        service.disconnect().await;result.unwrap()
    };
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal);
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),server);
    assert_eq!(batch.recruit180.len(),1);assert!(batch.recruit180[0].daily_quest_complete());
    assert!(binding.owner.report(&batch.recruit180[0]).is_err());assert!(binding.execution.settle(&binding.reservation).is_err());
    assert_eq!(binding.runtime.snapshot().unwrap().pending_id.as_deref(),Some(binding.reservation.id()));
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),1);
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);
}
#[tokio::test]
async fn recruit190_actual_existing_batch_controller_binds_daily_reservation_and_consumes_native_result() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture190(json!({"high_times":1,"normal_times":0})).await;let journal=fixture.journal();
    let accounts_store=AccountStore::new(fixture.accounts.clone());let accounts=accounts_store.snapshot().unwrap();
    let selection=accounts_store.select_batch(accounts.revision.as_deref(),&[accounts.accounts[0].id.clone()]).unwrap();
    let runtime=RuntimeStore::new(fixture.root.path().join("caretaker.protected")).unwrap();
    let enabled=runtime.set_enabled(None,true).unwrap();let saved=fixture.settings.snapshot().unwrap();
    let plan=enabled.plan(&accounts.accounts,&saved.care,i64::from(NOW)).unwrap().unwrap();assert_eq!(plan.kind(),"daily");
    let Fixture {root: _root,source,settings,authority,actor,peer,native_started,..}=fixture;
    let (service,admission,http)=authority.recruit180_into_service();
    let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start_daily_recruit190(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::LoginOnly,
        concurrency:1,keys:vec![],admission},runtime.clone(),&plan).unwrap();
    assert!(runtime.snapshot().unwrap().pending_id.is_some(),"reservation is durable before first Actor turn");
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,2);let cancel=CancellationToken::new();
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal);
    let monitor=async {
        let snapshot=tokio::time::timeout(Duration::from_secs(70),async {
            loop {let snapshot=controller.snapshot().await;if !snapshot.active {break snapshot;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("actual DAILY batch finalization");
        assert!(snapshot.caretaker_settled);assert!(snapshot.caretaker_error.is_none());
        assert_eq!(snapshot.rows[0].status,crate::batch::Status::Incomplete,"unstarted daily tasks remain visible");
        assert!(!snapshot.rows[0].remaining.iter().any(|key|key=="recruit"));
        assert!(snapshot.rows[0].remaining.iter().any(|key|key=="sign"));
        controller.disconnect_all(&id).await.unwrap();
    };
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),server);
    assert!(runtime.snapshot().unwrap().pending_id.is_none());
    assert_eq!(draw_rows(&journal).len(),1);assert_eq!(trace.iter().filter(|request|request.command==23201).count(),1);
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);
}
#[tokio::test]
async fn recruit190_actual_timer_coordinator_observes_time_reserves_daily_runs_native_and_closes_both_sessions() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let clock=ScenarioClock315::original();
    let probe=fixture190_clock315(json!({"high_times":1,"normal_times":0}),clock).await;
    let worker=fixture190_clock315(json!({"high_times":1,"normal_times":0}),clock).await;
    assert_eq!(probe.native_started,worker.native_started);
    let runtime=timer_recruit315(probe.root.path());
    assert_timer_recruit_first_plan315(&runtime,&probe.accounts,&probe.settings);
    let request=crate::batch::CaretakerRequest {accounts:AccountStore::new(probe.accounts.clone()),settings:probe.settings.clone(),
        runtime:runtime.clone(),reward_journal:probe.root.path().join("free-rewards-v1.sqlite3")};
    let probe_journal=probe.journal();let worker_journal=probe_journal.clone();
    let Fixture {root: _probe_root,source:probe_source,settings:probe_settings,authority:probe_authority,
        actor:probe_actor,peer:probe_peer,native_started:probe_started,..}=probe;
    let Fixture {root: _worker_root,source:worker_source,settings:worker_settings,authority:worker_authority,
        actor:worker_actor,peer:worker_peer,native_started:worker_started,..}=worker;
    let (probe_service,_,probe_http)=probe_authority.recruit180_into_service();
    let (worker_service,_,worker_http)=worker_authority.recruit180_into_service();
    worker_http.repeat_first_pending_for_fixture(1);
    let controller=crate::batch::Controller::daily190_connected_timer_shared_clock315(vec![probe_service,worker_service],vec![]);
    let id=controller.start_caretaker(request).unwrap();
    let mut probe_peer=probe_peer.unwrap();let mut worker_peer=worker_peer.unwrap();
    let mut probe_world=World180::new(1,2,2).server_clock315(clock.epoch);
    let mut worker_world=World180::new(1,2,2).server_clock315(clock.epoch);
    let cancel=CancellationToken::new();
    let probe_server=serve180(&mut probe_peer,&mut probe_world,Fault180::None,&cancel,probe_started,
        &probe_source,&probe_settings,&probe_journal);
    let worker_server=serve180(&mut worker_peer,&mut worker_world,Fault180::None,&cancel,worker_started,
        &worker_source,&worker_settings,&worker_journal);
    let monitor=async {
        let snapshot=tokio::time::timeout(Duration::from_secs(75),async {
            loop {let snapshot=controller.caretaker_snapshot().unwrap();
                if snapshot.completed_rounds>=1 {break snapshot;}
                assert!(snapshot.error.is_none(),"actual DAILY timer stopped: {:?}",snapshot.error);
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("actual DAILY timer round");
        assert_eq!(snapshot.completed_rounds,1);controller.stop_caretaker(&id).await.unwrap();
    };
    let ((),(),(),probe_trace,worker_trace)=tokio::join!(monitor,probe_actor.unwrap().run(),worker_actor.unwrap().run(),probe_server,worker_server);
    assert!(!probe_trace.iter().any(|request|request.command==23201));
    assert!(probe_trace.iter().any(|request|request.command==1199));
    assert!(worker_trace.iter().any(|request|request.command==1199));
    let first_probe=probe_world.clock_samples315.as_ref().unwrap()[0];
    let first_worker=worker_world.clock_samples315.as_ref().unwrap()[0];
    assert!(first_worker.0>first_probe.0,"the worker sample is a real later TCP reply");
    assert!(first_worker.1>=first_probe.1,"the same server clock cannot regress between original selections");
    let batch=controller.snapshot().await;
    assert_eq!(worker_trace.iter().filter(|request|request.command==23201).count(),1,
        "worker commands={:?}; probe commands={:?}; actual batch={}; original runtime={}; probe options={:?}; worker options={:?}; policy scripts remaining probe/worker={:?}",
        worker_trace.iter().map(|request|request.command).collect::<Vec<_>>(),
        probe_trace.iter().map(|request|request.command).collect::<Vec<_>>(),
        serde_json::to_string(&batch).unwrap(),runtime.snapshot().unwrap().ledger.value(),
        probe_settings.snapshot().unwrap().params.get("recruit"),worker_settings.snapshot().unwrap().params.get("recruit"),
        (probe_http.clone().completed().0,worker_http.clone().completed().0));
    let finished=runtime.snapshot().unwrap();assert!(finished.pending_id.is_none());assert!(!finished.is_enabled());
    for (http,expected) in [(probe_http,2),(worker_http,3)] {let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),expected);}
}

#[tokio::test]
async fn timer315_shared_origin_explicitly_behind_native_epoch_refuses_before_any_recruit_write() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let clock=ScenarioClock315::original();let behind=clock.behind(30);
    let probe=fixture190_clock315(json!({"high_times":1,"normal_times":0}),clock).await;
    let worker=fixture190_clock315(json!({"high_times":1,"normal_times":0}),behind).await;
    let runtime=timer_recruit315(probe.root.path());
    assert_timer_recruit_first_plan315(&runtime,&probe.accounts,&probe.settings);
    let request=crate::batch::CaretakerRequest {accounts:AccountStore::new(probe.accounts.clone()),settings:probe.settings.clone(),
        runtime:runtime.clone(),reward_journal:probe.root.path().join("free-rewards-v1.sqlite3")};
    let journal=probe.journal();
    let Fixture {root:_probe_root,source:probe_source,settings:probe_settings,authority:probe_authority,
        actor:probe_actor,peer:probe_peer,native_started:probe_started,..}=probe;
    let Fixture {root:_worker_root,source:worker_source,settings:worker_settings,authority:worker_authority,
        actor:worker_actor,peer:worker_peer,native_started:worker_started,..}=worker;
    let (probe_service,_,probe_http)=probe_authority.recruit180_into_service();
    let (worker_service,_,worker_http)=worker_authority.recruit180_into_service();
    let controller=crate::batch::Controller::daily190_connected_timer_shared_clock315(vec![probe_service,worker_service],vec![]);
    let id=controller.start_caretaker(request).unwrap();
    let mut probe_peer=probe_peer.unwrap();let mut worker_peer=worker_peer.unwrap();
    let mut probe_world=World180::new(1,2,2).server_clock315(clock.epoch);
    let mut worker_world=World180::new(1,2,2).server_clock315(behind.epoch);let cancel=CancellationToken::new();
    let probe_server=serve180(&mut probe_peer,&mut probe_world,Fault180::None,&cancel,probe_started,&probe_source,&probe_settings,&journal);
    let worker_server=serve180(&mut worker_peer,&mut worker_world,Fault180::None,&cancel,worker_started,&worker_source,&worker_settings,&journal);
    let monitor=async {
        tokio::time::timeout(Duration::from_secs(75),async {
            loop {let state=controller.caretaker_snapshot().unwrap();
                assert!(state.error.is_none(),"native negative timer: {:?}",state.error);
                if state.completed_rounds>=1 {break;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("native behind-epoch round must return under original deadline");
        controller.stop_caretaker(&id).await.unwrap();
    };
    let ((),(),(),probe_trace,worker_trace)=tokio::join!(monitor,probe_actor.unwrap().run(),worker_actor.unwrap().run(),probe_server,worker_server);
    assert!(probe_trace.iter().all(|request|request.command==1199));
    assert!(worker_trace.iter().all(|request|request.command==1199));
    assert!(!worker_trace.is_empty(),"the explicit behind epoch must come from real1199, not a replaced clock");
    let first_probe=probe_world.clock_samples315.as_ref().unwrap()[0];
    let first_worker=worker_world.clock_samples315.as_ref().unwrap()[0];
    assert!(first_worker.0>first_probe.0);assert!(first_worker.1<first_probe.1);
    let batch=controller.snapshot().await;assert_eq!(batch.rows.len(),1);
    assert_eq!(batch.rows[0].status,crate::batch::Status::Failed);
    assert_eq!(batch.rows[0].results.len(),1);assert_eq!(batch.rows[0].results[0].task,"actchain");
    assert_eq!(batch.rows[0].results[0].kind,crate::free_rewards::Kind::Failed);assert_eq!(batch.rows[0].results[0].done,0);
    assert_eq!(batch.rows[0].results[0].detail,"托管记录或角色资料无效，未生成执行计划");
    assert!(batch.rows[0].remaining.iter().any(|key|key=="recruit"));
    assert!(batch.rows[0].remaining.iter().any(|key|key=="sign"));
    assert!(draw_rows(&journal).is_empty());assert!(ledger(&journal).is_empty());
    let finished=runtime.snapshot().unwrap();assert!(finished.pending_id.is_none());assert!(!finished.is_enabled());
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    assert!(finished.ledger.value()["roles"][identity]["daily_success_at"].is_null());
    for http in [probe_http,worker_http] {let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);}
}
