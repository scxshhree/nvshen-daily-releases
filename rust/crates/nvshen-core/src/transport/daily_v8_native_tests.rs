//! Real V8 Store/account/Session/Actor/TCP/journal definitions, UNCOMPILED/UNRUN.
//! This exercises the real arena bridge in the whole V8 owner; other steps are
//! explicitly never-started and cannot turn this focused case into full DAILY.
use super::*;
use crate::care::runtime_store::Store as RuntimeStore;
#[derive(Clone,Copy)]
enum V8Case{Five,Preview,Unknown,Duplicate}
#[tokio::test]
async fn daily_v8_actual_native_five_wins_reports_private_step_but_never_credits_unstarted_full_chain(){v8_case(V8Case::Five).await;}
#[tokio::test]
async fn daily_v8_actual_native_preview_keeps_original_dry_and_has_no_completion_or_write(){v8_case(V8Case::Preview).await;}
#[tokio::test]
async fn daily_v8_actual_native_unknown_preserves_started_reservation_and_original_receipts(){v8_case(V8Case::Unknown).await;}
#[tokio::test]
async fn daily_v8_actual_reported_step_rejects_second_service_call_before_another_native_send(){v8_case(V8Case::Duplicate).await;}
#[inline(never)]
fn v8_case(case:V8Case)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(v8_case_inner(case))}
async fn v8_case_inner(case:V8Case){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let mut original=options235(0);original["target_wins"]=json!(0);original["max_fights"]=json!(0);original["dry_run"]=json!(matches!(case,V8Case::Preview));original["future"]=json!({"zero":0,"flag":false,"empty":[]});
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":original,"actchain":{"claim_passes":false}})).unwrap()).unwrap();
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();let saved=settings.snapshot().unwrap();
    let account_dir=root.path().join("accounts");fs::create_dir(&account_dir).unwrap();let accounts=account_dir.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});account_store.add(None,row).unwrap();
    let protected_before=fs::read(root.path().join("settings.protected")).unwrap();let source_before=fs::read(source.join("task_params.json")).unwrap();
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=Fixture::bind(root,source,accounts,settings,Purpose::Daily).await;
    let(service,admission,http)=authority.arena315_into_service().await;
    let runtime=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();let before=runtime.snapshot().unwrap();let all=account_store.snapshot().unwrap();
    let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&admission.daily_complete_original().unwrap()).unwrap().unwrap();
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();
    let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let order=owner.complete_keys_v8().unwrap().to_vec();for key in order.iter().take_while(|key|key.as_str()!="arena"){owner.complete_step_not_started_v8(key).unwrap();}
    let mut peer=peer.unwrap();let mut world=ArenaWorld235::new(1);world.full_absence=true;world.free=5;let cancel=CancellationToken::new();
    let fault=if matches!(case,V8Case::Unknown){ArenaFault235::CancelAck}else{ArenaFault235::None};
    let queued=async{
        let first_call=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"arena".into());tokio::pin!(first_call);
        let first=tokio::select!{biased;value=&mut first_call=>value,_=cancel.cancelled()=>{service.cancel();first_call.await}};
        let duplicate=if matches!(case,V8Case::Duplicate){Some(service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"arena".into()).await)}else{None};service.disconnect().await;(first,duplicate)
    };
    let((first,duplicate),(),trace)=tokio::join!(queued,actor.unwrap().run(),serve235(&mut peer,&mut world,fault,&cancel,native_started,&source));
    let run=first.unwrap();assert!(!trace.commands.iter().any(|command|[20207,20209].contains(command)));let who=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    if matches!(case,V8Case::Unknown){
        assert!(run.pending);assert!(owner.complete_step_reported_v8("arena").unwrap().is_none());assert!(owner.finish_unstarted315().is_err());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());
        assert!(trace.draws.len()<=1);assert!(!trace.draws.is_empty());assert!(settings.guildboss_replacement_guard().is_err());
    }else{
        assert!(!run.pending,"{}",run.summary.detail);let status=owner.complete_step_reported_v8("arena").unwrap().unwrap();
        if matches!(case,V8Case::Preview){assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Preview);assert!(trace.draws.is_empty());assert_eq!(run.summary.done,0);}
        else{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);assert_eq!(run.summary.done,5);assert_eq!(trace.draws.len(),5);assert_eq!(states235(&source.join("diamond_spending.sqlite3")).len(),5);}
        if let Some(duplicate)=duplicate{assert!(duplicate.is_err());}
        owner.finish_unstarted315().unwrap();let settled=execution.settle(&reservation).unwrap();assert!(!settled.has_pending());assert!(settled.ledger.value()["roles"][&who].get("daily_success_at").is_none());
        let retry=&settled.ledger.value()["roles"][&who]["daily_retry"];assert!(retry.as_array().unwrap().iter().any(|key|key=="sign"));
    }
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected_before);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),source_before);assert_eq!(http.completed().0,0);
}
