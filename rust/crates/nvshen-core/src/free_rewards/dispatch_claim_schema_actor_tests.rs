//! Child of ORIGINAL free_rewards::dispatch_claim::tests; reuse its original run().
use super::*;
use crate::receipts::dispatch_claim::{set_boundary, Boundary};
use std::{
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Mutex},
    thread,
    time::Duration,
};

fn index_count(path: &Path) -> i64 {
    Connection::open(path).unwrap().query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name='dispatch_claim_role_v1'",
        [], |row| row.get(0),
    ).unwrap()
}

fn original_attempt(path: &Path) -> (String, String, Option<String>) {
    Connection::open(path).unwrap().query_row(
        "SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1",
        [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap()
}

#[tokio::test]
async fn original_actor_refuses_index_deleted_after_prepare_without_wire_or_repair() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("free-rewards-v1.sqlite3");
    let changed = path.clone();
    let before = Arc::new(Mutex::new(None));
    let observed_before = Arc::clone(&before);
    set_boundary(Boundary::FinalHandoff, Box::new(move || {
        *observed_before.lock().unwrap() = Some(original_attempt(&changed));
        Connection::open(&changed).unwrap()
            .execute_batch("DROP INDEX dispatch_claim_role_v1").unwrap();
    }));
    let observed = run(folder.path(), Fault::None, false, false, None).await;
    let expected = before.lock().unwrap().clone().expect("The actual final handoff was reached");
    assert_eq!(expected.0, "attempted");
    assert_eq!(observed.result.kind, Kind::Failed);
    assert_eq!(observed.result.done, 0);
    assert!(!observed.commands.contains(&23806));
    assert_eq!(index_count(&path), 0);
    assert_eq!(original_attempt(&path), expected);
}

#[tokio::test]
async fn original_actor_observes_index_deletion_during_actual_final_sql_wait() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("free-rewards-v1.sqlite3");
    let changed = path.clone();
    let before = Arc::new(Mutex::new(None));
    let observed_before = Arc::clone(&before);
    let joined = Arc::new(Mutex::new(None));
    let join_slot = Arc::clone(&joined);
    let waited = Arc::new(AtomicBool::new(false));
    let worker_waited = Arc::clone(&waited);
    set_boundary(Boundary::FinalHandoff, Box::new(move || {
        *observed_before.lock().unwrap() = Some(original_attempt(&changed));
        let (held, acquired) = mpsc::channel();
        let (first_busy, busy_seen) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut db = Connection::open(&changed).unwrap();
            db.busy_timeout(Duration::from_secs(5)).unwrap();
            let tx = db.transaction_with_behavior(
                rusqlite::TransactionBehavior::Immediate,
            ).unwrap();
            held.send(()).unwrap();
            busy_seen.recv_timeout(Duration::from_secs(5))
                .expect("The original final ReceiptOrigin actually entered SQLite busy wait");
            worker_waited.store(true, Ordering::SeqCst);
            tx.execute_batch("DROP INDEX dispatch_claim_role_v1").unwrap();
            tx.commit().unwrap();
        });
        acquired.recv_timeout(Duration::from_secs(5)).unwrap();
        crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe
            ::observe_next_existing_open(first_busy).unwrap();
        *join_slot.lock().unwrap() = Some(worker);
    }));
    let observed = run(folder.path(), Fault::None, false, false, None).await;
    joined.lock().unwrap().take().expect("The real final handoff was reached")
        .join().unwrap();
    assert!(waited.load(Ordering::SeqCst));
    let expected = before.lock().unwrap().clone().unwrap();
    assert_eq!(expected.0, "attempted");
    assert_eq!(observed.result.kind, Kind::Failed);
    assert_eq!(observed.result.done, 0);
    assert!(!observed.commands.contains(&23806));
    assert_eq!(index_count(&path), 0);
    assert_eq!(original_attempt(&path), expected);
}
