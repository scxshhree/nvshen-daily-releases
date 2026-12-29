use super::*;
use crate::transport::tower_first_buy_tests::{Harness, Mode};

#[cfg(windows)]
#[tokio::test]
async fn tower_funding_reserve_and_cancel_preserve_original_ten_column_entries() {
    let h = Harness::new(Mode::Success).await;
    let journal = h.journal();
    let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
    assert_eq!(h.states(), ("reserved".into(), "pending".into(), None));
    assert_eq!(
        journal.check_admission(Domain::EquipmentDaily),
        Err(Error::Pending)
    );
    let db = h.db();
    assert_eq!(
        Journal::columns(&db, "entries").unwrap(),
        [
            "id", "identity", "day", "category", "reserved", "spent", "income", "state", "created",
            "updated"
        ]
    );
    permit.cancel_unhanded().unwrap();
    assert_eq!(h.states(), ("not_sent".into(), "cancelled".into(), None));
    assert!(journal.check_admission(Domain::Donation).is_ok());
    drop(permit);
    drop(db);
    assert!(h.finish().await.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn tower_funding_each_insert_fault_rolls_back_business_entry_and_link() {
    for table in ["entries", "tower_first_buys", "tower_funding_links"] {
        let h = Harness::new(Mode::Success).await;
        let original = h.original().await;
        let journal = h.journal();
        journal.database(|db| create(db)).unwrap();
        h.db()
            .execute_batch(&format!(
                "CREATE TRIGGER stop_reserve BEFORE INSERT ON {table}
            BEGIN SELECT RAISE(ABORT,'reserve-fault'); END;"
            ))
            .unwrap();
        assert!(journal.reserve_first_tower_buy(original).is_err());
        for table in ["entries", "tower_first_buys", "tower_funding_links"] {
            let count: u64 = h
                .db()
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0);
        }
        assert!(h.finish().await.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn tower_funding_prepare_and_cancel_update_faults_preserve_atomic_rows() {
    for target in ["prepare", "cancel"] {
        let h = Harness::new(Mode::Success).await;
        let mut permit = h
            .journal()
            .reserve_first_tower_buy(h.original().await)
            .unwrap();
        if target == "prepare" {
            h.db()
                .execute_batch(
                    "CREATE TRIGGER stop_prepare BEFORE UPDATE OF state ON tower_first_buys
                WHEN NEW.state='attempted' BEGIN SELECT RAISE(ABORT,'prepare-fault'); END;",
                )
                .unwrap();
            assert_eq!(permit.prepare_durable(), Err(Error::Storage));
        } else {
            h.db()
                .execute_batch(
                    "CREATE TRIGGER stop_cancel BEFORE UPDATE OF state ON tower_first_buys
                WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'cancel-fault'); END;",
                )
                .unwrap();
            assert_eq!(permit.cancel_unhanded(), Err(Error::Storage));
        }
        assert_eq!(h.states(), ("reserved".into(), "pending".into(), None));
        drop(permit);
        assert_eq!(
            h.journal().check_admission(Domain::Donation),
            Err(Error::Pending)
        );
        assert!(h.finish().await.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn tower_funding_restart_and_changed_or_orphan_link_block_other_domains() {
    for tamper in ["none", "amount", "missing", "identity"] {
        let h = Harness::new(Mode::Success).await;
        let permit = h
            .journal()
            .reserve_first_tower_buy(h.original().await)
            .unwrap();
        drop(permit);
        let db = h.db();
        match tamper {
            "amount" => {
                db.execute(
                    "UPDATE tower_funding_links SET quote_sha256=?",
                    ["a".repeat(64)],
                )
                .unwrap();
            }
            "missing" => {
                db.execute("DELETE FROM tower_funding_links", []).unwrap();
            }
            "identity" => {
                db.execute(
                    "UPDATE tower_funding_links SET identity=?",
                    ["b".repeat(64)],
                )
                .unwrap();
            }
            _ => {}
        }
        assert_eq!(
            h.journal().check_admission(Domain::Donation),
            Err(if tamper == "none" {
                Error::Pending
            } else {
                Error::Storage
            })
        );
        drop(db);
        assert!(h.finish().await.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn tower_funding_original_role_policy_limits_and_old_pending_are_enforced() {
    for limit in ["day", "category", "reserve", "pending"] {
        let mut policy = crate::spending::Policy::default();
        match limit {
            "day" => policy.day_limit = 19,
            "category" => {
                policy.categories.insert("tower".into(), 19);
            }
            "reserve" => policy.reserve = 5000,
            _ => {}
        }
        let h = Harness::with_policy(Mode::Success, policy.clone()).await;
        if limit == "pending" {
            crate::spending::Gate::new(
                &h.source.path().join("diamond_spending.sqlite3"),
                "fixture",
                "gjx",
                7,
                "ns_300",
                policy,
            )
            .unwrap()
            .begin(
                "other",
                1,
                5000,
                1793621877,
                crate::spending::Options {
                    unlimited: true,
                    allow_accounted_quickbattle: false,
                    full_approval: false,
                },
            )
            .unwrap();
        }
        assert!(h
            .journal()
            .reserve_first_tower_buy(h.original().await)
            .is_err());
        let db = h.db();
        if Journal::exists(&db, ACTIONS).unwrap() {
            let count: u64 = db
                .query_row("SELECT COUNT(*) FROM tower_first_buys", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0);
        }
        drop(db);
        assert!(h.finish().await.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn tower_funding_saved_revision_drift_or_foreign_db_cannot_reserve() {
    for drift in [false, true] {
        let h = Harness::new(Mode::Success).await;
        let original = h.original().await;
        let other = tempfile::tempdir().unwrap();
        let journal = if drift {
            h.drift();
            h.journal()
        } else {
            Journal::new(
                &other.path().join("diamond_spending.sqlite3"),
                &h.identity(),
            )
            .unwrap()
        };
        assert!(journal.reserve_first_tower_buy(original).is_err());
        assert!(!other.path().join("diamond_spending.sqlite3").exists());
        assert!(h.finish().await.is_empty());
    }
}
