use super::*;
use crate::free_rewards::phase_facts::PhaseOutcome;

#[tokio::test]
async fn facts24_maintenance_retains_original_plan_rewards_and_native_observation() {
    let input = scenario(
        Entry::Maintenance,
        ResourceFault::ComposeRewards,
        row(),
        Some(care(2, true, true)),
    )
    .await;
    let (input, mut run) = Box::pin(input.composed_observed(Entry::Maintenance)).await;
    assert!(run.facts.completed());
    assert!(!run.facts.unresolved());
    assert!(!run.facts.no_phases() && !run.facts.dry());
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (2, 0, 0));
    let saved = run.facts.saved().unwrap();
    assert_eq!(saved.plan().mode(), crate::dispatch_plan::Mode::Maintenance);
    assert_eq!(saved.identity(), identity(&input));
    assert_eq!(saved.role().rid, input.authority.admission.role().rid);
    assert_eq!(
        run.facts
            .rewards()
            .iter()
            .map(|(command, facts)| (*command, facts.outcome(), facts.confirmed_count()))
            .collect::<Vec<_>>(),
        vec![
            (23806, PhaseOutcome::Complete, 1),
            (13018, PhaseOutcome::Complete, 1),
            (23806, PhaseOutcome::Complete, 0)
        ]
    );
    assert!(
        run.facts
            .observation()
            .unwrap()
            .next_check_delay(900)
            .unwrap()
            >= 60
    );
    assert_eq!(writes(&input), vec![23806, 23802, 23802, 13018]);
    // Display text and JSON do not supply, erase, or alter native conclusions.
    run.summary.kind = Kind::Failed;
    run.summary.evidence.clear();
    run.summary.done = 0;
    assert!(run.facts.completed());
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (2, 0, 0));
    input.close().await;
}

#[tokio::test]
async fn facts24_unknown_idle_or_claim_cannot_be_reclassified_by_a_success_summary() {
    for fault in [
        ResourceFault::ComposeIdleUnknown,
        ResourceFault::ComposeClaimUnknown,
    ] {
        let input = scenario(Entry::Manual, fault, row(), None).await;
        let (input, mut run) = Box::pin(input.composed_observed(Entry::Manual)).await;
        assert!(!run.facts.completed());
        assert!(run.facts.unresolved());
        let (command, phase) = run.facts.rewards().last().unwrap();
        assert_eq!(
            *command,
            if fault == ResourceFault::ComposeIdleUnknown {
                13018
            } else {
                23806
            }
        );
        assert_eq!(phase.outcome(), PhaseOutcome::Unresolved);
        assert_eq!(phase.confirmed_count(), 0);
        assert_eq!(run.facts.confirmed_quantities().unwrap(), (0, 0, 0));
        run.summary.kind = Kind::Completed;
        run.summary.detail = "已全部成功，没有待核实".into();
        run.summary.evidence = vec![json!({"receiptConfirmed":true,"diamondsSpent":0})];
        assert!(run.facts.unresolved());
        assert!(!run.facts.completed());
        input.close().await;
    }
}

#[tokio::test]
async fn facts24_later_unknown_retains_confirmed_prefix_and_exact_transport_failure() {
    let input = scenario(
        Entry::Manual,
        ResourceFault::SecondWriteWrongEnergy,
        json!({"max_orders":3,"claim_first":false,"auto_refresh":false}),
        None,
    )
    .await;
    let (input, run) = Box::pin(input.composed_observed(Entry::Manual)).await;
    assert!(!run.facts.completed());
    assert!(run.facts.unresolved());
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (1, 0, 0));
    assert_eq!(
        run.facts.native_failure().unwrap().outcome,
        Outcome::UnknownWrite
    );
    assert_eq!(writes(&input), vec![23802, 23802]);
    assert_eq!(
        receipt_states(&input)
            .iter()
            .map(|row| row.0.as_str())
            .collect::<Vec<_>>(),
        vec!["confirmed", "attempted"]
    );
    input.close().await;
}

#[tokio::test]
async fn facts24_monitor_read_failure_does_not_erase_confirmed_operations_or_become_unknown_write()
{
    let input = scenario(
        Entry::Maintenance,
        ResourceFault::AssignmentsMonitorLostPool,
        json!({"max_orders":2,"claim_first":false}),
        Some(care(2, true, false)),
    )
    .await;
    let (input, run) = Box::pin(input.composed_observed(Entry::Maintenance)).await;
    assert!(!run.facts.completed());
    assert!(!run.facts.unresolved());
    assert!(run.facts.observation().is_none());
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (2, 0, 0));
    assert_eq!(
        run.facts
            .native_failure()
            .unwrap_or_else(|| panic!("monitor was not reached: {}", json!(run.summary)))
            .outcome,
        Outcome::UnconfirmedRead
    );
    assert_eq!(writes(&input), vec![23802, 23802]);
    assert!(receipt_states(&input)
        .iter()
        .all(|row| row.0 == "confirmed"));
    input.close().await;
}

#[tokio::test]
async fn facts24_deferral_dry_and_disabled_phases_preserve_their_distinct_meaning() {
    for mode in ["deferred", "dry", "disabled"] {
        let options = match mode {
            "dry" => json!({"dry_run":true,"max_orders":2}),
            "disabled" => json!({"max_orders":0}),
            _ => row(),
        };
        let input = scenario(Entry::Manual, ResourceFault::ComposeHeadroom, options, None).await;
        let (input, run) = Box::pin(input.composed_observed(Entry::Manual)).await;
        assert!(run.facts.completed());
        assert!(!run.facts.unresolved());
        assert_eq!(run.facts.no_phases(), mode == "disabled");
        assert_eq!(run.facts.dry(), mode == "dry");
        if mode == "deferred" {
            assert_eq!(run.facts.rewards()[0].1.outcome(), PhaseOutcome::Deferred);
            assert_eq!(writes(&input), vec![23806, 23802, 23802]);
        } else {
            assert!(writes(&input).is_empty());
        }
        input.close().await;
    }
}

#[tokio::test]
async fn facts24_source_changed_before_reward_send_is_not_a_new_unknown_write() {
    let input = scenario(
        Entry::Manual,
        ResourceFault::ComposeSourceAtIdle,
        row(),
        None,
    )
    .await;
    let (input, run) = Box::pin(input.composed_observed(Entry::Manual)).await;
    assert!(!run.facts.completed());
    assert!(!run.facts.unresolved());
    assert_eq!(
        run.facts.rewards()[0].1.outcome(),
        PhaseOutcome::FailedWithoutNewWrite
    );
    assert!(writes(&input).is_empty());
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (0, 0, 0));
    input.close().await;
}

#[tokio::test]
async fn facts24_free_ticket_and_paid_refresh_quantities_come_from_committed_actions() {
    let input = Box::pin(fixture::input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshChain,
        Some(
            json!({"max_orders":2,"claim_first":false,"auto_refresh":true,
            "refresh_max":4,"stop_on_coin":false,"unlimited":true}),
        ),
    ))
    .await;
    let (input, mut run) = Box::pin(input.composed_observed(Entry::Manual)).await;
    assert!(run.facts.completed(), "{}", json!(run.summary));
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (0, 4, 30));
    run.summary.evidence = vec![json!({"diamondsSpent":9000})];
    assert_eq!(run.facts.confirmed_quantities().unwrap().2, 30);
    let db =
        rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    let spent: i64 = db
        .query_row(
            "SELECT SUM(spent) FROM entries WHERE state='confirmed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(spent, 30);
    input.close().await;
}
