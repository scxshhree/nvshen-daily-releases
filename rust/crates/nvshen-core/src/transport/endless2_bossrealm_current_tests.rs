//! Actual saved service/native rows. Definitions only, UNCOMPILED / UNRUN.
use super::*;
use super::super::bossrealm_native_tests::current_combination as boss;

pub(crate) fn pending_donor(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(async move{
    let run=run_endless2(endless2_alias_fixture(endless2_options(),rid,None,NOW).await,EndlessWorld::new(rid,crate::endless2::Mode::Daily),EndlessFault::MissingAck).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");let values=endless2_rows(&path);assert_eq!(values.len(),1);assert_eq!(values[0]["before"]["account"],"endless-native-alias");
    (run.root,path)
})}
pub(crate) fn copy_native(from:&Path,to:&Path,table:&str){
    use rusqlite::OptionalExtension;
    assert!(["bossrealm_attempts_v1","endless2_attempts_v1"].contains(&table));assert_ne!(from,to);
    let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    // Retain the real donor's neutral base schema. A native-only database is
    // deliberately rejected by original Journal::schema before any reserve.
    // These free donors have no spending rows; none are synthesized or erased.
    let entries_sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='entries'",[],|r|r.get(0)).unwrap();
    assert_eq!(input.query_row::<u64,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();
    let mut query=input.prepare(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();
    let values=query.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!values.is_empty());
    let mut output=Connection::open(to).unwrap();let tx=output.transaction().unwrap();
    let existing:Option<String>=tx.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='entries'",[],|r|r.get(0)).optional().unwrap();
    if let Some(existing)=existing{assert_eq!(existing,entries_sql);}else{tx.execute_batch(&entries_sql).unwrap();}
    tx.execute_batch(&sql).unwrap();
    for row in values{tx.execute(&format!("INSERT INTO {table}(rowid,id,identity,role_key,record_json) VALUES (?,?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3,row.4]).unwrap();}tx.commit().unwrap();
}
#[tokio::test]
async fn endless_co_current_boss_alias_unknown_blocks_daily_full_resume_after_store_reopen_and_new_day(){
    let(_donor,source)=boss::pending_donor(7).await;let bytes=fs::read(&source).unwrap();
    for epoch in[NOW,NOW+86400]{for mode in[crate::endless2::Mode::Daily,crate::endless2::Mode::Full,crate::endless2::Mode::Resume]{
        let mut options=if mode==crate::endless2::Mode::Daily{endless2_options()}else{full_options()};if mode==crate::endless2::Mode::Resume{options["resume_only"]=json!(true);}
        let f=endless2_fixture(options,7,None,epoch).await;let target=f.source.join("diamond_spending.sqlite3");copy_native(&source,&target,"bossrealm_attempts_v1");
        let mut world=EndlessWorld::new(7,mode);world.now=epoch;let run=run_endless2(f,world,EndlessFault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(endless2_rows(&target).is_empty());
        assert!(run.settings.guildboss_replacement_guard().is_err());let saved=run.settings.snapshot().unwrap();let new=run.root.path().join("replacement");fs::create_dir(&new).unwrap();fs::write(new.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&new).is_err());
    }}assert_eq!(fs::read(source).unwrap(),bytes);
}
#[tokio::test]
async fn endless_co_current_boss_other_role_preserves_original_real_primary_and_controls(){
    let(_donor,source)=boss::pending_donor(9).await;let f=endless2_fixture(endless2_options(),7,None,NOW).await;copy_native(&source,&f.source.join("diamond_spending.sqlite3"),"bossrealm_attempts_v1");
    let _=crate::transport::economic_socket_combination::take_leases();let run=run_endless2(f,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![23901,23911]);
    assert_eq!(crate::transport::economic_socket_combination::take_leases(),vec!["endless2","endless2"]);
}
#[tokio::test]
async fn endless_co_late_current_boss_pending_stops_exact_wire_and_each_control_socket(){
    for point in["wire-sql","socket-entering","control-wire-sql","control-socket-entering"]{
        let(_donor,source)=boss::pending_donor(7).await;let f=endless2_fixture(endless2_options(),7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
        crate::transport::endless2_native::set_test_hook(point,Box::new(move|_|copy_native(&source,&destination,"bossrealm_attempts_v1")));
        let run=run_endless2(f,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(!run.trace.commands.contains(&23911));
        if point.starts_with("control"){assert_eq!(run.trace.writes.len(),1);assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);}else{assert!(run.trace.writes.is_empty());}
    }
}
#[tokio::test]
async fn endless_co_committed_prefix_is_retained_after_current_boss_alias_unknown_arrives(){
    let(_donor,source)=boss::pending_donor(7).await;let f=endless2_fixture(endless2_options(),7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
    crate::transport::endless2_native::set_commit_fixture("complete",Box::new(move||copy_native(&source,&destination,"bossrealm_attempts_v1")));
    let run=run_endless2(f,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn endless_co_real_saved_two_modes_each_wire_has_one_own_lease_and_no_reverse_lease(){
    for mode in[crate::endless2::Mode::Daily,crate::endless2::Mode::Full]{let options=if mode==crate::endless2::Mode::Daily{endless2_options()}else{full_options()};
        let _=crate::transport::economic_socket_combination::take_leases();let _=crate::transport::endless2_native::take_reverse_lease_count();
        let run=run_endless2(endless2_fixture(options,7,None,NOW).await,EndlessWorld::new(7,mode),EndlessFault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
        let leases=crate::transport::economic_socket_combination::take_leases();assert_eq!(leases.len(),run.trace.writes.len());assert!(leases.iter().all(|kind|*kind=="endless2"));assert_eq!(crate::transport::endless2_native::take_reverse_lease_count(),0);
    }
}
#[tokio::test]
async fn endless_co_current_final_lock_rechecks_original_native_cancel_and_same_byte_source(){
    for replace in[false,true]{let f=endless2_fixture(endless2_options(),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");let params=f.source.join("task_params.json");let(done,wait)=std::sync::mpsc::channel();
        crate::transport::endless2_native::set_test_hook("socket-entering",Box::new(move|cancel|{let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(180));if replace{equal_replace(&params);}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
        let run=run_endless2(f,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
    }
}

#[path="endless2_crossrole_cy_r1_tests.rs"]
mod crossrole_cy_r1;
