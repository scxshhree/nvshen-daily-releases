//! Real Store/service/Actor/TCP and one SQLite. Authored definitions, UNRUN.
use super::*;

/// Copy only canonical bytes produced by another real native invocation.
/// This helper never constructs a Step, owner, permit, ACK or completed fact.
pub(super) fn copy_native_table(from:&Path,to:&Path,table:&str) {
    assert!(["bossrealm_attempts_v1","heaven_attempts_v1","element_attempts_v1","pyramid_attempts_v1","guildbox_attempts_v1"].contains(&table));
    let donor=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=donor.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|row|row.get(0)).unwrap();
    let mut query=donor.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();
    let native=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert!(!native.is_empty());drop(query);drop(donor);
    // A brand-new journal needs the donor's original entries/recruit schema,
    // too. A solitary copied native table is correctly refused as an unknown
    // database by Journal::schema before the real writer can reserve anything.
    // Keep its complete original bytes; late injection into an existing owner
    // still appends only this actual native table inside its existing database.
    if !to.exists() {
        fs::copy(from,to).unwrap();assert_eq!(fs::read(to).unwrap(),fs::read(from).unwrap());return;
    }
    let mut target=Connection::open(to).unwrap();let transaction=target.transaction().unwrap();transaction.execute_batch(&sql).unwrap();
    for row in native {transaction.execute(&format!("INSERT INTO {table} VALUES (?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
    transaction.commit().unwrap();
}

#[inline(never)]
fn foreign_unknown(domain:&str,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>+'_>> {
    // Keep the four actual service/Actor/peer donor futures out of each
    // awaiting test's inline state, while retaining their original execution.
    match domain {
        "heaven"=>Box::pin(super::super::heaven_native_tests::heaven_pending_for_bossrealm(rid)),
        "element"=>Box::pin(super::super::element_native_tests::element_pending_for_bossrealm(rid)),
        "pyramid"=>Box::pin(super::super::pyramid_native_tests::pyramid_pending_for_arena(rid,true)),
        "guildbox"=>Box::pin(async move {let(root,source)=Box::pin(super::super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(rid,true)).await;(root,source.join("diamond_spending.sqlite3"))}),
        _=>panic!("foreign native producer {domain}"),
    }
}
fn table(domain:&str)->&'static str {match domain{"heaven"=>"heaven_attempts_v1","element"=>"element_attempts_v1","pyramid"=>"pyramid_attempts_v1","guildbox"=>"guildbox_attempts_v1",_=>panic!("domain")}}
fn one()->Value {let mut value=options();value["max_fights"]=json!(1);value}

#[tokio::test]
async fn bossrealm_combination_each_current_native_unknown_blocks_before_reservation_on_same_role_alias() {
    for domain in ["heaven","element","pyramid","guildbox"] {
        let(_root,donor)=foreign_unknown(domain,7).await;let f=fixture(one(),7,None,NOW).await;
        copy_native_table(&donor,&f.source.join("diamond_spending.sqlite3"),table(domain));
        let run=execute(f,World::new(7),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0,"{domain}");assert!(run.trace.writes.is_empty(),"{domain}");
        assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert!(run.settings.guildboss_replacement_guard().is_err());
    }
}
#[tokio::test]
async fn bossrealm_combination_each_foreign_role_unknown_keeps_real_boss_writer_independent() {
    for domain in ["heaven","element","pyramid","guildbox"] {
        let(_root,donor)=foreign_unknown(domain,8).await;let f=fixture(one(),7,None,NOW).await;
        copy_native_table(&donor,&f.source.join("diamond_spending.sqlite3"),table(domain));
        let run=execute(f,World::new(7),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,1,"{domain}");assert_eq!(run.trace.writes.len(),1);
        assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
        assert!(run.settings.guildboss_replacement_guard().is_err());
    }
}
#[tokio::test]
async fn bossrealm_combination_late_each_current_native_unknown_stops_original_last_socket() {
    for domain in ["heaven","element","pyramid","guildbox"] {
        let(_root,donor)=foreign_unknown(domain,7).await;let f=fixture(one(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");
        crate::transport::bossrealm_native::set_test_hook("before-socket-enter",Box::new(move|_|copy_native_table(&donor,&target,table(domain))));
        let run=execute(f,World::new(7),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
        assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");
    }
}
#[tokio::test]
async fn bossrealm_combination_late_each_native_unknown_stops_original_last_control_socket() {
    for domain in ["heaven","element","pyramid","guildbox"] {
        let(_root,donor)=foreign_unknown(domain,7).await;let f=fixture(one(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");
        crate::transport::bossrealm_native::set_test_hook("control-socket-entering",Box::new(move|_|copy_native_table(&donor,&target,table(domain))));
        let run=execute(f,World::new(7),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert!(run.trace.controls.is_empty());
        let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records[0]["state"],"ack");assert_eq!(records[0]["controls"][0]["written"],false);
    }
}
#[tokio::test]
async fn bossrealm_combination_complete_commit_then_late_heaven_unknown_keeps_first_confirmed_prefix() {
    let(_root,donor)=foreign_unknown("heaven",7).await;let f=fixture(options(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");
    crate::transport::bossrealm_native::set_test_hook("before-journal-create",Box::new(move|_|crate::transport::bossrealm_native::set_commit_fixture("complete",Box::new(move||copy_native_table(&donor,&target,"heaven_attempts_v1")))));
    let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["fights"],1);
    assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn bossrealm_combination_unknown_second_attempt_keeps_first_commit_across_current_store_reopen() {
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::SecondMissingAck).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let original=fs::read(&path).unwrap();
    for _ in 0..2 {
        let alias=crate::spending::identity("boss-combination-reopen","gjx",7,"ns_300").unwrap();
        assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().bossrealm_pending().unwrap());
        let store=Store::new(run.root.path().join("settings.protected"));assert!(store.guildboss_replacement_guard().is_err());
        let saved=store.snapshot().unwrap();let replacement=run.root.path().join("replacement-source");fs::create_dir_all(&replacement).unwrap();
        fs::write(replacement.join("task_params.json"),serde_json::to_vec(&json!({"bossrealm":one()})).unwrap()).unwrap();
        assert!(store.import_folder(saved.revision.as_deref(),&replacement).is_err());
    }
    assert_eq!(fs::read(&path).unwrap(),original);let records=rows(&path);assert_eq!(records[0]["state"],"complete");assert_eq!(records[1]["state"],"wire_entered");
}
#[tokio::test]
async fn bossrealm_combination_prequeue_generic_owned_commands_never_wait_for_actor() {
    let(session,_actor,mut peer,_,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;
    for command in [31001,31004] {
        let body=Codec::bundled().unwrap().encode(command,&json!({"id":1})).unwrap();
        let result=tokio::time::timeout(Duration::from_millis(100),session.request_raw(RequestSpec{command,expected:command,effect:Effect::Mutation,timeout:Duration::from_secs(6)},body,&CancellationToken::new())).await.unwrap();
        assert_eq!(result.unwrap_err().outcome,Outcome::NotSent);
    }
    let mut byte=[0];assert!(tokio::time::timeout(Duration::from_millis(20),peer.read(&mut byte)).await.is_err());
}
#[tokio::test]
async fn bossrealm_combination_native_before_metadata_tampering_never_becomes_owner_exclusion() {
    for metadata in ["identity","role_key","before"] {
        let f=fixture(one(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");
        crate::transport::bossrealm_native::set_test_hook("before-socket-enter",Box::new(move|_| {
            let db=Connection::open(target).unwrap();
            match metadata {
                "identity"=>{db.execute("UPDATE bossrealm_attempts_v1 SET identity='foreign-original-row'",[]).unwrap();},
                "role_key"=>{db.execute("UPDATE bossrealm_attempts_v1 SET role_key='foreign-original-role'",[]).unwrap();},
                _=>{let raw:String=db.query_row("SELECT record_json FROM bossrealm_attempts_v1",[],|row|row.get(0)).unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();value["before"]["run"]=json!(uuid::Uuid::new_v4().simple().to_string());db.execute("UPDATE bossrealm_attempts_v1 SET record_json=?",[serde_json::to_string(&value).unwrap()]).unwrap();},
            }
        }));
        let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(run.settings.guildboss_replacement_guard().is_err());
    }
}

#[tokio::test]
async fn bossrealm_combination_real_unknown_reopens_all_existing_shared_journal_fences_across_alias() {
    let(_root,path)=super::bossrealm_pending_for_bossrealm(7).await;let original=fs::read(&path).unwrap();
    for _reopened in 0..2 {
        let alias=crate::spending::identity("boss-shared-alias","other",7,"ns_300").unwrap();
        let fences=crate::economic::bossrealm::existing_foreign_fences_fixture(&path,&alias,7,"ns_300").unwrap();
        assert_eq!(fences.len(),4);assert!(fences.values().all(|blocked|*blocked));
        let other=crate::spending::identity("boss-other-role","other",8,"ns_300").unwrap();
        let independent=crate::economic::bossrealm::existing_foreign_fences_fixture(&path,&other,8,"ns_300").unwrap();
        assert!(independent.iter().filter(|(key,_)|**key!="replacement").all(|(_,blocked)|!*blocked));assert!(independent["replacement"]);
    }
    assert_eq!(fs::read(path).unwrap(),original);
}

#[tokio::test]
async fn bossrealm_combination_actual_last_socket_and_control_hold_same_database_writer_exclusion() {
    for point in ["after-socket-database","after-control-socket-database"] {
        let f=fixture(one(),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");
        let hit=Arc::new(std::sync::atomic::AtomicBool::new(false));let observed=hit.clone();
        crate::transport::bossrealm_native::set_test_hook(point,Box::new(move|_| {
            let db=Connection::open(path).unwrap();db.busy_timeout(Duration::ZERO).unwrap();
            assert!(db.execute_batch("BEGIN IMMEDIATE").is_err());observed.store(true,std::sync::atomic::Ordering::SeqCst);
        }));
        let run=execute(f,World::new(7),Fault::None).await;
        assert!(hit.load(std::sync::atomic::Ordering::SeqCst));assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
        assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    }
}
#[tokio::test]
async fn bossrealm_combination_cancel_after_actual_sql_lock_cannot_enter_main_or_control_socket() {
    for point in ["after-socket-database","after-control-socket-database"] {
        crate::transport::bossrealm_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));
        let run=execute(fixture(one(),7,None,NOW).await,World::new(7),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
        if point=="after-socket-database"{assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");}
        else{assert_eq!(run.trace.writes.len(),1);assert!(run.trace.controls.is_empty());assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"ack");}
    }
}
