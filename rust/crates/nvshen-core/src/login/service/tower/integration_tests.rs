#![cfg(windows)]

use super::*;
use crate::transport::tower_sweep_tests::{row, Case, Harness, State, Trace};

async fn through_service(
    h: &Harness,
    cancel_before: bool,
) -> (Result<ResultSummary, String>, bool) {
    let service =
        LoginService::with_lease_root(h.destination.path().join("service-leases")).unwrap();
    let operation = service.begin().unwrap();
    let selected = h.admission.select(&["tower".into()]).unwrap();
    if cancel_before {
        service.cancel();
    }
    let result = service
        .run_tower_task(
            &operation,
            TaskContext {
                session: &h.session,
                expected: &h.role,
                admission: &h.admission,
                selected: &selected,
                account: "fixture",
                channel: "gjx",
            },
        )
        .await;
    service.finish(&operation);
    let finished = service.operation.lock().unwrap().is_none();
    (result, finished)
}

fn no_mutation_store(h: &Harness) -> bool {
    !h.source.path().join("diamond_spending.sqlite3").exists()
        && !h.source.path().join("tower_receipts").exists()
        && !h.source.path().join("unattended.lock").exists()
}

fn assert_read_set_only(trace: Trace) {
    assert_eq!(trace.commands, vec![11320, 10400, 20030, 10300, 1199]);
    assert!(trace.mutations.is_empty());
}

#[tokio::test]
async fn tower_service_async_zero_returns_before_wire_and_mutation_admission() {
    let mut options = row();
    options["times"] = serde_json::json!(0);
    let h = Harness::new(Case::Success, Some(options), State::default()).await;
    let (result, finished) = through_service(&h, false).await;
    let no_store = no_mutation_store(&h);
    let trace = h.finish().await;
    assert!(finished && no_store);
    let summary = result.unwrap();
    assert_eq!(summary.kind, Kind::Skipped);
    assert_eq!(summary.done, 0);
    assert!(summary.evidence.is_empty());
    assert!(trace.commands.is_empty());
    assert!(trace.mutations.is_empty());
}

#[tokio::test]
async fn tower_service_async_dry_run_uses_original_native_role_scope_and_no_lease() {
    let mut options = row();
    options["dry_run"] = serde_json::json!(true);
    let h = Harness::new(Case::Success, Some(options), State::default()).await;
    let before = std::fs::read(h.source.path().join("task_params.json")).unwrap();
    let (result, finished) = through_service(&h, false).await;
    let no_store = no_mutation_store(&h);
    let after = std::fs::read(h.source.path().join("task_params.json")).unwrap();
    let trace = h.finish().await;
    assert!(finished && no_store);
    assert_eq!(before, after);
    let summary = result.unwrap();
    assert_eq!(summary.kind, Kind::Queried);
    assert_eq!(summary.done, 0);
    assert!(summary.detail.contains("通天塔"));
    assert_read_set_only(trace);
}

#[tokio::test]
async fn tower_service_async_cancelled_operation_never_queries_or_acquires_admission() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let (result, finished) = through_service(&h, true).await;
    let no_store = no_mutation_store(&h);
    let trace = h.finish().await;
    assert!(finished && no_store);
    assert!(result.is_err());
    assert!(trace.commands.is_empty());
    assert!(trace.mutations.is_empty());
}

#[tokio::test]
async fn tower_service_async_unknown_tail_retains_confirmed_prefix_and_failed_batch_kind() {
    let h = Harness::new(Case::SecondWrongDaily, Some(row()), State::default()).await;
    let (result, finished) = through_service(&h, false).await;
    let states = h.sweep_states();
    let locked = h.lock_exists();
    let trace = h.finish().await;
    assert!(finished);
    let summary = result.unwrap();
    assert_eq!(summary.kind, Kind::Failed);
    assert_eq!(summary.done, 1);
    assert_eq!(summary.remaining_rewards, 2);
    assert!(summary.detail.contains("通天塔"));
    assert_eq!(states, vec!["confirmed", "attempted"]);
    assert!(locked);
    assert_eq!(trace.mutations, vec![11324, 11324]);
    assert_eq!(
        summary
            .evidence
            .iter()
            .filter(|value| value["kind"] == "committed-tower-prefix")
            .count(),
        1,
    );
}
