use super::*;
#[path = "dispatch_read_recovery_tests.rs"]
mod recovery;

fn saved_bytes(input: &Input) -> Vec<Vec<u8>> {
    [
        "caretaker.protected",
        "caretaker-events.sqlite3",
        "caretaker-journal.protected",
    ]
    .iter()
    .map(|name| std::fs::read(input.destination.path().join(name)).unwrap())
    .collect()
}
fn row<'a>(state: &'a crate::care::runtime_store::Snapshot, input: &Input) -> &'a Value {
    &state.ledger.value()["roles"][identity(input)]
}
fn report(
    run: &mut crate::login::service::DispatchRun,
) -> crate::care::runtime_store::execution::results::RoleResult {
    run.caretaker_result
        .take()
        .expect("the service must return its original role result")
        .unwrap()
}

#[tokio::test]
async fn result26_actual_paid_maintenance_settles_once_and_reopens_without_display_input() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let (_store, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(run.facts.completed(), "{}", json!(run.summary));
    run.summary.kind = Kind::Failed;
    run.summary.evidence.clear();
    run.summary.done = 0;
    run.summary.detail = "display only".into();
    execution.record(report(&mut run)).unwrap();
    let finished = execution.settle(&reservation).unwrap();
    assert_eq!(finished.pending_id, None);
    assert_eq!(row(&finished, &input)["spent"], 120);
    assert_eq!(row(&finished, &input)["maintenance_state"], "done");
    assert_eq!(
        row(&finished, &input)["maintenance_evidence"]["diamondsConfirmed"],
        30
    );
    assert_eq!(writes(&input), vec![23804; 4]);
    let persisted = saved_bytes(&input);
    assert!(execution.settle(&reservation).is_err());
    assert!(run
        .facts
        .saved()
        .unwrap()
        .caretaker_owner()
        .unwrap()
        .report_dispatch(&run.facts)
        .is_err());
    assert_eq!(saved_bytes(&input), persisted);
    let reopened = Store::new(input.destination.path().join("caretaker.protected"))
        .unwrap()
        .snapshot()
        .unwrap();
    assert_eq!(reopened.ledger.value(), finished.ledger.value());
    assert_eq!(saved_bytes(&input), persisted);
    input.close().await;
}

