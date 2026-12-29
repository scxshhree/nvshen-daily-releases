//! Independent review regressions. Real Session/Actor/service/SQL; UNCOMPILED/UNRUN.
use super::*;

#[tokio::test]
async fn pyramid_revision_generic_session_30112_without_sealed_owner_writes_zero_bytes(){
    let root=tempfile::tempdir().unwrap();let marker=root.path().join("unchanged-receipt.json");
    fs::write(&marker,b"original unrelated receipt").unwrap();
    let(session,mut actor,mut peer,_,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;
    actor.heartbeat_interval=Duration::from_secs(600);
    let caller=async {
        let error=session.request(Codec::bundled().unwrap(),crate::transport::RequestSpec{
            command:30112,expected:30112,effect:crate::transport::Effect::Mutation,timeout:Duration::from_secs(6)},
            &json!({}),&CancellationToken::new()).await.unwrap_err();
        assert_eq!(error.outcome,crate::transport::Outcome::NotSent);
        assert_eq!(error.cause,crate::transport::Cause::ScopeChanged);session.close().await;
    };
    let observed=async {let mut bytes=Vec::new();peer.read_to_end(&mut bytes).await.unwrap();bytes};
    let((),(),bytes)=tokio::join!(caller,actor.run(),observed);
    assert!(bytes.is_empty());assert_eq!(fs::read(marker).unwrap(),b"original unrelated receipt");
    assert!(!root.path().join("diamond_spending.sqlite3").exists());
    assert!(!root.path().join("pyramid_free_receipts").exists());
}

#[tokio::test]
async fn pyramid_revision_wire_sql_wait_past_original_activity_end_never_enters_socket(){
    use std::sync::atomic::{AtomicU32,Ordering};
    let fixture=fixture(options(),7,None,NOW).await;let started=fixture.native_started;
    let path=fixture.source.join("diamond_spending.sqlite3");
    let expires=std::sync::Arc::new(AtomicU32::new(0));let observed=expires.clone();
    let(done,wait)=std::sync::mpsc::channel();
    crate::transport::pyramid_native::set_test_hook("wire-sql",Box::new(move|_|{
        let end=observed.load(Ordering::SeqCst);assert!(end>NOW);
        let until=started+Duration::from_secs(u64::from(end-NOW))+Duration::from_millis(50);
        let remaining=until.saturating_duration_since(Instant::now());
        // The fixture remains inside all original selected/collected deadlines.
        assert!(remaining<Duration::from_secs(5));
        let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        std::thread::spawn(move||{
            std::thread::sleep(remaining);db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();
        });
    }));
    let mut world=World::new(7);world.end=0;world.end_observer=Some(expires);
    let run=public(fixture,world,Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Failed);
    assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&30112));
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"not_sent");assert!(rows[0]["wire"].is_null());
    let receipt:Value=serde_json::from_slice(&fs::read(receipt_path(&run.source,7)).unwrap()).unwrap();
    assert!(receipt["pending"].is_null());assert!(receipt["completed"].is_null());
}

#[tokio::test]
async fn pyramid_revision_final_socket_cancel_rechecks_original_owner_and_keeps_not_sent(){
    let fixture=fixture(options(),7,None,NOW).await;
    crate::transport::pyramid_native::set_test_hook("before-socket-enter",Box::new(move|cancel|cancel.cancel()));
    let run=public(fixture,World::new(7),Fault::None).await;
    assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&30112));
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"not_sent");assert!(rows[0]["wire"].is_null());
}

#[tokio::test]
async fn pyramid_revision_final_socket_equal_source_replacement_keeps_zero_write(){
    let fixture=fixture(options(),7,None,NOW).await;let params=fixture.source.join("task_params.json");
    let original=fs::read(&params).unwrap();
    crate::transport::pyramid_native::set_test_hook("before-socket-enter",Box::new(move|_|equal_replace(&params)));
    let run=public(fixture,World::new(7),Fault::None).await;
    assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&30112));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");
}


#[tokio::test]
async fn pyramid_revision_shared_parent_bracket_keeps_alias_unknown_and_final_source_refusal(){
    let fixture=fixture_account(options(),7,None,NOW,"pyramid-bracket-alias").await;
    let run=public(fixture,World::new(7),Fault::MissingAck).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{}",batch.results[0].detail);
    assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();
    crate::economic::assert_combination_pending_original(&path,7,"ns_300",true);
    assert_eq!(fs::read(&path).unwrap(),before);
    let fixture=fixture_account(options(),7,None,NOW,"pyramid-bracket-source").await;
    let params=fixture.source.join("task_params.json");let raw=fs::read(&params).unwrap();
    crate::transport::pyramid_native::set_test_hook("before-socket-enter",Box::new(move|_|equal_replace(&params)));
    let run=public(fixture,World::new(7),Fault::None).await;
    assert_eq!(run.batch.unwrap().results[0].done,0);
    assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&30112));
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");
}
