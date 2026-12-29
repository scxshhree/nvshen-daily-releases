//! A fixed bundled asset-label map never replaces current SQLite or wallet facts.
use super::*;
#[tokio::test]
async fn crossarena_warmed_resource_rules_reject_changed_raw_columns_corruption_and_preserve_unknown_on_reopen(){
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];
    let run=cross_run(world,CrossFault::None,None,false).await;
    assert_eq!(run.result.as_ref().unwrap().kind,Kind::Completed,"{}",run.result.as_ref().unwrap().detail);
    let original=cross_rows(&run.path);assert_eq!(states(&original),vec!["complete","complete"]);
    let db=Connection::open(&run.path).unwrap();
    crate::economic::crossarena::check_replacement_clear(&db).unwrap();
    let id=&original[0].0;
    let role_key:String=db.query_row("SELECT role_key FROM crossarena_attempts_v1 WHERE id=?",[id],|row|row.get(0)).unwrap();
    db.execute("UPDATE crossarena_attempts_v1 SET role_key=? WHERE id=?",rusqlite::params!["0".repeat(64),id]).unwrap();
    assert_eq!(crate::economic::crossarena::check_replacement_clear(&db),Err(crate::economic::Error::Storage));
    db.execute("UPDATE crossarena_attempts_v1 SET role_key=? WHERE id=?",rusqlite::params![role_key,id]).unwrap();
    let changed=original[0].1.replacen("\"schema\":1","\"schema\":2",1);assert_ne!(changed,original[0].1);
    for corrupt in[changed,"{".into()]{
        db.execute("UPDATE crossarena_attempts_v1 SET record_json=? WHERE id=?",rusqlite::params![corrupt,id]).unwrap();
        assert_eq!(crate::economic::crossarena::check_replacement_clear(&db),Err(crate::economic::Error::Storage));
        db.execute("UPDATE crossarena_attempts_v1 SET record_json=? WHERE id=?",rusqlite::params![original[0].1,id]).unwrap();
    }
    drop(db);
    let reopened=Connection::open_with_flags(&run.path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    crate::economic::crossarena::check_replacement_clear(&reopened).unwrap();drop(reopened);
    assert_eq!(cross_rows(&run.path),original);
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];
    let unknown=cross_run(world,CrossFault::MissingAck,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),false).await;
    assert_eq!(unknown.trace.writes.len(),1);let pending=cross_rows(&run.path);
    assert_eq!(&pending[..original.len()],original.as_slice());assert_eq!(states(&pending).last().map(String::as_str),Some("wire_entered"));
    crate::economic::assert_combination_pending_original(&run.path,7,"ns_300",true);
    crate::economic::assert_combination_pending_original(&run.path,9,"ns_300",false);
    let mut world=CrossWorld::new(4);world.now=NOW+86400;world.claimed=vec![1,3];
    let next=cross_run(world,CrossFault::None,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),false).await;
    assert!(next.trace.writes.is_empty());assert_eq!(cross_rows(&run.path),pending);
}
