//! Real saved accounts, original TCP producers and original persisted tables.
//! Definitions only: UNCOMPILED / UNRUN.
use super::*;

#[tokio::test]
async fn endless_ci_resume_early_nonempty_settlement_never_confirms_empty_rewards(){
    for fault in[EndlessFault::ResumeDirectReward,EndlessFault::ResumeDirectMissingReward]{
        let mut options=full_options();options["resume_only"]=json!(true);
        let run=run_endless2(endless2_fixture(options,7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Resume),fault).await;
        let summary=&run.batch.as_ref().unwrap().results[0];assert_eq!(summary.kind,Kind::Pending);assert_eq!(summary.done,0);
        assert!(run.trace.writes.is_empty());let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));
        assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"handed");assert!(rows[0]["known"].is_null());
        assert!(rows[0]["before"]["native"].as_array().unwrap().iter().any(|p|p["command"]==20006&&p["data"]["item_rewards"].as_array().unwrap().len()==1));
    }
}

#[derive(Clone,Copy)]enum PendingDomain{Pyramid,Box,Gift}
async fn original_pending(domain:PendingDomain,rid:u32)->(tempfile::TempDir,PathBuf,&'static str){match domain{
    PendingDomain::Pyramid=>{let(root,path)=Box::pin(super::super::pyramid_native_tests::pyramid_pending_for_arena(rid,true)).await;(root,path,"pyramid_attempts_v1")},
    PendingDomain::Box=>{let(root,path)=Box::pin(super::super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(rid,true)).await;(root,path.join("diamond_spending.sqlite3"),"guildbox_attempts_v1")},
    PendingDomain::Gift=>{assert_eq!(rid,7);let(root,source)=Box::pin(super::super::usegift_native_tests::endless2_real_pending_gift(rid)).await;(root,source.join("diamond_spending.sqlite3"),"usegift_attempts_v1")},
}}
fn import_original_table(from:&Path,to:&Path,table:&str){
    assert!(["pyramid_attempts_v1","guildbox_attempts_v1","usegift_attempts_v1"].contains(&table));
    let original=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=original.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();
    let mut statement=original.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();
    let rows=statement.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),1);
    let target=Connection::open(to).unwrap();target.execute_batch(&sql).unwrap();for row in rows{target.execute(&format!("INSERT INTO {table} VALUES (?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[inline(never)]
fn late_pending(domain:PendingDomain,point:&'static str,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
    let(_held,original,table)=original_pending(domain,rid).await;let original_bytes=fs::read(&original).unwrap();
    let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let destination=fixture.source.join("diamond_spending.sqlite3");let original_for_hook=original.clone();
    crate::transport::endless2_native::set_test_hook(point,Box::new(move |_|import_original_table(&original_for_hook,&destination,table)));
    let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;
    let report=&run.batch.as_ref().unwrap().results[0];
    if rid==7{assert_eq!(report.done,0);assert!(!run.trace.commands.contains(&23911));if matches!(point,"wire-sql"|"socket-entering"){assert!(run.trace.writes.is_empty());}else{assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==23901).count(),1);assert_eq!(report.kind,Kind::Pending);}}
    else{assert_eq!(report.done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![23901,23911]);}
    assert_eq!(fs::read(original).unwrap(),original_bytes);
    let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap(),1);
})}
#[tokio::test]async fn endless_ci_late_same_role_alias_pyramid_before_wire_socket_and_control_is_unsent(){for point in["wire-sql","socket-entering","control-wire-sql","control-socket-entering"]{late_pending(PendingDomain::Pyramid,point,7).await;}}
#[tokio::test]async fn endless_ci_late_same_role_alias_box_before_wire_socket_and_control_is_unsent(){for point in["wire-sql","socket-entering","control-wire-sql","control-socket-entering"]{late_pending(PendingDomain::Box,point,7).await;}}
#[tokio::test]async fn endless_ci_late_original_gift_blocks_control_without_clearing_unknown(){for point in["control-wire-sql","control-socket-entering"]{late_pending(PendingDomain::Gift,point,7).await;}}
#[tokio::test]async fn endless_ci_other_role_alias_pending_keeps_original_challenge_and_control_usable(){for domain in[PendingDomain::Pyramid,PendingDomain::Box]{for point in["socket-entering","control-socket-entering"]{late_pending(domain,point,9).await;}}}

#[tokio::test]
async fn endless_ci_final_socket_database_wait_rechecks_cancel_and_equal_source_before_any_wire(){
    for change in[false,true]{let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");let source=fixture.source.clone();let(done,wait)=std::sync::mpsc::channel();
        crate::transport::endless2_native::set_test_hook("socket-entering",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN IMMEDIATE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));if change{equal_replace(&source.join("task_params.json"));}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
        let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert!(run.trace.writes.is_empty());assert_eq!(run.batch.unwrap().results[0].done,0);
        let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}

