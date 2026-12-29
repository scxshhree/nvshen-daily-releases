//! Real V8 protected reservation and actual private BOSS-secret result facts.
use super::*;
async fn daily_case(unknown:bool,point:Option<&'static str>){daily_case_options(unknown,point,options(),false).await;}
async fn daily_case_options(unknown:bool,point:Option<&'static str>,saved_options:Value,exhausted:bool){
    let f=fixture(saved_options,7,None,NOW).await;
    let saved=f.settings.snapshot().unwrap();let mut care=saved.care;care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    f.settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    // Rebuild only the authority after changing its real protected settings.
    let Fixture{root,source,accounts,settings,authority,actor,peer,..}=f;drop((authority,actor,peer));
    let store=AccountStore::new(accounts.clone());let all=store.snapshot().unwrap();let id=all.accounts[0].id.clone();let selection=store.select_batch(all.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();drop(selection);
    let saved=settings.snapshot().unwrap();let admission=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);
    let started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:120};
    let authority=Authority::selected_role274(&root.path().join("daily-leases"),session,scope,clock,Constraints::role_day(),admission,guard,Purpose::Daily,role.clone()).await;
    let(service,admission,_http)=authority.arena315_into_service().await;
    let runtime=crate::care::runtime_store::Store::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();let before=runtime.snapshot().unwrap();
    let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&admission.daily_complete_original().unwrap()).unwrap().unwrap();
    let selection=store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    for key in owner.complete_keys_v8().unwrap().iter().take_while(|key|key.as_str()!="bossrealm"){owner.complete_step_not_started_v8(key).unwrap();}
    if let Some(point)=point{crate::transport::bossrealm_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));}
    let mut world=World::new(7);let fault=if unknown{Fault::MissingAck}else{Fault::None};
    if exhausted{world.state["num"]=json!(0);assert!(world.state["list"].as_array().unwrap().iter().all(|row|row["status"]==1&&row["hp"]==100));}
    let active=async{let result=service.bossrealm_fixture_daily(&admission,owner.clone()).await.unwrap();service.disconnect().await;result};
    let(run,(),trace)=tokio::join!(Box::pin(active),actor.run(),Box::pin(peer_loop(&mut peer,&mut world,fault,started,&source)));
    if unknown{assert!(run.facts.is_none());assert_eq!(run.summary.kind,Kind::Pending);assert!(owner.complete_step_reported_v8("bossrealm").unwrap().is_none());
        assert!(owner.finish_unstarted315().is_err());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(trace.writes.len(),1);
    }else{let facts=Arc::new(run.facts.expect("actual native producer must return private same-Step facts"));facts.require_step(&run.step).unwrap();
        assert_eq!(facts.outcome(),if exhausted{crate::daily_complete::StepDisposition::AlreadySatisfied}else if point.is_some(){crate::daily_complete::StepDisposition::ReadFailed}else{crate::daily_complete::StepDisposition::Confirmed});
        run.step.report_bossrealm(facts.clone()).unwrap();assert!(run.step.report_bossrealm(facts.clone()).is_err());assert!(run.step.read_current(run.step.nonce()).is_err());facts.recheck_original().unwrap();
        assert!(owner.complete_step_reported_v8("bossrealm").unwrap().is_some());owner.finish_unstarted315().unwrap();let settled=execution.settle(&reservation).unwrap();assert!(!settled.has_pending());
        assert!(settled.ledger.value()["roles"][run.step.identity()]["daily_success_at"].is_null());
        if exhausted{
            assert_eq!(run.summary.kind,Kind::Ready);assert_eq!(run.summary.done,0);
            assert!(trace.commands.contains(&1199));assert_eq!(trace.commands.iter().filter(|&&cmd|cmd==31000).count(),1);
            assert!(trace.commands.iter().all(|&cmd|matches!(cmd,1199|31000)),"unexpected native reads: {:?}",trace.commands);
            assert!(trace.writes.is_empty());assert!(trace.controls.is_empty());
            assert!(rows(&source.join("diamond_spending.sqlite3")).is_empty());
        }else if point.is_some(){assert!(trace.writes.is_empty());}else{assert_eq!(trace.writes.len(),2);assert_eq!(run.summary.done,2);}
    }
}
#[tokio::test]
async fn bossrealm_real_daily_original_overlay_confirms_private_facts_once_without_full_chain_credit(){daily_case(false,None).await;}
#[tokio::test]
async fn bossrealm_real_daily_unknown_keeps_started_original_reservation_and_attempt(){daily_case(true,None).await;}
#[tokio::test]
async fn bossrealm_real_daily_owner_before_reserve_failure_reports_same_step_once(){daily_case(false,Some("before-journal-create")).await;}
#[tokio::test]
async fn bossrealm_real_daily_durable_not_sent_reports_same_step_once(){daily_case(false,Some("wire-sql")).await;}

#[tokio::test]
async fn bossrealm_real_daily_derived_false_zero_hidden_row_keeps_original_source_and_step(){daily_case_options(false,None,json!({"dry_run":true,"challenge":false,"claim":false,"max_fights":0,"realm":3,"hidden":[false,0],"unknown":[]}),false).await;}
#[tokio::test]
async fn bossrealm_real_daily_exhausted_original_state_reports_once_without_battle_reads_or_attempts(){daily_case_options(false,None,options(),true).await;}
