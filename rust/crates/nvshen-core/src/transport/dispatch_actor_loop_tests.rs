use super::*;
use crate::dispatch_execute::ActionKind;
use fixture::{input_scenario_with_options, Input, ResourceFault};

fn options(maximum: u32, refreshes: u32) -> Value {
    json!({"max_orders":maximum,"claim_first":false,"auto_refresh":true,
        "refresh_max":refreshes,"stop_on_coin":false,"unlimited":true})
}
async fn run(input: &Input) -> LoopReport {
    Box::pin(input.session.run_dispatch_action_loop(
        input.authority.admission.clone(),
        input.rules.clone(),
        &input.authority.cancel,
    ))
    .await
    .unwrap()
}
fn rows(input: &Input) -> Vec<(String, Value, Value)> {
    let db = rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3"))
        .unwrap();
    let records = db
        .prepare(
            "SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1 ORDER BY rowid",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                serde_json::from_str(&row.get::<_, String>(1)?).unwrap(),
                serde_json::from_str(&row.get::<_, String>(2)?).unwrap(),
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    records
}
fn writes(input: &Input) -> usize {
    input
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|cmd| matches!(**cmd, 23802 | 23804))
        .count()
}

#[tokio::test]
async fn loop_manual_budget_is_consumed_without_recreating_initial_allowance() {
    let input = Box::pin(input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::MultiAssignment,
        Some(options(2, 0)),
    ))
    .await;
    let report = Box::pin(run(&input)).await;
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert_eq!(report.evidence()["assignments"], 2);
    assert_eq!(report.evidence()["remaining"]["assignments"], 0);
    assert_eq!(writes(&input), 2);
    let records = rows(&input);
    assert_eq!(records.len(), 2);
    for (index, (state, before, after)) in records.iter().enumerate() {
        assert_eq!(state, "confirmed");
        assert_eq!(before["native"]["remaining"]["assignments"], 2 - index);
        assert_eq!(before["selection"], records[0].1["selection"]);
        assert_eq!(after["kind"], "dispatch-original-action-completed-v1");
    }
    input.close().await;
}

#[tokio::test]
async fn loop_daily_repeated_snapshot_cannot_restore_the_original_deficit() {
    let input = Box::pin(input_scenario_with_options(
        Entry::Daily,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::MultiAssignment,
        Some(options(3, 8)),
    ))
    .await;
    let report = Box::pin(run(&input)).await;
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert_eq!(report.evidence()["assignments"], 1);
    assert_eq!(writes(&input), 1);
    let records = rows(&input);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].1["selection"]["plan"]["entry"], "Daily");
    assert_eq!(records[0].1["native"]["remaining"]["assignments"], 1);
    input.close().await;
}

#[tokio::test]
async fn loop_free_ticket_and_paid_refreshes_consume_one_shared_refresh_budget() {
    let input = Box::pin(input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshChain,
        Some(options(2, 4)),
    ))
    .await;
    let report = Box::pin(run(&input)).await;
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert_eq!(report.evidence()["refreshes"], 4);
    assert_eq!(report.evidence()["assignments"], 0);
    assert_eq!(report.evidence()["diamondsSpent"], 30);
    assert_eq!(report.evidence()["remaining"]["refreshes"], 0);
    assert_eq!(writes(&input), 4);
    let records = rows(&input);
    assert_eq!(records.len(), 4);
    let expected = [
        "FreeRefresh23804",
        "FreeRefresh23804",
        "TicketRefresh23804",
        "DiamondRefresh23804",
    ];
    for (index, (state, before, _)) in records.iter().enumerate() {
        assert_eq!(state, "confirmed");
        assert_eq!(before["action"]["kind"], expected[index]);
        assert_eq!(before["native"]["remaining"]["refreshes"], 4 - index);
        assert_eq!(before["selection"], records[0].1["selection"]);
    }
    let db =
        rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    let money: (i64, i64) = db
        .query_row(
            "SELECT COUNT(*),SUM(spent) FROM entries WHERE state='confirmed'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(money, (1, 30));
    input.close().await;
}

#[tokio::test]
async fn loop_new_eligible_order_after_refresh_is_assigned_without_another_invocation() {
    let input = Box::pin(input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshToAssignment,
        Some(options(2, 2)),
    ))
    .await;
    let report = Box::pin(run(&input)).await;
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert_eq!(report.evidence()["refreshes"], 1);
    assert_eq!(report.evidence()["assignments"], 1);
    assert_eq!(writes(&input), 2);
    let records = rows(&input);
    assert_eq!(records[0].1["action"]["kind"], "FreeRefresh23804");
    assert_eq!(records[1].1["action"]["kind"], "Assignment23802");
    assert_eq!(records[1].1["selection"], records[0].1["selection"]);
    input.close().await;
}

#[tokio::test]
async fn loop_second_unknown_write_preserves_first_success_and_stops_before_third_write() {
    let input = Box::pin(input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::SecondWriteWrongEnergy,
        Some(options(3, 2)),
    ))
    .await;
    let report = Box::pin(run(&input)).await;
    assert!(report.failure().is_some(), "{}", report.evidence());
    assert_eq!(report.evidence()["assignments"], 1);
    assert_eq!(writes(&input), 2);
    let records = rows(&input);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].0, "confirmed");
    assert_eq!(records[1].0, "attempted");
    assert!(records[1].2["costs"].is_null());
    input.close().await;
}

#[tokio::test]
async fn loop_maintenance_uses_saved_role_profile_instead_of_manual_maximum() {
    let input = Box::pin(input_scenario_with_options(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::MultiAssignment,
        Some(options(1, 0)),
    ))
    .await;
    let report = Box::pin(run(&input)).await;
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert_eq!(report.evidence()["assignments"], 3);
    assert_eq!(writes(&input), 3);
    let records = rows(&input);
    for record in &records {
        assert_eq!(record.1["selection"], records[0].1["selection"]);
        assert_eq!(record.1["selection"]["plan"]["entry"], "Maintenance");
    }
    input.close().await;
}

#[tokio::test]
async fn loop_warmed_structural_cache_never_hides_changed_receipts_or_pending_role_fences() {
    for fault in ["progress", "cycle", "attempted"] {
        let input = Box::pin(input_scenario_with_options(
            Entry::Manual,
            Fault::None,
            ActionKind::Assignment,
            ResourceFault::MultiAssignment,
            Some(options(1, 0)),
        ))
        .await;
        let first = Box::pin(run(&input)).await;
        assert!(first.failure().is_none(), "{}", first.evidence());
        assert_eq!(writes(&input), 1);
        let records = rows(&input);
        let db =
            rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3"))
                .unwrap();
        match fault {
            "cycle" => {
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET cycle=?",
                    ["a".repeat(64)],
                )
                .unwrap();
            }
            "attempted" => {
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET state='attempted',after_json=?",
                    [serde_json::to_string(&records[0].2["progress"]).unwrap()],
                )
                .unwrap();
            }
            _ => {
                let mut changed = records[0].2.clone();
                changed["progress"]["costs"]["totals"]["intelligence"] = json!(0);
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET after_json=?",
                    [serde_json::to_string(&changed).unwrap()],
                )
                .unwrap();
            }
        }
        let after: Vec<(String, String, Option<String>)> = {
            let mut statement = db
                .prepare("SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let next = Box::pin(run(&input)).await;
        assert!(next.failure().is_some(), "{fault}: {}", next.evidence());
        assert_eq!(writes(&input), 1, "{fault}");
        let retained: Vec<(String, String, Option<String>)> = {
            let mut statement = db
                .prepare("SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(retained, after, "{fault}");
        input.close().await;
    }
}
