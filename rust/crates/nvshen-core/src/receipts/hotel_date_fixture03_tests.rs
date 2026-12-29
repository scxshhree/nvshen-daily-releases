use super::*;
use crate::receipts::Journal;

fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let journal = root.path().join("journal.sqlite3");
    let source = root.path().join("task_params.json");
    std::fs::write(&source, b"{\"date\":{\"times\":1}}").unwrap();
    (root, journal, source)
}

#[test]
fn fixture03_sql_unreached_entry_is_refused_without_source_or_database_write() {
    let (_root, path, source) = fixture();
    let before = std::fs::read(&source).unwrap();
    let registration = arm(&path, &source, "step-prepare").unwrap();
    assert!(enter(&path, "step-reserve").unwrap().is_none());
    assert!(enter(&path.with_file_name("other.sqlite3"), "step-prepare")
        .unwrap()
        .is_none());
    assert!(registration
        .finish()
        .err()
        .unwrap()
        .contains("never arrived"));
    assert!(!path.exists());
    assert_eq!(std::fs::read(&source).unwrap(), before);
    assert!(!registry().lock().unwrap().contains_key(&path));
}

#[test]
fn fixture03_sql_arming_is_per_journal_and_duplicate_owner_cannot_replace_it() {
    let (_first, path, source) = fixture();
    let (_second, other, other_source) = fixture();
    let one = arm(&path, &source, "run-reserve").unwrap();
    let two = arm(&other, &other_source, "step-reserve").unwrap();
    assert!(arm(&path, &source, "step-prepare").is_err());
    assert!(one.finish().is_err());
    assert!(two.finish().is_err());
    assert!(!registry().lock().unwrap().contains_key(&path));
    assert!(!registry().lock().unwrap().contains_key(&other));
}

#[test]
fn fixture03_sql_busy_connection_not_entry_preparation_accounts_for_actual_database_wait() {
    let (_root, path, source) = fixture();
    let before = std::fs::read(&source).unwrap();
    let registration = arm(&path, &source, "run-reserve").unwrap();
    assert!(!path.exists());
    let entry = enter(&path, "run-reserve").unwrap().unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), before);
    assert!(!entry.busy.observed.load(Ordering::SeqCst));
    assert!(!entry.busy.committed.load(Ordering::SeqCst));
    let started = Instant::now();
    Journal::new(&path).database(|_| Ok(())).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(100));
    assert!(entry.busy.observed.load(Ordering::SeqCst));
    assert!(entry.busy.committed.load(Ordering::SeqCst));
    drop(entry);
    assert!(enter(&path, "run-reserve").unwrap().is_none());
    let observed = registration.finish().unwrap();
    assert_eq!(observed.stage, "run-reserve");
    assert!(observed.held_and_contended && observed.worker_joined);
    assert!(observed.busy_callbacks > 0);
    let mut after = before;
    after.push(b' ');
    assert_eq!(std::fs::read(&source).unwrap(), after);
    assert!(!registry().lock().unwrap().contains_key(&path));
}

#[test]
fn fixture03_sql_parallel_journals_have_independent_one_use_workers_and_cleanup() {
    let workers = (0..2)
        .map(|_| {
            std::thread::spawn(|| {
                let (_root, path, source) = fixture();
                let registration = arm(&path, &source, "step-reserve").unwrap();
                let entry = enter(&path, "step-reserve").unwrap().unwrap();
                let started = Instant::now();
                Journal::new(&path).database(|_| Ok(())).unwrap();
                assert!(started.elapsed() >= Duration::from_millis(100));
                drop(entry);
                let observed = registration.finish().unwrap();
                assert_eq!(observed.stage, "step-reserve");
                assert!(observed.held_and_contended && observed.worker_joined);
                assert!(observed.busy_callbacks > 0);
                assert!(!registry().lock().unwrap().contains_key(&path));
            })
        })
        .collect::<Vec<_>>();
    for worker in workers {
        worker.join().unwrap();
    }
}
