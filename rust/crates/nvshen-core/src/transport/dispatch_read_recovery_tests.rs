use super::*;

#[tokio::test]
async fn controller29_two_actor_recoveries_advance_the_head_even_when_both_history_appends_fail() {
    for broken_history in [false, true] {
        let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
        let receipts = receipt_states(&original);
        let mut other = summary(&original);
        other.id = "other-native-read".into();
        other.account = "other-account".into();
        other.has_password = true;
        let binding = other.primary_role.as_mut().unwrap();
        binding.rid = 888;
        binding.name = "OtherFixture".into();
        let role = crate::login::gateway::Role {
            rid: binding.rid,
            server_id: binding.server_id.clone(),
            name: binding.name.clone(),
            level: 30,
        };
        let profile: Value = serde_json::from_slice(
            &std::fs::read(original.source.path().join("unattended_settings.json")).unwrap(),
        )
        .unwrap();
        // The second prior failure is synthetic; both new observations use independent real TCP Actors.
        crate::care::runtime_store::recovery::seed_read_cases_fixture(
            &store,
            &[other.clone()],
            &profile,
            crate::dispatch_execute::tests::NOW,
            &revision(&original),
        );
        if broken_history {
            std::fs::create_dir(original.destination.path().join("run-history-v1.sqlite3"))
                .unwrap();
        }
        let mut first = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
        let mut second = Box::pin(fixture::recovery_reader_for(
            other.account.clone(),
            role,
            profile,
        ))
        .await;
        let before = Box::pin(second.before()).await.unwrap();
        drop(before);
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        first.execution = original.execution.clone();
        second.execution = original.execution.clone();
        let mut account = summary(&original);
        account.has_password = true;
        let (first, second, state) =
            Box::pin(first.read_recovery_pair(second, store.clone(), vec![account, other.clone()]))
                .await;
        assert_eq!(state.caretaker_recovered, 2);
        assert_eq!(state.concurrency, 1);
        assert!(!state.holds_sessions);
        assert!(state
            .rows
            .iter()
            .all(|row| row.status == crate::batch::Status::Completed));
        assert!(state
            .rows
            .iter()
            .all(|row| row.history_error.is_some() == broken_history));
        assert!(state
            .rows
            .iter()
            .all(|row| row.results[0].kind == Kind::Queried && row.results[0].done == 0));
        assert!(first.writes().is_empty() && second.writes().is_empty());
        assert_eq!(receipt_states(&original), receipts);
        let current = store.snapshot().unwrap();
        assert_eq!(row(&current, &original)["maintenance_state"], "done");
        assert_eq!(row(&current, &original)["spent"], 90);
        let binding = other.primary_role.as_ref().unwrap();
        let identity = crate::spending::identity(
            &other.account,
            other.channel.id(),
            binding.rid,
            &binding.server_id,
        )
        .unwrap();
        assert_eq!(
            current.ledger.value()["roles"][identity]["maintenance_state"],
            "done"
        );
        assert!(current.pending_id.is_none());
        first.close().await;
        second.close().await;
        original.close().await;
    }
}

