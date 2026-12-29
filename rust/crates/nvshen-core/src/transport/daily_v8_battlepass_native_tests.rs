//! Real V8 tail reached through actual finalizer and closed independent orderact.
//! Saved account/Role/Store/Step/Actor/native receipt; UNCOMPILED/UNRUN.
use super::*;
use crate::care::runtime_store::Store as RuntimeStore;
#[derive(Clone,Copy)]
enum PassCase{Owned,Limit,Dry,Disabled,Unknown,Historical,DryHistorical,Four,Paid,CommitCancel,CommitSource,ReleaseCancel,SocketCancel,SqlLatePending,SocketLateGate,SocketLateBox,SocketOtherRoleBox,SocketOwnTamper,SocketLateBoss,SocketOtherRoleBoss,SocketLateEndless,SocketOtherRoleEndless,SocketLateGuildsecret,SocketOtherRoleGuildsecret}
#[tokio::test]
async fn daily_v8_battlepass_actual_owned_native_delivery_reports_private_confirmed_after_real_finalizer(){pass_case(PassCase::Owned).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_limit_one_retains_one_from_final_native_ready_list_as_deferred(){pass_case(PassCase::Limit).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_original_dry_true_never_creates_receipt_or_writer_and_cannot_complete(){pass_case(PassCase::Dry).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_original_claim_false_preserves_readonly_native_remaining_and_zero_write(){pass_case(PassCase::Disabled).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_missing_ack_preserves_started_same_reservation_and_same_db_pending(){pass_case(PassCase::Unknown).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_unchanged_old_pending_fence_has_zero_pass_task_io_and_keeps_free_tail_available(){pass_case(PassCase::Historical).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_dry_with_old_pending_reads_native_preview_and_keeps_original_history(){pass_case(PassCase::DryHistorical).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_all_four_earned_families_keep_their_original_native_claims(){pass_case(PassCase::Four).await;}
#[tokio::test]
async fn daily_v8_battlepass_actual_profitable_junior_keeps_explicit_original_policy_debit_and_delivery(){pass_case(PassCase::Paid).await;}
#[inline(never)]
fn pass_case(case:PassCase)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(pass_case_inner(case))}
async fn pass_case_inner(case:PassCase){
    let sql_seed=root_sql::seed(case).await;
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let original=json!({"claim":!matches!(case,PassCase::Disabled),"dry_run":matches!(case,PassCase::Dry|PassCase::DryHistorical),"max_claim":if matches!(case,PassCase::Limit){1}else{50},"meme_only":!matches!(case,PassCase::Four),"unlock_profitable":matches!(case,PassCase::Paid),"allow_meme_resources":matches!(case,PassCase::Paid),"max_unlock_cost":if matches!(case,PassCase::Paid){200}else{0},"future":{"zero":0,"flag":false,"empty":[]}});
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"battlepass":original,"orderact":{"claim":false,"submit_tasks":false,"max_claim":0,"dry_run":false},"actchain":{"claim_passes":true,"claim_festival":false}})).unwrap()).unwrap();
    let old_receipt=source.join("pass_unlock_receipts").join(format!("{}.json",crate::legacy_admission::battlepass::receipt_key(7,"ns_300").unwrap()));
    if matches!(case,PassCase::Historical|PassCase::DryHistorical){fs::create_dir_all(old_receipt.parent().unwrap()).unwrap();fs::write(&old_receipt,serde_json::to_vec(&json!({"version":1,"role":[7,"ns_300"],"pending":{"query":29620,"group":0,"end_time":1000,"day":0,"stage":"claim","reward_id":1},"completed":{}})).unwrap()).unwrap();}
    let mut original_care=crate::care::defaults();original_care["spending"]["reserve"]=json!(0);fs::write(source.join("unattended_settings.json"),serde_json::to_vec(&original_care).unwrap()).unwrap();
    let receipt_before=fs::read(&old_receipt).ok();let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);settings.save_care(saved.revision.as_deref(),None,care).unwrap();let saved=settings.snapshot().unwrap();
    let account_dir=root.path().join("accounts");fs::create_dir(&account_dir).unwrap();let accounts=account_dir.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());let mut account=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);account.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});account_store.add(None,account).unwrap();let protected_before=fs::read(root.path().join("settings.protected")).unwrap();let source_before=fs::read(source.join("task_params.json")).unwrap();
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=Fixture::bind(root,source,accounts,settings,Purpose::Daily).await;
    let mut actor=actor.unwrap();let mut peer_socket=peer.unwrap();
    // The real login socket normally already delivered the full asset frame.
    // This focused fixture seeds only role/time, so deliver the missing original
    // frame through this same TCP socket before the real finalizer reads it.
    peer_socket.write_all(&frame(10302,json!({"lev":80,"activity":120,"gold":5000,"red_gold":200,"coin":90000}))).await.unwrap();
    let input=actor.stonedun_reads.input_counter();
    let packet=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
    assert_eq!(packet.command,10302);actor.remember(packet).unwrap();
    assert_eq!(actor.latest_assets.as_ref().unwrap().data.as_ref().unwrap()["activity"],120);
    // The same original full holiday baseline used by the saved manual pass
    // fixture is also a mandatory login prerequisite for the V8 resource read.
    // Deliver and consume a real complete packet on this exact Actor socket.
    peer_socket.write_all(&frame(10350,json!({"holiday_assets":[{"id":991001,"val":10}]}))).await.unwrap();
    let holiday=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
    assert_eq!(holiday.command,10350);assert!(holiday.tail.is_empty());
    assert_eq!(holiday.data.as_ref().unwrap()["holiday_assets"],json!([{"id":991001,"val":10}]));
    actor.remember(holiday).unwrap();
    let signature_offset=actor.index as usize;let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(2);
    let runtime=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();let before=runtime.snapshot().unwrap();let all=account_store.snapshot().unwrap();let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&admission.daily_complete_original().unwrap()).unwrap().unwrap();
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    for key in owner.complete_keys_v8().unwrap().iter().take_while(|key|key.as_str()!="$finalizer"){owner.complete_step_not_started_v8(key).unwrap();}
    let options=crate::battlepass::Options::complete_daily(Some(&original)).unwrap();let profile=match case{PassCase::Limit=>1,PassCase::Four=>2,PassCase::Paid=>3,_=>0};let peer=crate::transport::battlepass_executor::tests::daily_v8_peer(peer_socket,profile,matches!(case,PassCase::Unknown),options,signature_offset,settings.clone(),saved.revision.clone());
    let queued=async{
        eprintln!("ENDLESS_CT_PASS phase=before-finalizer case={:?}; original_seed_age_ms={}",std::mem::discriminant(&case),native_started.elapsed().as_millis());
        let ct_finalizer_started=Instant::now();
        let finalized=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"$finalizer".into()).await.unwrap();assert!(!finalized.pending,"{}",finalized.summary.detail);assert!(owner.complete_step_may_begin_v8("orderact").unwrap(),"{:?}: {}",finalized.summary.kind,finalized.summary.detail);
        eprintln!("ENDLESS_CT_PASS phase=before-orderact case={:?}; original_seed_age_ms={}; finalizer_ms={}",std::mem::discriminant(&case),native_started.elapsed().as_millis(),ct_finalizer_started.elapsed().as_millis());
        let ct_orderact_started=Instant::now();
        let orderact=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"orderact".into()).await.unwrap();assert!(!orderact.pending,"{}",orderact.summary.detail);
        eprintln!("ENDLESS_CT_PASS phase=before-pass case={:?}; original_seed_age_ms={}; orderact_ms={}",std::mem::discriminant(&case),native_started.elapsed().as_millis(),ct_orderact_started.elapsed().as_millis());
        review::arm_boundary(case,&source);
        root_sql::arm(case,&source,sql_seed);
        let result=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"battlepass".into()).await;service.disconnect().await;result
    };
    let(result,())=tokio::join!(Box::pin(queued),actor.run());let commands=peer.finish().await;let run=result.unwrap(); eprintln!("BATTLEPASS_V8_DIAGNOSTIC kind={:?}; detail={}; done={}; pending={}; commands={:?}",run.summary.kind,run.summary.detail,run.summary.done,run.pending,commands); let writes=commands.iter().filter(|command|[24953,29332,29333,29621,29622,25231].contains(command)).copied().collect::<Vec<_>>();
    let path=source.join("diamond_spending.sqlite3");let rows=if path.exists(){let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='battlepass_runs')",[],|row|row.get(0)).unwrap();if exists{let mut query=db.prepare("SELECT state,target_json,progress_json FROM battlepass_runs ORDER BY rowid").unwrap();let rows=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}else{vec![]}}else{vec![]};
    if matches!(case,PassCase::SocketLateGate|PassCase::SocketLateBox|PassCase::SocketLateBoss|PassCase::SocketLateEndless|PassCase::SocketLateGuildsecret|PassCase::SocketOwnTamper){
        assert!(run.pending,"{}",run.summary.detail);assert_eq!(run.summary.done,0);assert!(writes.is_empty());assert_eq!(rows.len(),1);assert_ne!(rows[0].0,"confirmed");
        assert!(owner.complete_step_reported_v8("battlepass").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());
        root_sql::assert_pending(case,&path);
    }else if matches!(case,PassCase::CommitCancel|PassCase::CommitSource|PassCase::ReleaseCancel|PassCase::SocketCancel|PassCase::SqlLatePending){
        if matches!(case,PassCase::ReleaseCancel){
            assert!(!run.pending,"{}",run.summary.detail);assert_eq!(run.summary.done,1);assert_eq!(writes,vec![29622]);assert_eq!(rows[0].0,"confirmed");
            assert_eq!(owner.complete_step_reported_v8("battlepass").unwrap().unwrap().disposition(),crate::daily_complete::StepDisposition::ReadFailed);
        }else{
            assert!(run.pending,"{}",run.summary.detail);assert!(owner.complete_step_reported_v8("battlepass").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());
            if matches!(case,PassCase::CommitCancel|PassCase::CommitSource){assert_eq!(run.summary.done,1);assert_eq!(writes,vec![29622]);assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"state_confirmed");let progress:Value=serde_json::from_str(&rows[0].2).unwrap();assert!(progress["steps"][0]["after"].is_object());}
            else{assert_eq!(run.summary.done,0);assert!(writes.is_empty());if matches!(case,PassCase::SocketCancel){assert_eq!(rows.len(),1);assert_ne!(rows[0].0,"confirmed");}else{assert!(rows.is_empty());let db=Connection::open_with_flags(source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries WHERE state='pending'",[],|r|r.get(0)).unwrap(),1);}}
        }
    }
    else if matches!(case,PassCase::Unknown){assert!(run.pending);assert!(owner.complete_step_reported_v8("battlepass").unwrap().is_none());assert!(owner.finish_unstarted315().is_err());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(writes,vec![29622]);assert_eq!(rows.len(),1);assert_ne!(rows[0].0,"confirmed");}
    else{
        assert!(!run.pending,"{}",run.summary.detail);let status=owner.complete_step_reported_v8("battlepass").unwrap().unwrap();match case{
            PassCase::SocketOtherRoleBox|PassCase::SocketOtherRoleBoss|PassCase::SocketOtherRoleEndless|PassCase::SocketOtherRoleGuildsecret=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);assert_eq!(run.summary.done,1);assert_eq!(writes,vec![29622]);assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"confirmed");root_sql::assert_pending(case,&path);},
            PassCase::Owned=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);assert_eq!(status.remaining(),0);assert_eq!(writes,vec![29622]);assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"confirmed");let target:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(target["origin"]["original"]["settings"]["row"],original);assert_eq!(target["options"]["max_claim"],20);},
            PassCase::Limit=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Deferred);assert_eq!(status.remaining(),1);assert_eq!(writes,vec![29622]);assert_eq!(rows.len(),1);},
            PassCase::Dry|PassCase::Disabled|PassCase::DryHistorical=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Preview);assert!(status.remaining()>0);assert!(writes.is_empty());assert!(rows.is_empty());if matches!(case,PassCase::DryHistorical){assert!(commands.contains(&29620));assert_eq!(fs::read(&old_receipt).ok(),receipt_before);}},
            PassCase::Four=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);for command in [24953,29333,29622,25231]{assert!(writes.contains(&command));}assert!(!writes.iter().any(|command|[29332,29621].contains(command)));assert_eq!(rows.len(),4);assert!(rows.iter().all(|row|["confirmed","native_confirmed"].contains(&row.0.as_str())));},
            PassCase::Paid=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);assert_eq!(writes,vec![29621,29622]);assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"confirmed");let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let debit:(i64,i64,String)=db.query_row("SELECT reserved,spent,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();assert!(debit.0>0);assert_eq!(debit.0,debit.1);assert_eq!(debit.2,"confirmed");},
            PassCase::Historical=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::HistoricalFence);assert_eq!(run.summary.done,0);assert!(writes.is_empty());assert!(!commands.iter().any(|command|[24952,29331,29620,25219].contains(command)));assert_eq!(fs::read(&old_receipt).ok(),receipt_before);assert!(owner.complete_step_may_begin_v8("actclaim").unwrap());},_=>unreachable!(),
        }
        owner.finish_unstarted315().unwrap();let settled=execution.settle(&reservation).unwrap();let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();assert!(!settled.has_pending());assert!(settled.ledger.value()["roles"][&identity].get("daily_success_at").is_none());
    }
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected_before);if !matches!(case,PassCase::CommitSource){assert_eq!(fs::read(source.join("task_params.json")).unwrap(),source_before);}assert_eq!(http.completed().0,0);
    let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),4);assert_eq!(requests[0],requests[2]);assert_eq!(requests[0],requests[3]);assert_ne!(requests[0],requests[1]);
}

