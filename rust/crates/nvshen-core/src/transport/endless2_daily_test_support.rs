//! Included only by the separate public activation. No Coverage/test flag.
//! Actual saved Settings/Account -> RuntimeStore reservation -> private DAILY.
use super::*;

#[derive(Clone,Copy)]pub(super) enum DailyCase{Deferred,Confirmed,Unknown,Preview,AlreadySatisfied,CommitSource,BeforeReserveCancel}
async fn daily_fixture(options:Value)->Fixture{
    let Fixture{root,source,accounts,settings,authority,actor,peer,..}=endless2_fixture(options,7,None,NOW).await;
    drop((authority,actor,peer));let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let store=AccountStore::new(accounts.clone());let all=store.snapshot().unwrap();let selected=store.select_batch(all.revision.as_deref(),&[all.accounts[0].id.clone()]).unwrap();let guard=selected.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
#[inline(never)]
pub(super) fn daily_case(case:DailyCase)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
    use crate::care::runtime_store::Store as RuntimeStore;
    let qualified=crate::daily_complete::Coverage::capture().unwrap().contains("endless2").unwrap();
    assert!(qualified);assert!(crate::tasks::ENABLED.contains(&"endless2"));
    let mut options=endless2_options();options["daily_only"]=json!(false);options["resume_only"]=json!(true);options["wait_seconds"]=json!(0);options["unknown_saved"]=json!({"keep":false});
    if matches!(case,DailyCase::Preview){options["dry_run"]=json!(true);}
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=daily_fixture(options.clone()).await;
    let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);
    let store=AccountStore::new(accounts);let all=store.snapshot().unwrap();let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["endless2"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let path=root.path().join("caretaker.protected");fs::write(&path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(path).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();let original=admission.daily_complete_original().unwrap();
    let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&original).unwrap().unwrap();assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["endless2"]);
    let selection=store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let params=fs::read(source.join("task_params.json")).unwrap();
    if matches!(case,DailyCase::CommitSource){let changed=source.join("task_params.json");crate::transport::endless2_native::set_commit_fixture("complete",Box::new(move||equal_replace(&changed)));}
    if matches!(case,DailyCase::BeforeReserveCancel){crate::transport::endless2_native::set_test_hook("before-journal-create",Box::new(move|cancel|cancel.cancel()));}
    let mut peer=peer.unwrap();let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);
    // The producer is public now. Exercise a genuine native closed rotation,
    // retaining the exact V8 qualification and original retry/reservation.
    if matches!(case,DailyCase::Deferred){world.selection=0;}
    if matches!(case,DailyCase::AlreadySatisfied){world.finish=1;}
    let caller=async{
        let run=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"endless2".into()).await.unwrap();
        assert!(service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"endless2".into()).await.is_err());service.disconnect().await;run
    };
    let(run,(),trace)=tokio::join!(caller,actor.unwrap().run(),endless2_peer(&mut peer,&mut world,if matches!(case,DailyCase::Unknown){EndlessFault::MissingAck}else{EndlessFault::None},native_started));
    let _=http.completed();assert!(trace.commands.contains(&10400));assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);
    if matches!(case,DailyCase::Unknown){assert!(run.pending);assert_eq!(run.summary.kind,Kind::Pending);assert!(owner.complete_step_reported_v8("endless2").unwrap().is_none());assert_eq!(trace.writes.iter().filter(|(c,_)|*c==23901).count(),1);}
    else{assert!(!run.pending,"{}",run.summary.detail);let report=owner.complete_step_reported_v8("endless2").unwrap().unwrap();
        let expected=match case{DailyCase::Deferred=>crate::daily_complete::StepDisposition::Deferred,DailyCase::Preview=>crate::daily_complete::StepDisposition::Preview,DailyCase::AlreadySatisfied=>crate::daily_complete::StepDisposition::AlreadySatisfied,DailyCase::BeforeReserveCancel|DailyCase::CommitSource=>crate::daily_complete::StepDisposition::ReadFailed,_=>crate::daily_complete::StepDisposition::Confirmed};assert_eq!(report.disposition(),expected);
        if matches!(case,DailyCase::Deferred|DailyCase::Preview|DailyCase::AlreadySatisfied|DailyCase::BeforeReserveCancel){assert!(trace.writes.is_empty());assert_eq!(run.summary.done,0);}else{assert_eq!(run.summary.done,1);let rows=endless2_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["options"],options);assert_eq!(rows[0]["before"]["derived"]["daily_only"],true);assert_eq!(rows[0]["before"]["derived"]["resume_only"],false);assert_eq!(rows[0]["before"]["derived"]["wait_seconds"],0);}
    }
    // The actual finalizer is still selected. A producer report cannot settle
    // the whole reservation or manufacture permission for the tail.
    assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());
})}

#[tokio::test]async fn endless_ci_closed_v8_actual_native_unopened_rotation_reports_deferred_without_sender(){daily_case(DailyCase::Deferred).await;}