#[tokio::test]
async fn controller29_native_read_recovery_records_truth_before_display_history_and_disconnects() {
    for broken_history in [false, true] {
        let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
        let receipts = receipt_states(&original);
        if broken_history {
            std::fs::create_dir(original.destination.path().join("run-history-v1.sqlite3"))
                .unwrap();
        }
        let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
        fresh.execution = original.execution.clone();
        let mut account = summary(&original);
        account.has_password = true;
        let (fresh, state) =
            Box::pin(fresh.read_recovery_batch(store.clone(), account, false)).await;
        assert_eq!(state.mode, Some(crate::batch::Mode::ReadRecovery));
        assert_eq!(state.caretaker_recovered, 1);
        assert!(!state.caretaker_settled && state.caretaker_error.is_none());
        assert_eq!(state.rows[0].status, crate::batch::Status::Completed);
        assert_eq!(state.rows[0].results.len(), 1);
        assert_eq!(state.rows[0].results[0].kind, Kind::Queried);
        assert_eq!(state.rows[0].results[0].done, 0);
        assert!(state.rows[0].remaining.is_empty());
        assert_eq!(state.rows[0].history_error.is_some(), broken_history);
        assert_eq!(state.rows[0].history_id.is_some(), !broken_history);
        assert!(!state.holds_sessions && !state.rows[0].connected);
        assert!(fresh.writes().is_empty());
        assert_eq!(receipt_states(&original), receipts);
        let current = store.snapshot().unwrap();
        assert_eq!(row(&current, &original)["maintenance_state"], "done");
        assert_eq!(row(&current, &original)["spent"], 90);
        assert_eq!(row(&current, &original)["spend_day"], day());
        assert!(current.pending_id.is_none());
        if !broken_history {
            let history = crate::history::Store::new(
                &original.destination.path().join("run-history-v1.sqlite3"),
            )
            .list(&crate::history::Query {
                limit: 10,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(history.rows.len(), 1);
            assert_eq!(history.rows[0].results[0].kind, Kind::Queried);
            assert_eq!(history.rows[0].results[0].done, 0);
        }
        fresh.close().await;
        original.close().await;
    }
}

#[tokio::test]
async fn controller29_durable_native_read_survives_terminal_disconnect_panic_without_replay() {
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let receipts = receipt_states(&original);
    let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
    fresh.execution = original.execution.clone();
    let mut account = summary(&original);
    account.has_password = true;
    let attempts = crate::batch::Controller::panic_next_disconnect_fixture();
    let (fresh, state) = Box::pin(fresh.read_recovery_batch(store.clone(), account, false)).await;
    assert_eq!(state.caretaker_recovered, 1);
    assert!(state.caretaker_error.is_none() && state.cleanup_error.is_none());
    assert!(!state.active && !state.holds_sessions && !state.rows[0].connected);
    assert_eq!(state.rows[0].status, crate::batch::Status::Completed);
    assert_eq!(state.rows[0].results.len(), 1);
    assert_eq!(state.rows[0].results[0].kind, Kind::Queried);
    assert_eq!(state.rows[0].results[0].done, 0);
    assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert!(fresh.writes().is_empty());
    assert_eq!(receipt_states(&original), receipts);
    let current = store.snapshot().unwrap();
    assert_eq!(row(&current, &original)["maintenance_state"], "done");
    assert_eq!(row(&current, &original)["spent"], 90);
    assert!(current.pending_id.is_none());
    let history =
        crate::history::Store::new(&original.destination.path().join("run-history-v1.sqlite3"))
            .list(&crate::history::Query {
                limit: 10,
                ..Default::default()
            })
            .unwrap();
    assert_eq!(history.rows.len(), 1);
    assert_eq!(
        state.rows[0].history_id.as_deref(),
        Some(history.rows[0].id.as_str())
    );
    assert_eq!(history.rows[0].results[0].kind, Kind::Queried);
    assert_eq!(history.rows[0].results[0].done, 0);
    fresh.close().await;
    original.close().await;
}

#[tokio::test]
async fn controller29_stop_and_shutdown_during_actual_commit_wait_persist_disabled_after_cleanup() {
    for shutdown in [false, true] {
        let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
        let receipts = receipt_states(&original);
        let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
        fresh.execution = original.execution.clone();
        let path = original.destination.path().join("caretaker-events.sqlite3");
        let thread = Arc::new(std::sync::Mutex::new(None));
        let worker = thread.clone();
        let waited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = waited.clone();
        crate::batch::Controller::on_next_read_recovery_fixture(Box::new(move |controller, id| {
            crate::care::runtime_store::recovery::set_commit_hook(Box::new(move || {
                let (ready_tx, ready_rx) = std::sync::mpsc::channel();
                let (busy_tx, busy_rx) = std::sync::mpsc::channel();
                let spawned = std::thread::spawn(move || {
                    let mut db = rusqlite::Connection::open(path).unwrap();
                    let tx = db.transaction().unwrap();
                    let _: i64 = tx
                        .query_row("SELECT COUNT(*) FROM caretaker_events", [], |row| {
                            row.get(0)
                        })
                        .unwrap();
                    ready_tx.send(()).unwrap();
                    busy_rx
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                    observed.store(true, std::sync::atomic::Ordering::SeqCst);
                    if shutdown {
                        controller.begin_shutdown();
                    } else {
                        controller.stop(&id).unwrap();
                    }
                    tx.commit().unwrap();
                });
                ready_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe::observe_next_existing_open(busy_tx).unwrap();
                *worker.lock().unwrap() = Some(spawned);
            }));
        }));
        let mut account = summary(&original);
        account.has_password = true;
        let (fresh, state) =
            Box::pin(fresh.read_recovery_batch(store.clone(), account, false)).await;
        thread.lock().unwrap().take().unwrap().join().unwrap();
        assert!(waited.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(state.rows[0].status, crate::batch::Status::Cancelled);
        assert!(!state.holds_sessions && !state.active);
        assert!(
            state.caretaker_error.is_none(),
            "{:?}",
            state.caretaker_error
        );
        assert_eq!(state.caretaker_recovered, 0);
        let current = store.snapshot().unwrap();
        assert_eq!(current.ledger.value()["enabled"], false);
        assert_eq!(
            row(&current, &original)["maintenance_read_check_required"],
            true
        );
        assert_eq!(row(&current, &original)["spent"], 90);
        assert!(fresh.writes().is_empty());
        assert_eq!(receipt_states(&original), receipts);
        fresh.close().await;
        original.close().await;
    }
}

#[tokio::test]
async fn controller29_license_refusal_keeps_original_read_case_without_native_query() {
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let before = saved_bytes(&original);
    let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
    fresh.execution = original.execution.clone();
    let commands = fresh.commands.lock().unwrap().clone();
    let mut account = summary(&original);
    account.has_password = true;
    let (fresh, state) = Box::pin(fresh.read_recovery_batch(store.clone(), account, true)).await;
    assert_eq!(state.rows[0].status, crate::batch::Status::Failed);
    assert_eq!(state.caretaker_recovered, 0);
    assert!(!state.holds_sessions);
    assert_eq!(*fresh.commands.lock().unwrap(), commands);
    assert_eq!(saved_bytes(&original), before);
    fresh.close().await;
    original.close().await;
}

#[tokio::test]
async fn controller29_original_result_advances_exact_head_without_reviving_stale_or_foreign_tokens()
{
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let mut other = summary(&original);
    other.id = "other-read-case".into();
    other.account = "other-account".into();
    let binding = other.primary_role.as_mut().unwrap();
    binding.rid = 888;
    binding.name = "OtherFixture".into();
    let role = crate::login::gateway::Role {
        rid: binding.rid,
        server_id: binding.server_id.clone(),
        name: binding.name.clone(),
        level: 80,
    };
    let profile: Value = serde_json::from_slice(
        &std::fs::read(original.source.path().join("unattended_settings.json")).unwrap(),
    )
    .unwrap();
    crate::care::runtime_store::recovery::seed_read_cases_fixture(
        &store,
        &[other],
        &profile,
        crate::dispatch_execute::tests::NOW + 900,
        &revision(&original),
    );
    let next = original
        .execution
        .preflight_dispatch_read("other-account", "gjx", &role, Entry::Maintenance)
        .unwrap()
        .bind_read_check(
            store
                .maintenance_read_check("other-account", "gjx", &role)
                .unwrap(),
        )
        .unwrap();
    let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
    fresh.execution = original.execution.clone();
    let prepared = recovery_prepared(&fresh, &store);
    let check = prepared.read_check().unwrap().clone();
    let foreign = store
        .maintenance_read_check("account", "gjx", prepared.role())
        .unwrap();
    let (fresh, result) =
        Box::pin(fresh.recover(original.execution.clone(), prepared.clone())).await;
    let result = result.unwrap();
    check.require_result(&result).unwrap();
    assert!(foreign.require_result(&result).is_err());
    assert!(prepared.recheck().is_err());
    assert!(next.recheck().is_err());
    let renewed = next.renew_read_check(result.revision()).unwrap();
    renewed.recheck().unwrap();
    assert!(renewed.start_caretaker().is_err());
    assert!(
        next.recheck().is_err(),
        "renewal must not revive the old token"
    );
    let current = store.snapshot().unwrap();
    let stopped = store
        .set_enabled(current.revision.as_deref(), false)
        .unwrap();
    store
        .set_enabled(stopped.revision.as_deref(), true)
        .unwrap();
    assert!(next.renew_read_check(result.revision()).is_err());
    assert!(renewed.recheck().is_err());
    assert!(writes(&fresh).is_empty());
    fresh.close().await;
    original.close().await;
}

async fn failed(fault: ResourceFault) -> (Input, Store) {
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        fault,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
    ))
    .await;
    let (store, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(run.facts.monitor_failed() || run.facts.unresolved());
    execution.record(report(&mut run)).unwrap();
    let state = execution.settle(&reservation).unwrap();
    assert_eq!(row(&state, &input)["maintenance_state"], "blocked");
    input.session.close().await;
    (input, store)
}
async fn reader(fault: ResourceFault) -> Input {
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        fault,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
    ))
    .await;
    // Prime the fixture's first complete read; recovery must take an independent newer snapshot.
    let before = Box::pin(input.before()).await.unwrap();
    drop(before);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    input
}
fn recovery_prepared(input: &Input, store: &Store) -> PreparedRead {
    let role = input.authority.admission.role();
    input
        .execution
        .preflight_dispatch_read("account", "gjx", role, Entry::Maintenance)
        .unwrap()
        .bind_read_check(
            store
                .maintenance_read_check("account", "gjx", role)
                .unwrap(),
        )
        .unwrap()
}
fn advance_other_role(input: &Input, store: &Store) {
    let mut other = summary(input);
    other.id = "other-batch".into();
    other.account = "other-account".into();
    other.primary_role.as_mut().unwrap().rid = 888;
    let role = crate::login::gateway::Role {
        rid: 888,
        server_id: "ns_300".into(),
        name: other.primary_role.as_ref().unwrap().name.clone(),
        level: 80,
    };
    let profile: Value = serde_json::from_slice(
        &std::fs::read(input.source.path().join("unattended_settings.json")).unwrap(),
    )
    .unwrap();
    let state = store.snapshot().unwrap();
    let plan = state
        .plan(
            &[summary(input), other],
            &profile,
            crate::dispatch_execute::tests::NOW + 900,
        )
        .unwrap()
        .unwrap();
    let reserved = store.reserve(state.revision.as_deref(), &plan).unwrap();
    let execution = store
        .bind_maintenance(&reserved, &plan, &revision(input))
        .unwrap();
    let other = execution.select("other-account", "gjx", &role).unwrap();
    execution.record(other.not_started().unwrap()).unwrap();
    execution.settle(&reserved).unwrap();
}