#[tokio::test]
async fn endless_ci_committed_prefix_survives_later_same_role_alias_pending_and_update_refuses(){
    let(_held,original,table)=original_pending(PendingDomain::Box,7).await;
    let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let destination=fixture.source.join("diamond_spending.sqlite3");let copy=original.clone();
    crate::transport::endless2_native::set_commit_fixture("complete",Box::new(move||import_original_table(&copy,&destination,table)));
    let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);
    let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();let rows=endless2_rows(&path);assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
    assert!(run.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(path).unwrap(),before);
}

#[tokio::test]
async fn endless_ci_early_resume_unknown_survives_new_day_restart_and_blocks_source_switch(){
    let mut options=full_options();options["resume_only"]=json!(true);let first=run_endless2(endless2_fixture(options.clone(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Resume),EndlessFault::ResumeDirectReward).await;
    assert_eq!(first.batch.as_ref().unwrap().results[0].kind,Kind::Pending);let path=first.source.join("diamond_spending.sqlite3");let original=fs::read(&path).unwrap();
    let second=run_endless2(endless2_fixture(options,7,Some(first.source.clone()),NOW+86400).await,EndlessWorld::new(7,crate::endless2::Mode::Resume),EndlessFault::None).await;
    assert_eq!(second.batch.unwrap().results[0].kind,Kind::Pending);assert!(second.trace.writes.is_empty());assert!(!second.trace.commands.contains(&20060));
    assert!(first.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(path).unwrap(),original);
}

#[tokio::test]
async fn endless_ci_original_full_twentyfive_waves_all_ack_and_single_settlement(){
 let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::Long25).await;
 let summary=&run.batch.as_ref().unwrap().results[0];assert_eq!(summary.done,1);assert_eq!(summary.kind,Kind::Completed);
 assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==23901).count(),1);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==23911).count(),25);
 assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==20001).count(),25);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==20019).count(),25);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==20022).count(),1);
 let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["settlements"],1);assert_eq!(rows[0]["known"]["facts"]["rewards"]["1"],100);
}
#[tokio::test]
async fn endless_ci_original_20013_ready_playback_and_reconnect_controls_have_real_trigger_chain(){
 let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::ReplayControls).await;
 assert_eq!(run.batch.unwrap().results[0].done,1);for command in[20028,20019,20005,10958,23911]{assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==command).count(),2);}
 assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==20022).count(),1);let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");
 for command in[20028u16,20019,20005,10958,23911]{assert!(rows[0]["controls"].as_array().unwrap().iter().any(|c|c["command"]==command&&c["written"]==true));}
}

fn import_original_endless(from:&Path,to:&Path){
 let db=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='endless2_attempts_v1'",[],|r|r.get(0)).unwrap();
 let row:(String,String,String,String)=db.query_row("SELECT id,identity,role_key,record_json FROM endless2_attempts_v1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
 let target=Connection::open(to).unwrap();target.execute_batch(&sql).unwrap();target.execute("INSERT INTO endless2_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();
}
#[inline(never)]fn reverse_arena(rid:u32,point:&'static str)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
 let pending=run_endless2(endless2_alias_fixture(endless2_options(),rid,None,NOW).await,EndlessWorld::new(rid,crate::endless2::Mode::Daily),EndlessFault::MissingAck).await;assert_eq!(pending.batch.as_ref().unwrap().results[0].kind,Kind::Pending);
 let original=pending.source.join("diamond_spending.sqlite3");let bytes=fs::read(&original).unwrap();let fixture=fixture235(options235(1)).await;let target=fixture.source.join("diamond_spending.sqlite3");let original_copy=original.clone();
 crate::transport::arena235::set_late_pending_hook(point,Box::new(move||import_original_endless(&original_copy,&target)));
 let run=run235(fixture,ArenaWorld235::new(1),ArenaFault235::None).await;let report=run.report.unwrap();
 if rid==7{assert_eq!(report.settled,0);assert!(!run.trace.commands.contains(&20203));}else{assert_eq!(report.settled,1);assert!(run.trace.commands.contains(&20203));assert!(!report.pending);}
 assert_eq!(fs::read(original).unwrap(),bytes);
})}
#[tokio::test]async fn endless_ci_real_alias_unknown_is_seen_by_existing_arena_handed_wire_and_final_socket(){for point in["battle-handed-sql","battle-wire-sql","battle-socket-entering"]{reverse_arena(7,point).await;}}
#[tokio::test]async fn endless_ci_existing_arena_preserves_independent_other_role_with_alias_endless_pending(){reverse_arena(9,"battle-socket-entering").await;}

#[path="endless2_ct_runtime_tests.rs"]
mod ct_runtime;
