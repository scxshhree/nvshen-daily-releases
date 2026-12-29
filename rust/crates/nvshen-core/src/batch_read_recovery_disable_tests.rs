use super::*;
use std::sync::{mpsc, TryLockError};
use std::time::Duration;

fn work(store: Store) -> Arc<Recovery> {
    let revision = store.set_enabled(None, true).unwrap().revision.unwrap();
    Arc::new(Recovery {
        store,
        prepared: vec![],
        progress: Mutex::new(Progress {
            revision,
            recovered: BTreeSet::new(),
        }),
        stopping: AtomicBool::new(false),
        reading: AtomicBool::new(false),
        disable_commit: Mutex::new(()),
    })
}

#[test]
fn batch29_overlapping_stop_and_final_finish_serialize_the_original_disable_snapshot() {
    for finish_first in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let work = work(Store::new(folder.path().join("caretaker.protected")).unwrap());
        let before = work.store.snapshot().unwrap().revision;
        if finish_first {
            work.stopping.store(true, Ordering::SeqCst);
        }
        let (snapshot_tx, snapshot_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let first = work.clone();
        let original = std::thread::spawn(move || {
            DISABLE_SNAPSHOT_HOOK.with(|slot| {
                assert!(slot
                    .borrow_mut()
                    .replace(Box::new(move || {
                        snapshot_tx.send(()).unwrap();
                        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    }))
                    .is_none());
            });
            if finish_first {
                first.finish()
            } else {
                first.stop()
            }
        });
        snapshot_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(work.stopping.load(Ordering::SeqCst));
        assert_eq!(work.store.snapshot().unwrap().revision, before);
        assert!(matches!(
            work.disable_commit.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        let (started_tx, started_rx) = mpsc::channel();
        let second = work.clone();
        let overlapping = std::thread::spawn(move || {
            let entered = second.clone();
            DISABLE_ENTER_HOOK.with(|slot| {
                assert!(slot
                    .borrow_mut()
                    .replace(Box::new(move || {
                        // This disable has entered while the first holds its enabled snapshot.
                        started_tx
                            .send(matches!(
                                entered.disable_commit.try_lock(),
                                Err(TryLockError::WouldBlock)
                            ))
                            .unwrap();
                    }))
                    .is_none());
            });
            if finish_first {
                second.stop()
            } else {
                second.finish()
            }
        });
        let overlapped = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        release_tx.send(()).unwrap();
        let first_result = original.join().unwrap();
        let second_result = overlapping.join().unwrap();
        assert!(overlapped);
        assert!(first_result.is_ok(), "{first_result:?}");
        assert!(second_result.is_ok(), "{second_result:?}");
        let current = work.store.snapshot().unwrap();
        assert_eq!(current.ledger.value()["enabled"], false);
        assert!(current.pending_id.is_none());
        assert_ne!(current.revision, before);
        work.stop().unwrap();
        work.finish().unwrap();
        assert_eq!(work.store.snapshot().unwrap().revision, current.revision);
        assert_eq!(work.recovered(), 0);
    }
}
