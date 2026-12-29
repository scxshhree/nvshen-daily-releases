use super::*;
use crate::receipts::dispatch_claim::{set_boundary, Boundary};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

type Rows = Vec<Vec<rusqlite::types::Value>>;
fn snapshot(path: &Path, table: &str) -> Rows {
    let db = Connection::open(path).unwrap();
    let mut statement = db
        .prepare(&format!("SELECT * FROM {table} ORDER BY id"))
        .unwrap();
    let columns = statement.column_count();
    let rows = statement
        .query_map([], |row| {
            (0..columns)
                .map(|index| row.get(index))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    rows
}
#[derive(Clone, Copy, Debug)]
enum OwnChange {
    Id,
    Role,
    Identity,
    Cycle,
    Day,
    Before,
    After,
    Reserved,
    Confirmed,
    NotSent,
    Deleted,
}
fn change_own(path: &Path, change: OwnChange) {
    let db = Connection::open(path).unwrap();
    let sql=match change {
        OwnChange::Id=>"UPDATE dispatch_claim_receipts_v1 SET id='changed-original'",
        OwnChange::Role=>"UPDATE dispatch_claim_receipts_v1 SET role_key=?",
        OwnChange::Identity=>"UPDATE dispatch_claim_receipts_v1 SET identity=?",
        OwnChange::Cycle=>"UPDATE dispatch_claim_receipts_v1 SET cycle=?",
        OwnChange::Day=>"UPDATE dispatch_claim_receipts_v1 SET day=day+1",
        OwnChange::Before=>"UPDATE dispatch_claim_receipts_v1 SET before_json='{\"changed\":true}'",
        OwnChange::After=>"UPDATE dispatch_claim_receipts_v1 SET after_json='{\"unexpected\":true}'",
        OwnChange::Reserved=>"UPDATE dispatch_claim_receipts_v1 SET state='reserved'",
        OwnChange::Confirmed=>"UPDATE dispatch_claim_receipts_v1 SET state='confirmed',after_json='{\"terminal\":true}'",
        OwnChange::NotSent=>"UPDATE dispatch_claim_receipts_v1 SET state='not_sent',after_json='{\"terminal\":true}'",
        OwnChange::Deleted=>"DELETE FROM dispatch_claim_receipts_v1",
    };
    if matches!(
        change,
        OwnChange::Role | OwnChange::Identity | OwnChange::Cycle
    ) {
        db.execute(sql, ["e".repeat(64)]).unwrap();
    } else {
        db.execute(sql, []).unwrap();
    }
}
#[tokio::test]
async fn queued_changed_deleted_or_terminal_original_receipt_never_sends_or_rewrites() {
    for change in [
        OwnChange::Id,
        OwnChange::Role,
        OwnChange::Identity,
        OwnChange::Cycle,
        OwnChange::Day,
        OwnChange::Before,
        OwnChange::After,
        OwnChange::Reserved,
        OwnChange::Confirmed,
        OwnChange::NotSent,
        OwnChange::Deleted,
    ] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("free-rewards-v1.sqlite3");
        let queued = path.clone();
        let retained = Arc::new(Mutex::new(None));
        let capture = retained.clone();
        crate::transport::dispatch_claim::set_queue_boundary(Box::new(move || {
            change_own(&queued, change);
            *capture.lock().unwrap() = Some(snapshot(&queued, "dispatch_claim_receipts_v1"));
        }));
        let observed = run(folder.path(), Fault::None, false, false, None).await;
        let expected = retained
            .lock()
            .unwrap()
            .take()
            .expect("exact actor queue boundary reached");
        assert_eq!(observed.result.kind, Kind::Failed, "{change:?}");
        assert_eq!(observed.result.done, 0, "{change:?}");
        assert!(!observed.commands.contains(&23806), "{change:?}");
        assert_eq!(
            snapshot(&path, "dispatch_claim_receipts_v1"),
            expected,
            "{change:?}"
        );
    }
}
#[tokio::test]
async fn queued_missing_original_database_is_not_recreated_by_final_check_or_unsent_save() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("free-rewards-v1.sqlite3");
    let queued = path.clone();
    let reached = Arc::new(AtomicBool::new(false));
    let mark = reached.clone();
    crate::transport::dispatch_claim::set_queue_boundary(Box::new(move || {
        std::fs::remove_file(queued).unwrap();
        mark.store(true, Ordering::SeqCst);
    }));
    let observed = run(folder.path(), Fault::None, false, false, None).await;
    assert!(reached.load(Ordering::SeqCst));
    assert_eq!(observed.result.kind, Kind::Failed);
    assert_eq!(observed.result.done, 0);
    assert!(!observed.commands.contains(&23806));
    assert!(!path.exists());
}
#[tokio::test]
async fn queued_same_role_reserved_or_attempted_siblings_cross_aliases_and_days_block_wire() {
    for state in ["reserved", "attempted"] {
        for alias in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("free-rewards-v1.sqlite3");
            let queued = path.clone();
            let retained = Arc::new(Mutex::new(None));
            let capture = retained.clone();
            crate::transport::dispatch_claim::set_queue_boundary(Box::new(move || {
                let db = Connection::open(&queued).unwrap();
                let identity: String = db
                    .query_row(
                        "SELECT identity FROM dispatch_claim_receipts_v1",
                        [],
                        |row| row.get(0),
                    )
                    .unwrap();
                db.execute(
                    "INSERT INTO dispatch_claim_receipts_v1
                    SELECT 'sibling-'||id,role_key,?, ?,day+1,?,before_json,NULL,created,updated
                    FROM dispatch_claim_receipts_v1",
                    rusqlite::params![
                        if alias { "e".repeat(64) } else { identity },
                        "f".repeat(64),
                        state
                    ],
                )
                .unwrap();
                drop(db);
                *capture.lock().unwrap() = Some(snapshot(&queued, "dispatch_claim_receipts_v1"));
            }));
            let observed = run(folder.path(), Fault::None, false, false, None).await;
            let before = retained
                .lock()
                .unwrap()
                .take()
                .expect("exact actor queue boundary reached");
            let after = snapshot(&path, "dispatch_claim_receipts_v1");
            assert_eq!(observed.result.kind, Kind::Failed, "{state}/{alias}");
            assert_eq!(observed.result.done, 0);
            assert!(!observed.commands.contains(&23806));
            let sibling = |rows: Rows| {
                rows.into_iter()
                    .filter(|row| {
                        matches!(
                &row[0],rusqlite::types::Value::Text(id) if id.starts_with("sibling-"))
                    })
                    .collect::<Rows>()
            };
            assert_eq!(sibling(after.clone()), sibling(before), "{state}/{alias}");
            assert_eq!(after.len(), 2);
            let own = after
                .iter()
                .find(|row| {
                    matches!(&row[0],rusqlite::types::Value::Text(id)
                if !id.starts_with("sibling-"))
                })
                .unwrap();
            assert_eq!(own[5], rusqlite::types::Value::Text("not_sent".into()));
        }
    }
}
fn insert_generic(path: &Path, task: &str, state: &str) {
    let db = Connection::open(path).unwrap();
    let identity: String = db
        .query_row(
            "SELECT identity FROM dispatch_claim_receipts_v1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let action = serde_json::to_string(&crate::receipts::FreeAction::DailyGift).unwrap();
    db.execute(
        "INSERT INTO free_reward_receipts VALUES
        ('queued-generic',?,?,?,'queued-generic',20759,?,'{\"status\":0}',NULL,1,1)",
        rusqlite::params![identity, task, action, state],
    )
    .unwrap();
}
#[tokio::test]
async fn queued_original_generic_malformed_or_dispatch_unknown_fences_are_rechecked_and_retained() {
    for (task, state) in [("dailygift", "unknown"), ("dispatch", "attempted")] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("free-rewards-v1.sqlite3");
        let queued = path.clone();
        let retained = Arc::new(Mutex::new(None));
        let capture = retained.clone();
        crate::transport::dispatch_claim::set_queue_boundary(Box::new(move || {
            insert_generic(&queued, task, state);
            *capture.lock().unwrap() = Some(snapshot(&queued, "free_reward_receipts"));
        }));
        let observed = run(folder.path(), Fault::None, false, false, None).await;
        let expected = retained
            .lock()
            .unwrap()
            .take()
            .expect("exact actor queue boundary reached");
        assert_eq!(observed.result.kind, Kind::Failed, "{task}/{state}");
        assert_eq!(observed.result.done, 0);
        assert!(!observed.commands.contains(&23806));
        assert_eq!(snapshot(&path, "free_reward_receipts"), expected);
    }
}
#[tokio::test]
async fn queued_valid_unrelated_pending_keeps_original_generic_policy_and_one_batch_success() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("free-rewards-v1.sqlite3");
    let queued = path.clone();
    let retained = Arc::new(Mutex::new(None));
    let capture = retained.clone();
    crate::transport::dispatch_claim::set_queue_boundary(Box::new(move || {
        insert_generic(&queued, "dailygift", "attempted");
        *capture.lock().unwrap() = Some(snapshot(&queued, "free_reward_receipts"));
    }));
    let observed = run(folder.path(), Fault::None, false, false, None).await;
    let expected = retained
        .lock()
        .unwrap()
        .take()
        .expect("exact actor queue boundary reached");
    assert_eq!(
        observed.result.kind,
        Kind::Completed,
        "{}",
        observed.result.detail
    );
    assert_eq!(observed.result.done, 2);
    assert_eq!(
        observed
            .commands
            .iter()
            .filter(|command| **command == 23806)
            .count(),
        1
    );
    assert_eq!(snapshot(&path, "free_reward_receipts"), expected);
    let db = Connection::open(path).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "confirmed"
    );
}
#[tokio::test]
async fn final_real_sql_wait_rechecks_source_after_acquisition_and_preserves_stable_success() {
    for changed in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("free-rewards-v1.sqlite3");
        let source = folder.path().join("source/task_params.json");
        let threads = Arc::new(Mutex::new(Vec::new()));
        let handles = threads.clone();
        let reached = Arc::new(AtomicBool::new(false));
        let mark = reached.clone();
        set_boundary(
            Boundary::FinalHandoff,
            Box::new(move || {
                let (held, wait) = std::sync::mpsc::channel();
                let thread = std::thread::spawn(move || {
                    let db = Connection::open(path).unwrap();
                    db.execute_batch("BEGIN IMMEDIATE").unwrap();
                    held.send(()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    db.execute_batch("COMMIT").unwrap();
                });
                wait.recv().unwrap();
                handles.lock().unwrap().push(thread);
                set_boundary(
                    Boundary::FinalReceiptRead,
                    Box::new(move || {
                        if changed {
                            std::fs::write(source, b"{}").unwrap();
                        }
                        mark.store(true, Ordering::SeqCst);
                    }),
                );
            }),
        );
        let observed = run(folder.path(), Fault::None, false, false, None).await;
        for thread in threads.lock().unwrap().drain(..) {
            thread.join().unwrap();
        }
        assert!(
            reached.load(Ordering::SeqCst),
            "actual post-acquisition boundary"
        );
        assert_eq!(
            observed.result.kind,
            if changed {
                Kind::Failed
            } else {
                Kind::Completed
            },
            "{}",
            observed.result.detail
        );
        assert_eq!(observed.result.done, if changed { 0 } else { 2 });
        assert_eq!(
            observed
                .commands
                .iter()
                .filter(|command| **command == 23806)
                .count(),
            usize::from(!changed)
        );
    }
}