fn batch_plan(input: &Input, spent: u64) -> (Store, crate::care::planner::Plan, Summary) {
    let mut account = summary(input);
    account.has_password = true;
    let ledger = json!({"schema":1,"enabled":true,"roles":{(identity(input)):{"spent":spent,"spend_day":day()}}});
    let settings: Value = serde_json::from_slice(
        &std::fs::read(input.source.path().join("unattended_settings.json")).unwrap(),
    )
    .unwrap();
    let plan = Ledger::from_value(ledger.clone())
        .unwrap()
        .plan(
            &[account.clone()],
            &settings,
            crate::dispatch_execute::tests::NOW,
        )
        .unwrap()
        .unwrap();
    let path = input.destination.path().join("caretaker.protected");
    std::fs::write(
        &path,
        crate::credentials::protect(
            &serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    (Store::new(path).unwrap(), plan, account)
}

fn maintenance_history_matches(folder: &std::path::Path, row: &crate::batch::Row) -> crate::history::Record {
    let history = crate::history::Store::new(&folder.join("run-history-v1.sqlite3"));
    let record = history.get(row.history_id.as_deref().unwrap()).unwrap().unwrap();
    assert!(record.caretaker_maintenance);
    assert_eq!(record.role.rid, row.role.rid);
    assert_eq!(record.role.server_id, row.role.server_id);
    assert_eq!(record.role.name, row.role.name);
    assert_eq!(json!(record.steps), json!(row.steps));
    assert!(row.steps.iter().all(|step| step.task == "dispatch"));
    record
}

#[tokio::test]
async fn result26_batch_original_service_paid_loop_settles_and_saves_history_after_policy_checks() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let (store, plan, account) = batch_plan(&input, 90);
    let (input, state) =
        Box::pin(input.maintenance_batch(store.clone(), &plan, account, false)).await;
    assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
    assert_eq!(
        state.rows[0].status,
        crate::batch::Status::Completed,
        "{}",
        state.rows[0].detail
    );
    assert!(state.rows[0].history_id.is_some());
    assert!(state.rows[0].history_error.is_none());
    assert!(!state.holds_sessions);
    let finished = store.snapshot().unwrap();
    assert_eq!(input.row(&finished)["spent"], 120);
    assert_eq!(input.row(&finished)["maintenance_state"], "done");
    assert_eq!(input.writes(), vec![23804; 4]);
    assert!(input.receipts().iter().all(|state| state == "confirmed"));
    let record = maintenance_history_matches(input.destination.path(), &state.rows[0]);
    assert_eq!(record.steps.iter().filter(|step| step.detail.contains("消耗 30 钻石")).count(), 1);
    assert!(record.steps.iter().any(|step| step.detail == "托管派遣末态已核对"));
    input.close().await;
}

#[tokio::test]
async fn result26_batch_original_service_later_unknown_and_monitor_read_failure_remain_distinct() {
    for fault in [
        ResourceFault::SecondWriteWrongEnergy,
        ResourceFault::AssignmentsMonitorLostPool,
    ] {
        let input = Box::pin(fixture::input_scenario_with_settings(
            Entry::Maintenance,
            Fault::None,
            ActionKind::Assignment,
            fault,
            Some(json!({"max_orders":2,"claim_first":false})),
            Some(settings(120, false)),
        ))
        .await;
        let (store, plan, account) = batch_plan(&input, 90);
        let (input, state) =
            Box::pin(input.maintenance_batch(store.clone(), &plan, account, false)).await;
        assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
        assert_eq!(state.rows[0].status, crate::batch::Status::Failed);
        let finished = store.snapshot().unwrap();
        assert_eq!(input.row(&finished)["maintenance_state"], "blocked");
        assert_eq!(input.row(&finished)["spent"], 90);
        assert_eq!(
            input.row(&finished)["maintenance_read_check_required"] == true,
            fault == ResourceFault::AssignmentsMonitorLostPool
        );
        assert_eq!(input.writes(), vec![23802, 23802]);
        let record = maintenance_history_matches(input.destination.path(), &state.rows[0]);
        let phase = record.steps.last().unwrap().phase;
        use crate::login::service::ManualDailyPhase;
        if fault == ResourceFault::SecondWriteWrongEnergy {
            assert!(input.receipts().iter().any(|state| state == "attempted"));
            assert_eq!(phase, ManualDailyPhase::Pending);
            assert!(record.verification.iter().any(|row| row.write_result_unknown));
        } else {
            assert!(input.receipts().iter().all(|state| state == "confirmed"));
            assert_eq!(phase, ManualDailyPhase::Failed);
            assert!(record.steps.iter().any(|step| step.detail == "开始只读核对托管派遣末态"));
            assert!(record.verification.is_empty());
        }
        input.close().await;
    }
}

#[tokio::test]
async fn result26_batch_rejected_result_preserves_confirmed_and_unknown_history() {
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::SecondWriteWrongEnergy,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
    ))
    .await;
    let (store, plan, account) = batch_plan(&input, 90);
    crate::batch::Controller::reject_next_maintenance_result_fixture();
    let (input, state) =
        Box::pin(input.maintenance_batch(store.clone(), &plan, account, false)).await;
    assert!(!state.caretaker_settled);
    assert!(state.caretaker_error.is_some());
    assert!(!state.holds_sessions);
    assert!(store.snapshot().unwrap().pending_id.is_some());
    let row = &state.rows[0];
    assert_eq!(row.status, crate::batch::Status::Failed);
    assert!(row.detail.contains("fixture rejected the maintenance result"));
    let record = maintenance_history_matches(input.destination.path(), row);
    assert!(record.stop_reason.unwrap().contains("fixture rejected the maintenance result"));
    assert_eq!(record.results[0].done, 1);
    assert_eq!(row.results[0].done, 1);
    assert!(record.verification.iter().any(|row| row.write_result_unknown));
    assert_eq!(record.steps.last().unwrap().phase, crate::login::service::ManualDailyPhase::Pending);
    assert_eq!(input.receipts(), ["confirmed", "attempted"]);
    assert_eq!(input.writes(), vec![23802, 23802]);
    input.close().await;
}

#[tokio::test]
async fn result26_batch_license_refusal_never_starts_maintenance_or_uses_display_as_result() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let (store, plan, account) = batch_plan(&input, 90);
    let before = input.commands.lock().unwrap().clone();
    let (input, state) =
        Box::pin(input.maintenance_batch(store.clone(), &plan, account, true)).await;
    assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
    assert_eq!(state.rows[0].status, crate::batch::Status::Failed);
    assert_eq!(*input.commands.lock().unwrap(), before);
    let finished = store.snapshot().unwrap();
    assert_eq!(input.row(&finished)["spent"], 90);
    assert_eq!(input.row(&finished)["maintenance_reason"], "未开始业务任务");
    assert!(input.writes().is_empty());
    assert!(maintenance_history_matches(input.destination.path(), &state.rows[0]).steps.is_empty());
    assert!(!input
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
    input.close().await;
}

