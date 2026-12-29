//! Same-connection spending fences do not create a noncanonical Journal.
use super::*;

const NOW: i64 = 1_793_620_000;

fn identity() -> String {
    crate::spending::identity("path-fixture", "gjx", 7, "ns_300").unwrap()
}

fn gate(path: &Path, account: &str) -> crate::spending::Gate {
    crate::spending::Gate::new(
        path,
        account,
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap()
}

fn pending_economic(folder: &tempfile::TempDir, attempted: bool) -> PathBuf {
    let path = folder.path().join("diamond_spending.sqlite3");
    let journal = Journal::new(&path, &identity()).unwrap();
    let role = Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let quote = Quote::donation(
        &role,
        Guild::new(9, "ns_300").unwrap(),
        NOW,
        Revisions::new(&"a".repeat(64), Some(&"b".repeat(64)), None).unwrap(),
        &json!({"business":{"original":true},"resources":{"coin":20000,"material":3}}),
    )
    .unwrap();
    let mut permit = journal.reserve(quote).unwrap();
    if attempted {
        permit.prepare_send(NOW).unwrap();
    }
    drop(permit);
    path
}

#[test]
fn spending_path_arbitrary_basename_preserves_gate_and_canonical_journal_refusal() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ledger.sqlite3");
    assert!(matches!(
        Journal::new(&path, &identity()),
        Err(Error::Invalid)
    ));
    let original = gate(&path, "path-fixture");
    let mut debit = original
        .begin(
            "dispatch",
            50,
            5000,
            NOW,
            crate::spending::Options::default(),
        )
        .unwrap();
    debit.cancel_unsent().unwrap();
    assert_eq!(original.summary(NOW).unwrap().pending, 0);
    assert!(matches!(
        Journal::new(&path, &identity()),
        Err(Error::Invalid)
    ));
    let db = Connection::open_in_memory().unwrap();
    assert!(matches!(
        Journal::records_in(&db, "invalid"),
        Err(Error::Invalid)
    ));
}

#[test]
fn spending_path_arbitrary_basename_retains_full_pending_economic_validation() {
    for change in [
        "reserved",
        "attempted",
        "quote",
        "canonical",
        "cost",
        "terminal",
    ] {
        let folder = tempfile::tempdir().unwrap();
        let canonical = pending_economic(&folder, change == "attempted");
        let path = folder.path().join("ledger.sqlite3");
        std::fs::copy(&canonical, &path).unwrap();
        let db = Connection::open(&path).unwrap();
        match change {
            "quote" => {
                db.execute("UPDATE economic_actions SET quote_json='{}'", [])
                    .unwrap();
            }
            "canonical" => {
                db.execute("UPDATE economic_actions SET canonical='foreign'", [])
                    .unwrap();
            }
            "cost" => {
                db.execute("UPDATE economic_actions SET cost_json='[]'", [])
                    .unwrap();
            }
            "terminal" => {
                db.execute("UPDATE economic_actions SET after_json='{}'", [])
                    .unwrap();
            }
            _ => {}
        }
        drop(db);
        let result = gate(&path, "path-fixture").begin(
            "dispatch",
            50,
            5000,
            NOW,
            crate::spending::Options::default(),
        );
        if ["reserved", "attempted"].contains(&change) {
            assert!(
                matches!(result, Err(crate::spending::Error::Pending)),
                "{change}"
            );
        } else {
            assert!(
                matches!(result, Err(crate::spending::Error::Storage)),
                "{change}"
            );
        }
    }
}

#[test]
fn spending_path_same_connection_uses_uncommitted_rows_and_exact_identity() {
    let folder = tempfile::tempdir().unwrap();
    let canonical = pending_economic(&folder, false);
    let path = folder.path().join("ledger.sqlite3");
    std::fs::copy(canonical, &path).unwrap();
    let mut db = Connection::open(&path).unwrap();
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    let owner = identity();
    let foreign = crate::spending::identity("other", "gjx", 7, "ns_300").unwrap();
    assert_eq!(
        tower::sweep::check_spending_reservation(&transaction, &owner),
        Err(Error::Pending),
    );
    assert!(tower::sweep::check_spending_reservation(&transaction, &foreign).is_ok());
    transaction
        .execute(
            "UPDATE economic_actions SET canonical='uncommitted-corruption'",
            [],
        )
        .unwrap();
    assert_eq!(
        tower::sweep::check_spending_reservation(&transaction, &owner),
        Err(Error::Storage),
    );
    transaction.rollback().unwrap();
    assert_eq!(
        tower::sweep::check_spending_reservation(&db, &owner),
        Err(Error::Pending),
    );
}

