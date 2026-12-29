use super::*;
use crate::{
    accounts::{BatchSelection, Binding, EditAccount, NewAccount, Store as Accounts},
    login::Channel,
};
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

const NOW: i64 = 1794196800;

struct Fixture {
    folder: tempfile::TempDir,
    accounts: Accounts,
    saved: crate::accounts::Snapshot,
    selection: BatchSelection,
    store: Store,
    snapshot: Snapshot,
    plan: Plan,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let accounts = Accounts::new(folder.path().join("accounts.protected"));
        let mut account = NewAccount::temporary(
            "care32-reservation-account".into(),
            "care32-reservation-password".into(),
            Channel::Gjx,
        );
        account.binding = Some(Binding {
            rid: 32,
            server_id: "ns_300".into(),
            name: "Care32 Reservation".into(),
        });
        let saved = accounts.add(None, account).unwrap();
        let ids = vec![saved.accounts[0].id.clone()];
        let selection = accounts
            .select_batch(saved.revision.as_deref(), &ids)
            .unwrap();
        let store = Store::new(folder.path().join("caretaker.protected")).unwrap();
        let snapshot = store.set_enabled(None, true).unwrap();
        let mut care = crate::care::defaults();
        for kind in ["daily", "gem", "goldtouch", "exploration"] {
            care[kind]["enabled"] = json!(false);
        }
        let plan = snapshot.plan(&saved.accounts, &care, NOW).unwrap().unwrap();
        Self {
            folder,
            accounts,
            saved,
            selection,
            store,
            snapshot,
            plan,
        }
    }

    fn edit_account(&self) {
        let row = &self.saved.accounts[0];
        self.accounts
            .edit(
                self.saved.revision.as_deref(),
                &row.id,
                EditAccount {
                    account: row.account.clone(),
                    channel: row.channel,
                    note: "care32 original account revision changed".into(),
                    enabled: row.enabled,
                    password: None,
                    clear_binding: false,
                },
            )
            .unwrap();
    }

    fn event_count(&self) -> i64 {
        rusqlite::Connection::open(self.folder.path().join("caretaker-events.sqlite3"))
            .unwrap()
            .query_row("SELECT COUNT(*) FROM caretaker_events", [], |row| row.get(0))
            .unwrap()
    }

    fn assert_unreserved(&self, original_events: i64) {
        let after = self.store.snapshot().unwrap();
        assert_eq!(after.revision, self.snapshot.revision);
        assert_eq!(after.ledger.value(), self.snapshot.ledger.value());
        assert!(!after.has_pending());
        assert!(after.is_enabled());
        assert_eq!(self.event_count(), original_events);
    }
}

#[test]
fn care32_timer_reservation_extra_rejection_at_entry_preserves_original_head() {
    let fixture = Fixture::new();
    let before = fixture.event_count();
    let accounts_before = fs::read(fixture.folder.path().join("accounts.protected")).unwrap();
    let checks = Cell::new(0);
    let extra = || {
        checks.set(checks.get() + 1);
        Err("care32 original additional source rejected".into())
    };
    let error = fixture
        .store
        .reserve_selected_guarded(
            fixture.snapshot.revision.as_deref(),
            &fixture.plan,
            &fixture.selection,
            &extra,
        )
        .err()
        .unwrap();
    assert_eq!(error, "care32 original additional source rejected");
    assert_eq!(checks.get(), 1);
    fixture.assert_unreserved(before);
    fixture.selection.recheck().unwrap();
    assert_eq!(
        fs::read(fixture.folder.path().join("accounts.protected")).unwrap(),
        accounts_before
    );
}

#[test]
fn care32_timer_reservation_composes_original_account_and_all_three_extra_checks() {
    let fixture = Fixture::new();
    let before = fixture.event_count();
    let checks = Cell::new(0);
    let extra = || {
        checks.set(checks.get() + 1);
        fixture.selection.recheck().map_err(|error| error.to_string())
    };
    let reservation = fixture
        .store
        .reserve_selected_guarded(
            fixture.snapshot.revision.as_deref(),
            &fixture.plan,
            &fixture.selection,
            &extra,
        )
        .unwrap();
    assert_eq!(checks.get(), 3);
    let after = fixture.store.snapshot().unwrap();
    assert_eq!(after.pending_id.as_deref(), Some(reservation.id()));
    assert_eq!(after.revision.as_deref(), Some(reservation.revision()));
    assert_eq!(fixture.event_count(), before + 1);
    fixture.selection.recheck().unwrap();
}