#[tokio::test]
async fn recovery28_new_session_recovers_old_confirmed_read_case_after_another_batch_and_reopen() {
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let receipts = receipt_states(&original);
    assert!(receipts.iter().all(|(state, _)| state == "confirmed"));
    let legacy = tempfile::tempdir().unwrap();
    let legacy_path = legacy.path().join("caretaker.protected");
    std::fs::write(
        &legacy_path,
        crate::credentials::protect(
            &serde_json::to_vec(
                &crate::care::runtime_store::recovery::original_document_fixture(&store),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        Store::new(legacy_path).unwrap().snapshot().is_err(),
        "even a complete original-file recovery case has no tracked event provenance"
    );
    advance_other_role(&original, &store);
    let store = Store::new(original.destination.path().join("caretaker.protected")).unwrap();
    let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
    fresh.execution = original.execution.clone();
    let prepared = recovery_prepared(&fresh, &store);
    assert!(prepared.start_caretaker().is_err());
    let start = fresh.commands.lock().unwrap().len();
    let (fresh, result) = Box::pin(fresh.recover(original.execution.clone(), prepared)).await;
    result.unwrap();
    let queries = fresh.commands.lock().unwrap()[start..].to_vec();
    // Service preparation may reuse the native clock; the monitor always requests its own clocks.
    assert!(
        queries == [1199, 10300, 23800, 13017, 1199]
            || queries == [1199, 1199, 10300, 23800, 13017, 1199],
        "{queries:?}"
    );
    assert!(writes(&fresh).is_empty());
    assert_eq!(receipt_states(&original), receipts);
    let final_state = store.snapshot().unwrap();
    assert_eq!(row(&final_state, &original)["spent"], 90);
    assert_eq!(row(&final_state, &original)["spend_day"], day());
    assert_eq!(row(&final_state, &original)["maintenance_state"], "done");
    assert!(row(&final_state, &original)["maintenance_read_check_required"].is_null());
    assert_eq!(
        row(&final_state, &original)["maintenance_snapshot"]["energy"],
        701
    );
    assert_eq!(
        row(&final_state, &original)["maintenance_evidence"]["disposition"],
        "read_check_required"
    );
    assert!(row(&final_state, &original)["maintenance_read_check"]["originalBatch"].is_string());
    assert!(store
        .maintenance_read_check("account", "gjx", fresh.authority.admission.role())
        .is_err());
    let reopened = Store::new(original.destination.path().join("caretaker.protected")).unwrap();
    assert_eq!(
        reopened.snapshot().unwrap().ledger.value(),
        final_state.ledger.value()
    );
    for fault in [
        "null", "energy", "time", "command", "role", "queries", "pool", "disabled",
    ] {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "caretaker.protected",
            "caretaker-events.sqlite3",
            "caretaker-journal.protected",
        ] {
            std::fs::copy(
                original.destination.path().join(name),
                folder.path().join(name),
            )
            .unwrap();
        }
        let corrupt = Store::new(folder.path().join("caretaker.protected")).unwrap();
        crate::care::runtime_store::recovery::rewrite_event_fixture(&corrupt, fault);
        let corrupted = std::fs::read(folder.path().join("caretaker-events.sqlite3")).unwrap();
        assert!(corrupt.snapshot().is_err(), "{fault}");
        assert_eq!(
            std::fs::read(folder.path().join("caretaker-events.sqlite3")).unwrap(),
            corrupted
        );
    }
    assert_eq!(receipt_states(&original), receipts);
    fresh.close().await;
    original.close().await;
}

#[tokio::test]
async fn recovery28_unknown_write_and_legacy_marker_never_admit_read_recovery() {
    let (original, store) = Box::pin(failed(ResourceFault::SecondWriteWrongEnergy)).await;
    let before = saved_bytes(&original);
    assert!(store
        .maintenance_read_check("account", "gjx", original.authority.admission.role())
        .is_err());
    assert_eq!(saved_bytes(&original), before);
    assert!(receipt_states(&original)
        .iter()
        .any(|(state, _)| state == "attempted"));
    let folder = tempfile::tempdir().unwrap();
    let role = original.authority.admission.role();
    let identity = identity(&original);
    let path = folder.path().join("caretaker.protected");
    std::fs::write(&path,crate::credentials::protect(&serde_json::to_vec(&json!({
        "schema":1,"pending":null,"state":{"schema":1,"enabled":true,"roles":{
            (identity):{"maintenance_state":"blocked","maintenance_read_check_required":true}
        }}
    })).unwrap()).unwrap()).unwrap();
    assert!(Store::new(path)
        .unwrap()
        .maintenance_read_check("account", "gjx", role)
        .is_err());
    original.close().await;
}

#[tokio::test]
async fn recovery28_wrong_role_foreign_receipt_directory_and_stopped_revision_refuse_without_wire()
{
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
    let role = fresh.authority.admission.role();
    let mut wrong = role.clone();
    wrong.name.push_str("-foreign");
    assert!(store
        .maintenance_read_check("account", "gjx", &wrong)
        .is_err());
    assert!(store.maintenance_read_check("other", "gjx", role).is_err());
    let foreign = fresh
        .execution
        .preflight_dispatch_read("account", "gjx", role, Entry::Maintenance)
        .unwrap();
    assert!(foreign
        .bind_read_check(
            store
                .maintenance_read_check("account", "gjx", role)
                .unwrap()
        )
        .is_err());
    let selected = original
        .execution
        .preflight_dispatch_read("account", "gjx", role, Entry::Maintenance)
        .unwrap()
        .bind_read_check(
            store
                .maintenance_read_check("account", "gjx", role)
                .unwrap(),
        )
        .unwrap();
    let state = store.snapshot().unwrap();
    let stopped = store.set_enabled(state.revision.as_deref(), false).unwrap();
    assert!(selected.recheck().is_err());
    store
        .set_enabled(stopped.revision.as_deref(), true)
        .unwrap();
    assert!(selected.recheck().is_err());
    assert!(writes(&fresh).is_empty());
    fresh.close().await;
    original.close().await;
}

#[tokio::test]
async fn recovery28_bad_or_missing_native_read_keeps_case_original_spend_and_receipts() {
    for fault in [
        ResourceFault::MonitorBadPool,
        ResourceFault::MonitorLostPool,
        ResourceFault::MonitorWrongRole,
    ] {
        let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
        let before = saved_bytes(&original);
        let receipts = receipt_states(&original);
        let mut fresh = Box::pin(reader(fault)).await;
        fresh.execution = original.execution.clone();
        let prepared = recovery_prepared(&fresh, &store);
        let (fresh, result) = Box::pin(fresh.recover(original.execution.clone(), prepared)).await;
        assert!(result.is_err());
        assert!(writes(&fresh).is_empty());
        assert_eq!(saved_bytes(&original), before);
        assert_eq!(receipt_states(&original), receipts);
        assert_eq!(
            row(&store.snapshot().unwrap(), &original)["maintenance_read_check_required"],
            true
        );
        fresh.close().await;
        original.close().await;
    }
}

#[tokio::test]
async fn recovery28_original_receipt_loss_or_drift_refuses_without_changing_caretaker_or_wire() {
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let check = store
        .maintenance_read_check("account", "gjx", original.authority.admission.role())
        .unwrap();
    let before = saved_bytes(&original);
    let commands = original.commands.lock().unwrap().clone();
    let path = original.destination.path().join("free-rewards-v1.sqlite3");
    let held = original
        .destination
        .path()
        .join("retained-receipts.sqlite3");
    std::fs::rename(&path, &held).unwrap();
    assert!(check.recheck().is_err());
    assert!(
        !path.exists(),
        "recovery must not recreate missing receipts"
    );
    std::fs::rename(&held, &path).unwrap();
    check.recheck().unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE dispatch_claim_receipts_v1 SET after_json='{}' WHERE rowid=1",
        [],
    )
    .unwrap();
    drop(db);
    assert!(check.recheck().is_err());
    assert_eq!(saved_bytes(&original), before);
    assert_eq!(*original.commands.lock().unwrap(), commands);
    original.close().await;
}