#[tokio::test]
async fn result26_later_unknown_keeps_confirmed_prefix_and_blocks_new_maintenance() {
    let mut profile = settings(120, false);
    profile["dispatch"]["max_orders"] = json!(3);
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::SecondWriteWrongEnergy,
        Some(json!({"max_orders":3,"claim_first":false})),
        Some(profile),
    ))
    .await;
    let (_, reservation, execution, plan) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(run.facts.unresolved());
    let receipts = receipt_states(&input);
    assert_eq!(
        receipts
            .iter()
            .map(|row| row.0.as_str())
            .collect::<Vec<_>>(),
        vec!["confirmed", "attempted"]
    );
    run.summary.kind = Kind::Completed;
    run.summary.evidence = vec![json!({"confirmed":true})];
    execution.record(report(&mut run)).unwrap();
    let finished = execution.settle(&reservation).unwrap();
    assert_eq!(row(&finished, &input)["spent"], 90);
    assert_eq!(row(&finished, &input)["maintenance_state"], "blocked");
    assert_eq!(
        row(&finished, &input)["maintenance_evidence"]["assignmentsConfirmed"],
        1
    );
    assert_eq!(
        row(&finished, &input)["maintenance_evidence"]["unresolved"],
        true
    );
    let accounts = [summary(&input)];
    assert!(finished
        .plan(
            &accounts,
            &plan.evidence()["settings"],
            crate::dispatch_execute::tests::NOW + 900
        )
        .unwrap()
        .is_none());
    assert_eq!(receipt_states(&input), receipts);
    assert_eq!(writes(&input), vec![23802, 23802]);
    input.close().await;
}

#[tokio::test]
async fn result26_read_failure_is_marked_for_read_only_recovery_without_repeating_known_writes() {
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::AssignmentsMonitorLostPool,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
    ))
    .await;
    let (_, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(!run.facts.unresolved());
    assert!(run.facts.monitor_failed());
    let receipts = receipt_states(&input);
    execution.record(report(&mut run)).unwrap();
    let finished = execution.settle(&reservation).unwrap();
    assert_eq!(row(&finished, &input)["maintenance_state"], "blocked");
    assert_eq!(
        row(&finished, &input)["maintenance_read_check_required"],
        true
    );
    assert_eq!(
        row(&finished, &input)["maintenance_evidence"]["disposition"],
        "read_check_required"
    );
    assert_eq!(row(&finished, &input)["spent"], 90);
    assert_eq!(writes(&input), vec![23802, 23802]);
    assert_eq!(receipt_states(&input), receipts);
    input.close().await;
}

#[tokio::test]
async fn result26_stop_after_known_result_still_settles_without_reenabling_scheduler() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let (store, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(
        run.facts.completed(),
        "known-result precondition: kind={:?}, detail={}, evidence={:?}",
        run.summary.kind,
        run.summary.detail,
        run.summary.evidence
    );
    let current = store.snapshot().unwrap();
    store
        .set_enabled(current.revision.as_deref(), false)
        .unwrap();
    execution.record(report(&mut run)).unwrap();
    let finished = execution.settle(&reservation).unwrap();
    assert_eq!(finished.pending_id, None);
    assert_eq!(finished.ledger.value()["enabled"], false);
    assert_eq!(row(&finished, &input)["spent"], 120);
    assert_eq!(writes(&input), vec![23804; 4]);
    input.close().await;
}

#[tokio::test]
async fn result26_missing_duplicate_foreign_and_not_started_roles_do_not_clear_original_pending() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let mut other = summary(&input);
    other.id = "second".into();
    other.account = "other".into();
    other.primary_role.as_mut().unwrap().rid = 88;
    let role = crate::login::gateway::Role {
        rid: 88,
        server_id: "ns_300".into(),
        name: other.primary_role.as_ref().unwrap().name.clone(),
        level: 80,
    };
    let ledger = json!({"schema":1,"enabled":true,"roles":{}});
    let (store, reservation, execution, _) =
        reserve_ledger(&input, ledger, &[summary(&input), other]);
    let first = execution
        .select("account", "gjx", input.authority.admission.role())
        .unwrap();
    execution.record(first.not_started().unwrap()).unwrap();
    assert!(first.not_started().is_err());
    assert!(first.start().is_err());
    let bytes = saved_bytes(&input);
    assert!(execution.settle(&reservation).is_err());
    assert_eq!(saved_bytes(&input), bytes);
    let foreign = Box::pin(refresh_input(settings(120, false))).await;
    let (_, foreign_reservation, foreign_execution, _) = reserve(&foreign, 0, &day());
    let foreign_role = foreign_execution
        .select("account", "gjx", foreign.authority.admission.role())
        .unwrap();
    assert!(execution
        .record(foreign_role.not_started().unwrap())
        .is_err());
    assert!(execution.settle(&foreign_reservation).is_err());
    assert_eq!(saved_bytes(&input), bytes);
    let second = execution.select("other", "gjx", &role).unwrap();
    execution.record(second.not_started().unwrap()).unwrap();
    let state = execution.settle(&reservation).unwrap();
    assert_eq!(state.pending_id, None);
    assert_eq!(row(&state, &input)["maintenance_state"], "done");
    assert!(store.snapshot().unwrap().pending_id.is_none());
    assert!(writes(&input).is_empty() && writes(&foreign).is_empty());
    input.close().await;
    foreign.close().await;
}

