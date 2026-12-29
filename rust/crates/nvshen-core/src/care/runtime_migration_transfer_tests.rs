use super::*;
use crate::care::planner::finish::tests::{fixture_plan,fixtures};
#[test]fn transfer_runtime_full_pending_and_original_ciphertext_chain_survive_reprotection_restart(){
    let source=tempfile::tempdir().unwrap();let original=Store::new(source.path().join("caretaker.protected")).unwrap();
    let all=fixtures();let case=all["cases"][0].clone();let(before,plan,_)=fixture_plan(&case);
    let document=Document{state:before.value().clone(),..Document::empty()};
    let seed=crate::credentials::protect(&serde_json::to_vec(&document).unwrap()).unwrap();fs::write(&original.path,seed.as_bytes()).unwrap();
    let snapshot=original.snapshot().unwrap();let reservation=original.reserve(snapshot.revision.as_deref(),&plan).unwrap();let pending_id=reservation.id().to_owned();
    let base_before=fs::read(&original.path).unwrap();let db_before=fs::read(original.path.with_file_name("caretaker-events.sqlite3")).unwrap();let anchor_before=fs::read(original.path.with_file_name("caretaker-journal.protected")).unwrap();
    let mut lineage=Capture::new();let portable=capture(&original,&mut lineage).unwrap();let lineage=lineage.finish().unwrap();
    let dest=tempfile::tempdir().unwrap();fs::create_dir(dest.path().join("legacy")).unwrap();let path=dest.path().join("caretaker.protected");
    fs::write(dest.path().join("caretaker-events.sqlite3"),&db_before).unwrap();fs::write(dest.path().join("caretaker-journal.protected"),&anchor_before).unwrap();
    let current=install_base(&path,&portable).unwrap();crate::migration_lineage::install(dest.path(),&dest.path().join("legacy"),&lineage,current.as_deref().map(Vec::as_slice)).unwrap();
    let installed=Store::new(path.clone()).unwrap();verify_installed(&installed,&portable).unwrap();let saved=installed.snapshot().unwrap();assert_eq!(saved.pending_id.as_deref(),Some(pending_id.as_str()));
    assert!(saved.plan(&[],&json!({}),i64::MAX/1000).unwrap().is_none());
    let stopped=installed.set_enabled(saved.revision.as_deref(),false).unwrap();assert_eq!(stopped.pending_id.as_deref(),Some(pending_id.as_str()));
    let restarted=Store::new(path).unwrap().snapshot().unwrap();assert_eq!(restarted.pending_id.as_deref(),Some(pending_id.as_str()));
    assert_eq!(fs::read(&original.path).unwrap(),base_before);assert_eq!(fs::read(original.path.with_file_name("caretaker-events.sqlite3")).unwrap(),db_before);assert_eq!(fs::read(original.path.with_file_name("caretaker-journal.protected")).unwrap(),anchor_before);
    // Old events remain an exact immutable prefix after a destination append.
    let db=rusqlite::Connection::open(dest.path().join("caretaker-events.sqlite3")).unwrap();let old_db=rusqlite::Connection::open(original.path.with_file_name("caretaker-events.sqlite3")).unwrap();let old:Vec<(i64,String,String,String)>=old_db.prepare("SELECT sequence,previous,hash,protected FROM caretaker_events ORDER BY sequence").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap().collect::<std::result::Result<_,_>>().unwrap();for row in old{let actual:(String,String,String)=db.query_row("SELECT previous,hash,protected FROM caretaker_events WHERE sequence=?",[row.0],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();assert_eq!(actual,(row.1,row.2,row.3));}
}
#[test]fn transfer_runtime_corrupt_original_journal_refused_without_recreating_or_resetting(){let temp=tempfile::tempdir().unwrap();let path=temp.path().join("caretaker.protected");let store=Store::new(path.clone()).unwrap();store.set_enabled(None,true).unwrap();fs::write(path.with_file_name("caretaker-journal.protected"),b"foreign-anchor").unwrap();let before=fs::read(path.with_file_name("caretaker-events.sqlite3")).unwrap();let mut lineage=Capture::new();assert!(capture(&store,&mut lineage).is_err());assert_eq!(fs::read(path.with_file_name("caretaker-events.sqlite3")).unwrap(),before);assert_eq!(fs::read(path.with_file_name("caretaker-journal.protected")).unwrap(),b"foreign-anchor");}