#[test]
fn care32_timer_reservation_extra_rejection_after_sql_or_before_commit_rolls_back() {
    for reject_at in [2, 3] {
        let fixture = Fixture::new();
        let before = fixture.event_count();
        let checks = Cell::new(0);
        let extra = || {
            checks.set(checks.get() + 1);
            if checks.get() == reject_at {
                Err("care32 guarded original boundary expired".into())
            } else {
                Ok(())
            }
        };
        let error = fixture
            .store
            .reserve_selected_guarded(
                fixture.snapshot.revision.as_deref(),
                &fixture.plan,
                &fixture.selection,
                &extra,
            )
            .err()
            .unwrap();
        assert_eq!(error, "care32 guarded original boundary expired");
        assert_eq!(checks.get(), reject_at);
        fixture.assert_unreserved(before);
        fixture.selection.recheck().unwrap();
    }
}

#[test]
fn care32_timer_reservation_original_account_rejection_precedes_extra_guard() {
    let fixture = Fixture::new();
    let before = fixture.event_count();
    fixture.edit_account();
    let checks = Cell::new(0);
    let extra = || {
        checks.set(checks.get() + 1);
        Ok(())
    };
    let error = fixture
        .store
        .reserve_selected_guarded(
            fixture.snapshot.revision.as_deref(),
            &fixture.plan,
            &fixture.selection,
            &extra,
        )
        .err()
        .unwrap();
    assert_eq!(error, crate::accounts::Error::Changed.to_string());
    assert_eq!(checks.get(), 0);
    fixture.assert_unreserved(before);
}

#[test]
fn care32_timer_reservation_account_edit_inside_extra_is_rechecked_in_transaction() {
    let fixture = Fixture::new();
    let before = fixture.event_count();
    let checks = Cell::new(0);
    let extra = || {
        checks.set(checks.get() + 1);
        assert_eq!(checks.get(), 1);
        fixture.edit_account();
        Ok(())
    };
    let error = fixture
        .store
        .reserve_selected_guarded(
            fixture.snapshot.revision.as_deref(),
            &fixture.plan,
            &fixture.selection,
            &extra,
        )
        .err()
        .unwrap();
    assert_eq!(error, crate::accounts::Error::Changed.to_string());
    assert_eq!(checks.get(), 1);
    fixture.assert_unreserved(before);
}

#[test]
fn care32_timer_reservation_extra_is_rechecked_after_actual_sqlite_wait() {
    let fixture = Fixture::new();
    let before = fixture.event_count();
    let path = fixture.folder.path().join("caretaker-events.sqlite3");
    let current = Arc::new(AtomicBool::new(true));
    let changed = current.clone();
    let waited = Arc::new(AtomicBool::new(false));
    let observed = waited.clone();
    let worker = Arc::new(Mutex::new(None));
    let original_worker = worker.clone();
    recovery::set_commit_hook(Box::new(move || {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (busy_tx, busy_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut db = rusqlite::Connection::open(path).unwrap();
            let tx = db.transaction().unwrap();
            let _: i64 = tx
                .query_row("SELECT COUNT(*) FROM caretaker_events", [], |row| row.get(0))
                .unwrap();
            ready_tx.send(()).unwrap();
            busy_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            observed.store(true, Ordering::SeqCst);
            changed.store(false, Ordering::SeqCst);
            tx.commit().unwrap();
        });
        ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe::observe_next_existing_open(
            busy_tx,
        )
        .unwrap();
        *original_worker.lock().unwrap() = Some(thread);
    }));
    let checks = Cell::new(0);
    let extra = || {
        checks.set(checks.get() + 1);
        if current.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err("care32 additional source expired during original SQL wait".into())
        }
    };
    let result = fixture.store.reserve_selected_guarded(
        fixture.snapshot.revision.as_deref(),
        &fixture.plan,
        &fixture.selection,
        &extra,
    );
    worker.lock().unwrap().take().unwrap().join().unwrap();
    assert!(waited.load(Ordering::SeqCst));
    assert_eq!(
        result.err().unwrap(),
        "care32 additional source expired during original SQL wait"
    );
    assert_eq!(checks.get(), 2);
    fixture.assert_unreserved(before);
    fixture.selection.recheck().unwrap();
}