#[tokio::test]
async fn result26_started_token_cannot_masquerade_as_not_started_after_a_missing_result() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let (store, reservation, execution, _) = reserve(&input, 90, &day());
    let token = execution
        .select("account", "gjx", input.authority.admission.role())
        .unwrap();
    token.start().unwrap();
    assert!(token.not_started().is_err());
    let current = store.snapshot().unwrap();
    store
        .set_enabled(current.revision.as_deref(), false)
        .unwrap();
    let bytes = saved_bytes(&input);
    assert!(execution.settle(&reservation).is_err());
    assert_eq!(
        store.snapshot().unwrap().pending_id.as_deref(),
        Some(reservation.id())
    );
    assert_eq!(saved_bytes(&input), bytes);
    assert!(writes(&input).is_empty());
    input.close().await;
}

#[tokio::test]
async fn result26_stop_during_native_ack_retains_fences_after_original_role_settlement() {
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::StopCaretakerAfterWrite,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
    ))
    .await;
    let (_, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(!run.facts.completed());
    let receipts = receipt_states(&input);
    execution.record(report(&mut run)).unwrap();
    let state = execution.settle(&reservation).unwrap();
    assert_eq!(state.ledger.value()["enabled"], false);
    assert_eq!(row(&state, &input)["maintenance_state"], "blocked");
    assert_eq!(receipt_states(&input), receipts);
    assert_eq!(writes(&input), vec![23802]);
    input.close().await;
}

#[tokio::test]
async fn result26_failed_original_preflight_reads_settle_as_not_started_without_guessing_errors() {
    for fault in [Fault::NoFreshRole, Fault::SourceAtBag] {
        let input = Box::pin(fixture::input_scenario_with_settings(
            Entry::Maintenance,
            fault,
            ActionKind::Assignment,
            ResourceFault::None,
            Some(json!({"max_orders":2,"claim_first":false})),
            Some(settings(120, false)),
        ))
        .await;
        let (_, reservation, execution, plan) = reserve(&input, 90, &day());
        let selected = prepared(&input, &execution);
        let owner = selected.retained_plan().caretaker_owner().unwrap();
        let (input, mut run) =
            Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
        assert!(!run.facts.completed());
        assert!(!run.facts.phase_started());
        assert!(run.facts.rewards().is_empty());
        assert!(!run.facts.unresolved());
        assert!(owner.not_started().is_err());
        run.summary.kind = Kind::Completed;
        run.summary.detail = "display cannot authorize retry".into();
        execution.record(report(&mut run)).unwrap();
        let finished = execution.settle(&reservation).unwrap();
        assert_eq!(finished.pending_id, None);
        assert_eq!(row(&finished, &input)["maintenance_state"], "done");
        assert_eq!(
            row(&finished, &input)["maintenance_reason"],
            "未开始业务任务"
        );
        assert_eq!(row(&finished, &input)["spent"], 90);
        assert!(row(&finished, &input)["maintenance_success_at"].is_null());
        assert!(finished
            .plan(
                &[summary(&input)],
                &plan.evidence()["settings"],
                crate::dispatch_execute::tests::NOW + 3600,
            )
            .unwrap()
            .is_some());
        assert!(writes(&input).is_empty());
        assert!(!input
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
        input.close().await;
    }
}

#[tokio::test]
async fn result26_entered_business_phase_cannot_claim_not_started_even_when_no_write_was_observed()
{
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::ComposeLegacyAtIdle,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some({
            let mut profile = settings(120, false);
            profile["dispatch"]["enabled"] = json!(false);
            profile["dispatch"]["idle_enabled"] = json!(true);
            profile
        }),
    ))
    .await;
    let (_, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, mut run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(!run.facts.completed());
    assert!(run.facts.phase_started());
    assert!(!run.facts.rewards().is_empty());
    run.summary.kind = Kind::Skipped;
    run.summary.evidence.clear();
    execution.record(report(&mut run)).unwrap();
    let finished = execution.settle(&reservation).unwrap();
    assert_eq!(row(&finished, &input)["maintenance_state"], "blocked");
    assert_eq!(row(&finished, &input)["spent"], 90);
    assert_eq!(
        row(&finished, &input)["maintenance_evidence"]["phaseStarted"],
        true
    );
    assert!(writes(&input).is_empty());
    input.close().await;
}