#[path="battlepass_review_native_tests_v8.rs"]mod review;

#[path="battlepass_root_sql_native_tests_v8.rs"]mod root_sql;

#[tokio::test]
async fn shared_heaven25231_v8_original_four_families_finish_with_same_private_native_facts(){pass_case(PassCase::Four).await;}

#[tokio::test]
async fn pass_signature_r3_v8_four_uses_same_native_guard_with_legacy_offset_and_private_facts(){
 use crate::transport::battlepass_observation::receipts::shared25231;
 shared25231::arm_signature_case_r3(1);pass_case(PassCase::Four).await;let probe=shared25231::finish_signature_case_r3();assert!(probe.entered);let native=probe.native_now.unwrap();let original=probe.original_now.unwrap();assert!(native>=original&&native<original+9);assert!(probe.legacy_now.unwrap()<original);assert_eq!(probe.encoded_now,Some(u32::try_from(native).unwrap()));assert_eq!(probe.peer_times,vec![probe.encoded_now.unwrap()]);
}

#[tokio::test]
async fn endless2_r2_actual_v8_pass_keeps_single_original_sql_lease_and_confirms(){
 let _=crate::transport::endless2_native::take_reverse_lease_count();
 pass_case(PassCase::Owned).await;pass_case(PassCase::Four).await;
 assert_eq!(crate::transport::endless2_native::take_reverse_lease_count(),0);
}

#[tokio::test]
async fn endless_co_actual_v8_pass_four_families_keep_one_original_sql_lease_per_wire(){
    let _=crate::transport::economic_socket_combination::take_leases();let _=crate::transport::endless2_native::take_reverse_lease_count();
    pass_case(PassCase::Owned).await;pass_case(PassCase::Four).await;
    assert_eq!(crate::transport::economic_socket_combination::take_leases(),vec!["pass","pass","pass","pass","pass"]);
    assert_eq!(crate::transport::endless2_native::take_reverse_lease_count(),0);
}