#[cfg(windows)]
#[tokio::test]
async fn spending_path_arbitrary_basename_keeps_pending_free_and_paid_tower_fences() {
    use crate::transport::tower_sweep_tests::{row, Case, Harness, State};
    for paid in [false, true] {
        let initial = if paid {
            State {
                count: 0,
                daily: 2,
                ..State::default()
            }
        } else {
            State::default()
        };
        let h = Harness::new(Case::Success, Some(row()), initial).await;
        if paid {
            let run = h.admission.tower_run("fixture", "gjx", &h.role).unwrap();
            let original = crate::tower::native::first_buy::TowerFirstBuy::capture(
                &Codec::new(crate::PROTOCOL).unwrap(),
                &h.session,
                h.session.observe_tower(&h.cancel).await.unwrap(),
                &h.role,
                h.scope.clone(),
                run.funding().unwrap(),
            )
            .unwrap();
            drop(h.journal().reserve_first_tower_buy(original).unwrap());
            drop(run);
        } else {
            drop(h.journal().reserve_tower_sweep(h.original().await).unwrap());
        }
        let canonical = h.source.path().join("diamond_spending.sqlite3");
        let before = std::fs::read(&canonical).unwrap();
        let path = h.destination.path().join("alternate-ledger.sqlite3");
        std::fs::copy(&canonical, &path).unwrap();
        assert!(matches!(
            gate(&path, "fixture").begin(
                "dispatch",
                50,
                5000,
                NOW,
                crate::spending::Options::default(),
            ),
            Err(crate::spending::Error::Pending)
        ));
        assert_eq!(std::fs::read(canonical).unwrap(), before);
        assert!(h.lock_exists());
        assert!(h.finish().await.mutations.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn spending_path_arbitrary_basename_refuses_corrupt_tower_rows_and_orphan_schema() {
    use crate::transport::tower_sweep_tests::{row, Case, Harness, State};
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    drop(h.journal().reserve_tower_sweep(h.original().await).unwrap());
    let canonical = h.source.path().join("diamond_spending.sqlite3");
    let before = std::fs::read(&canonical).unwrap();
    for change in ["quote", "day", "terminal", "schema", "orphan"] {
        let path = h
            .destination
            .path()
            .join(format!("{change}-ledger.sqlite3"));
        std::fs::copy(&canonical, &path).unwrap();
        let db = Connection::open(&path).unwrap();
        match change {
            "quote" => {
                db.execute("UPDATE tower_sweeps SET quote_json='{}'", [])
                    .unwrap();
            }
            "day" => {
                db.execute("UPDATE tower_sweeps SET day=day+1", []).unwrap();
            }
            "terminal" => {
                db.execute("UPDATE tower_sweeps SET terminal_json='{}'", [])
                    .unwrap();
            }
            "schema" => {
                db.execute_batch("ALTER TABLE tower_sweeps ADD COLUMN foreign_field TEXT;")
                    .unwrap();
            }
            "orphan" => {
                db.execute_batch("DROP TABLE economic_actions;").unwrap();
            }
            _ => unreachable!(),
        }
        drop(db);
        assert!(
            matches!(
                gate(&path, "fixture").begin(
                    "dispatch",
                    50,
                    5000,
                    NOW,
                    crate::spending::Options::default(),
                ),
                Err(crate::spending::Error::Storage)
            ),
            "{change}"
        );
    }
    assert_eq!(std::fs::read(canonical).unwrap(), before);
    assert!(h.lock_exists());
    assert!(h.finish().await.mutations.is_empty());
}
