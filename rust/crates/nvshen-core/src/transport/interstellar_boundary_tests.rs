use super::*;
#[tokio::test]
async fn interstellar_unknown_survives_restart_alias_new_day_update_and_source_switch_without_row_changes(){
    let f=fixture_account(options(),7,None,NOW,"interstellar-alias").await;let run=execute(f,World::new(7),Fault::MissingAck).await;assert_eq!(result(&run).kind,Kind::Pending);let path=run.source.join("diamond_spending.sqlite3");let original=rows(&path);assert_eq!(original.len(),1);
    for account in["recruit71","interstellar-alias","future-alias"]{let identity=crate::spending::identity(account,"gjx",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().interstellar_pending().unwrap());}
    assert!(run.settings.guildboss_replacement_guard().is_err());let replacement=run.root.path().join("replacement");fs::create_dir(&replacement).unwrap();fs::write(replacement.join("task_params.json"),b"{}").unwrap();let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&replacement).is_err());assert_eq!(rows(&path),original);
    let mut world=World::new(7);world.epoch=NOW+86400;world.reset=NOW+259200;let retry=execute(reopen(run,7,NOW+86400,"recruit71").await,world,Fault::None).await;
    assert_eq!(result(&retry).kind,Kind::Pending);assert_eq!(result(&retry).done,0);assert!(retry.trace.commands.is_empty());assert_eq!(rows(&path),original);
}
#[tokio::test]
async fn interstellar_unknown_forward_blocks_same_role_economic_but_allows_genuine_other_role(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingResult).await;let path=run.source.join("diamond_spending.sqlite3");let original=rows(&path);
    let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
    for account in["recruit71","different-alias-same-role"]{let gate=crate::spending::Gate::new(&path,account,"gjx",7,"ns_300",policy.clone()).unwrap();assert!(matches!(gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()),Err(crate::spending::Error::Pending)));}
    let gate=crate::spending::Gate::new(&path,"other-role","gjx",8,"ns_300",policy).unwrap();let _different=gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();assert_eq!(rows(&path),original);
}
#[tokio::test]
async fn interstellar_existing_economic_pending_refuses_original_same_role_without_erasing_either_ledger(){
    for rid in[7,8]{let f=fixture(options(),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
        let gate=crate::spending::Gate::new(&path,"different-economic-alias","gjx",rid,"ns_300",policy).unwrap();let _pending=gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();let original=ledger(&path);
        let run=execute(f,World::new(7),Fault::None).await;if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(result(&run).done,0);assert!(parsed(&run).is_empty());}else{assert_eq!(result(&run).done,1);assert_eq!(parsed(&run)[0]["state"],"complete");}assert_eq!(ledger(&path),original);
    }
}
#[tokio::test]
async fn interstellar_old_python_reserved_blocked_and_daily_blocked_are_read_before_game_queries(){
    for mode in 0..4{let f=fixture(options(),7,None,NOW).await;let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let mut row=json!({"future":{"false":false,"zero":0,"null":null}});
        match mode{0=>row["interstellar_state"]=json!("reserved"),1=>row["interstellar_state"]=json!("blocked"),2=>row["daily_blocked"]=json!({"interstellar":"old-unresolved"}),_=>row["daily_finalization_blocked"]=json!(true)}
        let original=serde_json::to_vec(&json!({"schema":1,"enabled":true,"roles":{identity:row},"unknown":[false,0,null]})).unwrap();fs::write(f.source.join("unattended.json"),&original).unwrap();
        let run=execute(f,World::new(7),Fault::None).await;no_mutation(&run);assert!(run.trace.commands.is_empty());assert_ne!(result(&run).kind,Kind::Completed);assert_eq!(fs::read(run.source.join("unattended.json")).unwrap(),original);
    }
}
#[tokio::test]
async fn interstellar_real_prepared_saved_entry_uses_unchanged_params_and_original_single_actor(){
    let mut saved=options();saved["future"]=json!({"false":false,"zero":0,"null":null});let f=fixture(saved,7,None,NOW).await;let original=fs::read(f.source.join("task_params.json")).unwrap();
    let run=Box::pin(run_inner(f,World::new(7),Fault::None,true)).await;assert_eq!(result(&run).done,1);assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(parsed(&run)[0]["state"],"complete");
}
#[tokio::test]
async fn interstellar_cancel_before_actual_socket_records_not_sent_without_query_replay(){
    for point in["after-handed","before-socket","after-sql"]{crate::transport::interstellar_native::set_test_hook(point,Box::new(|owner|owner.admission().cancel().cancel()));
        let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;assert!(run.trace.writes.is_empty(),"{point}");assert_eq!(result(&run).done,0);let records=parsed(&run);assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"not_sent");assert!(records[0]["wire"].is_null());assert!(records[0]["known"].is_null());}
}
#[tokio::test]
async fn interstellar_confirmed_first_battle_survives_later_unknown_and_restart_never_replays_prefix(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::SecondUnknown).await;assert_eq!(result(&run).kind,Kind::Pending);assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),2);let original=rows(&run.source.join("diamond_spending.sqlite3"));let records=parsed(&run);assert_eq!(records[0]["state"],"complete");assert_ne!(records[1]["state"],"complete");let path=run.source.join("diamond_spending.sqlite3");
    let retry=execute(reopen(run,7,NOW,"recruit71").await,World::new(7),Fault::None).await;assert_eq!(result(&retry).kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert_eq!(rows(&path),original);
}
#[tokio::test]
async fn interstellar_lost_current_after_committed_native_prefix_retains_original_confirmed_result(){
    crate::transport::interstellar_native::set_test_hook("after-complete",Box::new(|owner|owner.admission().cancel().cancel()));let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;
    assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),1);let records=parsed(&run);assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["accepted"],true);assert_eq!(result(&run).evidence[0]["facts"].as_array().unwrap().len(),1);
}