#[tokio::test]
async fn recovery28_cancel_during_real_sql_reader_wait_keeps_original_read_case_and_receipts() {
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let before = saved_bytes(&original);
    let receipts = receipt_states(&original);
    let mut fresh = Box::pin(reader(ResourceFault::MonitorSnapshot)).await;
    fresh.execution = original.execution.clone();
    let prepared = recovery_prepared(&fresh, &store);
    let clock = fresh
        .session
        .observe_clock(&fresh.authority.cancel)
        .await
        .unwrap();
    let scope = RunScope::from_native(
        &fresh.session,
        prepared.role(),
        clock.server_time(&fresh.session).unwrap(),
        &clock,
    )
    .unwrap();
    let admission =
        fresh
            .authority
            .admission
            .bind_recovery_fixture(&prepared, &fresh.session, &scope, &clock);
    let saved = admission.selected_plan(None).unwrap();
    let admission = admission.hold_legacy(&saved).unwrap();
    let check = admission.read_check().unwrap().clone();
    assert!(Box::pin(fresh.session.capture_dispatch_before(
        admission.clone(),
        fresh.rules.clone(),
        &fresh.authority.cancel
    ))
    .await
    .is_err());
    let monitor = Box::pin(fresh.session.read_dispatch_monitor(
        admission,
        fresh.rules.clone(),
        &fresh.authority.cancel,
    ))
    .await
    .unwrap();
    let path = original.destination.path().join("caretaker-events.sqlite3");
    let cancel = fresh.authority.cancel.clone();
    let waited = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = waited.clone();
    let thread = Arc::new(std::sync::Mutex::new(None));
    let worker = thread.clone();
    crate::care::runtime_store::recovery::set_commit_hook(Box::new(move || {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (busy_tx, busy_rx) = std::sync::mpsc::channel();
        let spawned = std::thread::spawn(move || {
            let mut db = rusqlite::Connection::open(path).unwrap();
            let tx = db.transaction().unwrap();
            let _: i64 = tx
                .query_row("SELECT COUNT(*) FROM caretaker_events", [], |row| {
                    row.get(0)
                })
                .unwrap();
            ready_tx.send(()).unwrap();
            busy_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            observed.store(true, std::sync::atomic::Ordering::SeqCst);
            cancel.cancel();
            tx.commit().unwrap();
        });
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe::observe_next_existing_open(busy_tx).unwrap();
        *worker.lock().unwrap() = Some(spawned);
    }));
    assert!(check.apply_monitor(&monitor, &fresh.session).is_err());
    thread.lock().unwrap().take().unwrap().join().unwrap();
    assert!(waited.load(std::sync::atomic::Ordering::SeqCst));
    assert!(writes(&fresh).is_empty());
    assert_eq!(saved_bytes(&original), before);
    assert_eq!(receipt_states(&original), receipts);
    assert_eq!(
        row(&store.snapshot().unwrap(), &original)["maintenance_read_check_required"],
        true
    );
    fresh.close().await;
    original.close().await;
}

#[path = "accounts30_recovery_tests.rs"]
mod accounts30;
