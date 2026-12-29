use super::*;
use crate::transport::tower_sweep_tests::{row, Case, Harness, State};

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_reserve_cancel_fences_every_domain_without_zero_spending() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let journal = h.journal();
    let mut permit = journal.reserve_tower_sweep(h.original().await).unwrap();
    for domain in [Domain::Donation, Domain::EquipmentDaily, Domain::TowerDaily] {
        assert_eq!(journal.check_admission(domain), Err(Error::Pending));
    }
    assert_eq!(h.sweep_states(), vec!["reserved"]);
    let gate = crate::spending::Gate::new(
        &h.source
            .path()
            .canonicalize()
            .unwrap()
            .join("diamond_spending.sqlite3"),
        "fixture",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    assert!(matches!(
        gate.begin(
            "tower",
            20,
            5000,
            crate::transport::tower_sweep_tests::NOW,
            crate::spending::Options::default(),
        ),
        Err(crate::spending::Error::Pending)
    ));
    let entries: u32 = h
        .db()
        .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(entries, 0);
    permit.cancel_unhanded().unwrap();
    assert_eq!(h.sweep_states(), vec!["not_sent"]);
    assert!(journal.check_admission(Domain::Donation).is_ok());
    drop(permit);
    assert!(!h.lock_exists());
    assert!(h.finish().await.mutations.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_insert_fault_keeps_original_actions_empty() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let original = h.original().await;
    let journal = h.journal();
    journal.database(|db| create(db)).unwrap();
    h.db()
        .execute_batch(
            "CREATE TRIGGER stop_sweep_insert BEFORE INSERT ON tower_sweeps
         BEGIN SELECT RAISE(ABORT,'sweep-reserve-fault'); END;",
        )
        .unwrap();
    assert!(journal.reserve_tower_sweep(original).is_err());
    assert!(h.sweep_states().is_empty());
    let actions: u32 = h
        .db()
        .query_row("SELECT COUNT(*) FROM economic_actions", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(actions, 0);
    assert!(h.finish().await.mutations.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_prepare_and_unsent_save_faults_retain_pending_and_lock() {
    for target in ["attempted", "not_sent"] {
        let h = Harness::new(Case::Success, Some(row()), State::default()).await;
        let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
        h.db()
            .execute_batch(&format!(
                "CREATE TRIGGER stop_sweep_update BEFORE UPDATE OF state ON tower_sweeps
             WHEN NEW.state='{target}' BEGIN SELECT RAISE(ABORT,'sweep-save-fault'); END;"
            ))
            .unwrap();
        if target == "attempted" {
            assert_eq!(permit.prepare_durable(), Err(Error::Storage));
        } else {
            assert_eq!(permit.cancel_unhanded(), Err(Error::Storage));
        }
        assert_eq!(h.sweep_states(), vec!["reserved"]);
        drop(permit);
        assert_eq!(
            h.journal().check_admission(Domain::Donation),
            Err(Error::Pending)
        );
        assert!(h.lock_exists());
        assert!(h.finish().await.mutations.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_terminal_fault_never_emits_committed_prefix_token() {
    for target in ["confirmed", "rejected"] {
        let case = if target == "confirmed" {
            Case::Success
        } else {
            Case::Reject
        };
        let h = Harness::new(case, Some(row()), State::default()).await;
        let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        let (after, clock) = h.post().await;
        let publication = permit
            .publication(&h.session, &clock, &h.cancel)
            .await
            .unwrap();
        h.db()
            .execute_batch(&format!(
                "CREATE TRIGGER stop_sweep_terminal BEFORE UPDATE OF state ON tower_sweeps
             WHEN NEW.state='{target}' BEGIN SELECT RAISE(ABORT,'terminal-fault'); END;"
            ))
            .unwrap();
        assert!(permit.finish(receipt, after, &publication).is_err());
        assert_eq!(h.sweep_states(), vec!["attempted"]);
        drop(publication);
        drop(permit);
        assert_eq!(
            h.journal().check_admission(Domain::EquipmentDaily),
            Err(Error::Pending)
        );
        assert!(h.lock_exists());
        assert_eq!(h.finish().await.mutations, vec![11324]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_reopen_unknown_changed_quote_and_foreign_schema_refuse() {
    for tamper in ["none", "day", "quote", "terminal", "schema"] {
        let h = Harness::new(Case::Success, Some(row()), State::default()).await;
        let permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
        drop(permit);
        let db = h.db();
        match tamper {
            "day" => {
                db.execute("UPDATE tower_sweeps SET day=day+1", []).unwrap();
            }
            "quote" => {
                db.execute("UPDATE tower_sweeps SET quote_json='{}'", [])
                    .unwrap();
            }
            "terminal" => {
                db.execute("UPDATE tower_sweeps SET terminal_json='{}'", [])
                    .unwrap();
            }
            "schema" => {
                db.execute_batch("ALTER TABLE tower_sweeps ADD COLUMN foreign_field TEXT;")
                    .unwrap();
            }
            _ => {}
        }
        let expected = if tamper == "none" {
            Error::Pending
        } else {
            Error::Storage
        };
        assert_eq!(h.journal().check_admission(Domain::Donation), Err(expected));
        drop(db);
        assert!(h.lock_exists());
        assert!(h.finish().await.mutations.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_foreign_pending_is_not_exempted_by_owned_run() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let original = h.original().await;
    let run = original.admission().clone();
    let mut permit = h.journal().reserve_tower_sweep(original).unwrap();
    h.db().execute(
        "INSERT INTO tower_sweeps SELECT ?,identity,day,quote_json,state,terminal_json,created,updated
         FROM tower_sweeps",
        [uuid::Uuid::new_v4().simple().to_string()],
    ).unwrap();
    assert!(run.recheck().is_err());
    assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
    assert_eq!(h.sweep_states(), vec!["reserved", "reserved"]);
    drop(permit);
    drop(run);
    assert!(h.lock_exists());
    assert!(h.finish().await.mutations.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_canonical_day_objective_value_blocks_same_step_again() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let original = h.original().await;
    let run = original.admission().clone();
    let old_before = original.before().clone();
    let mut permit = h.journal().reserve_tower_sweep(original).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let (after, clock) = h.post().await;
    let publication = permit
        .publication(&h.session, &clock, &h.cancel)
        .await
        .unwrap();
    assert!(matches!(
        permit.finish(receipt, after, &publication),
        Ok(TowerSweepOutcome::Swept(_))
    ));
    drop(publication);
    drop(permit);
    let repeated = TowerSweep::capture(
        &Codec::new(crate::PROTOCOL).unwrap(),
        &h.session,
        old_before,
        h.scope.clone(),
        run.clone(),
    )
    .unwrap();
    assert!(matches!(
        h.journal().reserve_tower_sweep(repeated),
        Err(Error::Confirmed)
    ));
    let quote_json: String = h
        .db()
        .query_row("SELECT quote_json FROM tower_sweeps", [], |row| row.get(0))
        .unwrap();
    let quote: StoredSweep = serde_json::from_str(&quote_json).unwrap();
    assert_eq!(quote.daily_before(), 0);
    drop(run);
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_storage_original_diamond_pending_blocks_free_reservation_before_wire() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let gate = crate::spending::Gate::new(
        &h.source
            .path()
            .canonicalize()
            .unwrap()
            .join("diamond_spending.sqlite3"),
        "fixture",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    let pending = gate
        .begin(
            "other",
            1,
            5000,
            crate::transport::tower_sweep_tests::NOW,
            crate::spending::Options {
                unlimited: true,
                allow_accounted_quickbattle: false,
                full_approval: false,
            },
        )
        .unwrap();
    let original = h.original().await;
    assert!(matches!(
        h.journal().reserve_tower_sweep(original),
        Err(Error::Pending)
    ));
    drop(pending);
    assert!(h.finish().await.mutations.is_empty());
}

#[cfg(windows)]
fn terminal_control(
    h: &Harness,
    control: &str,
) -> (
    terminal_testing::Registration,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let reached = calls.clone();
    let cancel = h.cancel.clone();
    let store = h.store.clone();
    let revision = h.revision.clone();
    let control = control.to_owned();
    let registration = terminal_testing::install(move || {
        reached.fetch_add(1, Ordering::SeqCst);
        match control.as_str() {
            "cancel" => cancel.cancel(),
            "settings" => {
                store.inject_external_change_for_test(revision.as_deref(),|document| {
                    document["care"]["spending"]["reserve"]=json!(1001);
                }).unwrap();
            }
            "age" => std::thread::sleep(Duration::from_millis(10_050)),
            _ => unreachable!(),
        }
    });
    (registration, calls)
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_terminal_validation_cancel_settings_and_real_age_roll_back_before_commit() {
    use std::sync::atomic::Ordering;
    for control in ["cancel", "settings", "age"] {
        let h = Harness::new(Case::Success, Some(row()), State::default()).await;
        let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        let (after, clock) = h.post().await;
        let publication = permit
            .publication(&h.session, &clock, &h.cancel)
            .await
            .unwrap();
        let (hook, calls) = terminal_control(&h, control);
        let started = std::time::Instant::now();
        let result = permit.finish(receipt, after, &publication);
        let elapsed = started.elapsed();
        drop(hook);
        assert!(result.is_err(), "{control}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        if control == "age" {
            assert!(elapsed >= Duration::from_millis(10_050));
            eprintln!(
                "[tower-terminal-validation-hold] free actual_ms={}",
                elapsed.as_millis()
            );
        }
        assert_eq!(h.sweep_states(), vec!["attempted"]);
        drop(publication);
        drop(permit);
        assert_eq!(
            h.journal().check_admission(Domain::TowerDaily),
            Err(Error::Pending)
        );
        assert!(h.lock_exists());
        assert_eq!(h.finish().await.mutations, vec![11324]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_paid_terminal_validation_cancel_settings_and_real_age_keep_original_link_pending() {
    use std::sync::atomic::Ordering;
    for control in ["cancel", "settings", "age"] {
        let h = Harness::new(
            Case::Success,
            Some(row()),
            State {
                count: 0,
                daily: 2,
                ..State::default()
            },
        )
        .await;
        let run = h.admission.tower_run("fixture", "gjx", &h.role).unwrap();
        let original = TowerFirstBuy::capture(
            &Codec::new(crate::PROTOCOL).unwrap(),
            &h.session,
            h.session.observe_tower(&h.cancel).await.unwrap(),
            &h.role,
            h.scope.clone(),
            run.funding().unwrap(),
        )
        .unwrap();
        let mut permit = h.journal().reserve_first_tower_buy(original).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        let (after, clock) = h.post().await;
        let publication = permit
            .publication(&h.session, &clock, &h.cancel)
            .await
            .unwrap();
        let (hook, calls) = terminal_control(&h, control);
        let started = std::time::Instant::now();
        let result = permit.finish_committed(receipt, after, &publication);
        let elapsed = started.elapsed();
        drop(hook);
        assert!(result.is_err(), "{control}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        if control == "age" {
            assert!(elapsed >= Duration::from_millis(10_050));
            eprintln!(
                "[tower-terminal-validation-hold] paid actual_ms={}",
                elapsed.as_millis()
            );
        }
        let state: (String, String, Option<i64>, i64) = h
            .db()
            .query_row(
                "SELECT a.state,e.state,e.spent,e.reserved FROM tower_first_buys a
             JOIN tower_funding_links l ON a.id=l.action_id JOIN entries e ON e.id=l.debit_id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(state, ("attempted".into(), "pending".into(), None, 20));
        drop(publication);
        drop(permit);
        drop(run);
        assert_eq!(
            h.journal().check_admission(Domain::TowerDaily),
            Err(Error::Pending)
        );
        assert!(h.lock_exists());
        assert_eq!(h.finish().await.mutations, vec![11321]);
    }
}