fn free_rows(path:&Path)->Vec<(String,String,Option<String>,String)>{
    if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|row|row.get(0)).unwrap();if !exists{return vec![];}
    let mut statement=db.prepare("SELECT id,before_json,after_json,state FROM free_reward_receipts ORDER BY rowid").unwrap();let result=statement.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();result
}
#[tokio::test]
async fn interstellar_and_original_ordinary_free_can_create_the_pair_in_either_order_and_continue(){
    for keys in[vec!["sign".into(),"interstellar".into()],vec!["interstellar".into(),"sign".into()]]{
        let run=Box::pin(run_keys(fixture(options(),7,None,NOW).await,World::new(7),Fault::None,false,keys)).await;let batch=run.batch.as_ref().unwrap();assert!(batch.remaining.is_empty());assert!(batch.stop_reason.is_none());assert_eq!(batch.results.len(),2);assert!(batch.results.iter().all(|result|result.kind==Kind::Completed));
        assert_eq!(run.trace.free_writes,vec![14101]);assert_eq!(run.trace.writes.iter().filter(|row|row.0==28600&&row.1["ext_list"].as_array().is_some_and(|rows|rows.iter().any(|row|row["type"]==1))).count(),1);assert!(parsed(&run).iter().all(|row|row["state"]=="complete"));
        let receipts=free_rows(&run.root.path().join("free-rewards-v1.sqlite3"));assert_eq!(receipts.len(),1);assert_eq!(receipts[0].3,"confirmed");
    }
}
#[tokio::test]
async fn interstellar_unknown_forward_blocks_original_free_sender_on_same_role_but_not_other_role(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;let path=run.source.join("diamond_spending.sqlite3");let original=rows(&path);let source=run.source.clone();
    let same=Box::pin(run_keys(reopen(run,7,NOW,"recruit71").await,World::new(7),Fault::None,false,vec!["sign".into()])).await;assert!(same.trace.free_writes.is_empty());assert_eq!(result(&same).done,0);assert_ne!(result(&same).kind,Kind::Completed);assert_eq!(rows(&path),original);
    let other=Box::pin(run_keys(fixture(options(),8,Some(source),NOW).await,World::new(8),Fault::None,false,vec!["sign".into()])).await;assert_eq!(other.trace.free_writes,vec![14101]);assert_eq!(result(&other).kind,Kind::Completed);assert_eq!(rows(&path),original);
}
#[tokio::test]
async fn interstellar_final_attached_connection_refuses_real_ordinary_unknown_and_preserves_its_original_bytes(){
    let run=Box::pin(run_keys(fixture(options(),7,None,NOW).await,World::new(7),Fault::SignMissingAck,false,vec!["sign".into()])).await;assert_eq!(run.trace.free_writes,vec![14101]);assert_eq!(result(&run).kind,Kind::Failed);assert_eq!(result(&run).done,0);
    let receipt_path=run.root.path().join("free-rewards-v1.sqlite3");let original=free_rows(&receipt_path);assert_eq!(original.len(),1);assert_eq!(original[0].3,"attempted");
    let retry=execute(reopen(run,7,NOW,"recruit71").await,World::new(7),Fault::None).await;assert!(retry.trace.writes.is_empty());assert_eq!(result(&retry).done,0);assert_ne!(result(&retry).kind,Kind::Completed);assert_eq!(free_rows(&receipt_path),original);
    let records=parsed(&retry);assert!(records.is_empty()||records.iter().all(|row|row["state"]=="not_sent"));
}
