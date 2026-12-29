//! Actual protected runtime reservation and real same-step DAILY producer.
//! Requires the exact full V8 parent and sealed report overlay; UNCOMPILED/UNRUN.
use super::*;
async fn review_element_daily_case(point:&'static str,change_source:bool){
    use crate::care::runtime_store::Store as RuntimeStore;
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=revision_daily_element_fixture().await;
    let(service,admission,_http)=authority.arena315_into_service().await;
    let store=AccountStore::new(accounts);let all=store.snapshot().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["element"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let path=root.path().join("caretaker.protected");
    fs::write(&path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(path).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();
    let original=admission.daily_complete_original().unwrap();
    let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&original).unwrap().unwrap();
    assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["element"]);
    let selection=store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();
    let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();
    let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let params=source.join("task_params.json");let original_params=fs::read(&params).unwrap();
    crate::transport::element_native::set_test_hook(point,Box::new(move|cancel|{if change_source{equal_replace(&params);}else{cancel.cancel();}}));
    let mut peer=peer.unwrap();let mut world=ElementWorld::new(7);
    let queued=async{let run=service.element_review_run_daily(&admission,owner.clone()).await.unwrap();service.disconnect().await;run};
    let(run,(),trace)=tokio::join!(queued,actor.unwrap().run(),element_peer(&mut peer,&mut world,ElementFault::None,native_started,&source));
    assert_eq!(run.summary.done,0);assert!(trace.writes.is_empty());
    assert!(!trace.commands.iter().any(|command|matches!(*command,25001|25002|25003)));
    let facts=std::sync::Arc::new(run.facts.expect("original owner/no-attempt or not_sent must retain its DAILY failure fact"));
    assert!(!facts.pending());assert_eq!(facts.outcome(),crate::daily_complete::StepDisposition::ReadFailed);
    facts.require_step(&run.step).unwrap();run.step.report_element(facts.clone()).unwrap();
    assert!(run.step.report_element(facts.clone()).is_err());assert!(run.step.read_current(run.step.nonce()).is_err());facts.recheck_original().unwrap();
    let report=owner.complete_step_reported_v8("element").unwrap().unwrap();
    assert_eq!(report.disposition(),crate::daily_complete::StepDisposition::ReadFailed);assert_eq!(report.remaining(),1);
    let rows=element_rows(&source.join("diamond_spending.sqlite3"));
    if point=="before-journal-create"{assert!(rows.is_empty());}else{assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");}
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original_params);
    // The real finalizer is still Selected, so target reporting alone cannot
    // settle the whole DAILY reservation.
    assert!(execution.settle(&reservation).is_err());assert_eq!(runtime.snapshot().unwrap().pending_id.as_deref(),Some(reservation.id()));
}
#[tokio::test]
async fn element_revision_real_daily_owner_cancel_before_reserve_reports_failure_once(){review_element_daily_case("before-journal-create",false).await;}
#[tokio::test]
async fn element_revision_real_daily_owner_source_change_before_reserve_reports_failure_once(){review_element_daily_case("before-journal-create",true).await;}
#[tokio::test]
async fn element_revision_real_daily_committed_not_sent_reports_failure_once(){review_element_daily_case("wire-sql",false).await;}
