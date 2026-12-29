//! Actual existing V8 reservation/finalizer/orderact/service/Actor/SQLite chain.
use super::*;
use crate::economic::battlepass::review_v8;
#[tokio::test]async fn battlepass_v8_review_state_commit_cancel_keeps_real_prefix_and_original_step_started(){pass_case(PassCase::CommitCancel).await;}
#[tokio::test]async fn battlepass_v8_review_state_commit_source_change_keeps_exact_sql_prefix_without_replay(){pass_case(PassCase::CommitSource).await;}
#[tokio::test]async fn battlepass_v8_review_after_release_cancel_retains_closed_terminal_and_reports_read_failure(){pass_case(PassCase::ReleaseCancel).await;}
#[tokio::test]async fn battlepass_v8_review_final_socket_cancel_keeps_zero_game_write_and_original_pending(){pass_case(PassCase::SocketCancel).await;}
#[tokio::test]async fn battlepass_v8_review_sql_wait_sees_late_original_gate_pending_and_never_sends_claim(){pass_case(PassCase::SqlLatePending).await;}
pub(super) fn arm_boundary(case:PassCase,source:&Path){
 match case{
  PassCase::CommitCancel|PassCase::CommitSource|PassCase::ReleaseCancel|PassCase::SocketCancel=>{
   let path=source.join("task_params.json");let phase=match case{PassCase::ReleaseCancel=>"released",PassCase::SocketCancel=>"socket",_=>"state"};
   crate::transport::battlepass_executor::tests::review_v8_after_handoff(Box::new(move|cancel|{let cancel=cancel.clone();review_v8::arm(phase,Box::new(move||{if matches!(case,PassCase::CommitSource){let mut raw=fs::read(&path).unwrap();raw.push(b' ');fs::write(&path,raw).unwrap();}else{cancel.cancel();}}));}));
  },
  PassCase::SqlLatePending=>{
   let path=source.join("diamond_spending.sqlite3");let mut policy=crate::spending::Policy::default();policy.reserve=0;policy.categories.insert("other".into(),100);
   let base=crate::spending::Gate::new(&path,"recruit71","gjx",7,"ns_300",policy.clone()).unwrap();base.begin("other",1,10000,i64::from(NOW),crate::spending::Options::default()).unwrap().cancel_unsent().unwrap();
   let seed=tempfile::tempdir().unwrap();let seed_path=seed.path().join("original-pending.sqlite3");let seed_gate=crate::spending::Gate::new(&seed_path,"recruit71","gjx",7,"ns_300",policy).unwrap();let mut debit=seed_gate.begin("other",1,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();debit.mark_sent(i64::from(NOW)).unwrap();drop(debit);
   let db=Connection::open_with_flags(&seed_path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let values=db.query_row("SELECT * FROM entries WHERE state='pending'",[],|row|(0..10).map(|index|row.get::<_,rusqlite::types::Value>(index)).collect::<rusqlite::Result<Vec<_>>>()).unwrap();drop(db);
   review_v8::arm("reserve",Box::new(move||{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));db.execute("INSERT INTO entries VALUES (?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(values.iter())).unwrap();db.execute_batch("COMMIT").unwrap();});}));
  },_=>{}
 }
}
