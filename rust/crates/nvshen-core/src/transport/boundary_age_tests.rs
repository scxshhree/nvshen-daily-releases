//! Positive availability criteria after one selected engine boundary ages.
use super::*;
use std::{cell::RefCell, time::Instant as MonotonicInstant};

const AGE: Duration = Duration::from_millis(10050);

async fn completes_after_one_boundary_hold(phase: &'static str) {
    tokio::task::spawn_blocking(move || {
        let settings = Settings::new(json!({"donate":true,"claim":true,"types":[1]}));
        let original_alias =
            settings.admission.reward_admission().params["donate"]["do_donate"].clone();
        let phases = Rc::new(RefCell::new(Vec::new()));
        let holds = Rc::new(Cell::new(0usize));
        let hold_elapsed = Rc::new(Cell::new(None::<Duration>));
        let recorded = Rc::clone(&phases);
        let held = Rc::clone(&holds);
        let elapsed = Rc::clone(&hold_elapsed);
        let origin = MonotonicInstant::now();
        let _hook = testing::install(move |label| {
            recorded.borrow_mut().push((label, origin.elapsed()));
            if label == phase && held.get() == 0 {
                held.set(1);
                let started = MonotonicInstant::now();
                // Only the first selected checkpoint is held, not actor readiness.
                std::thread::sleep(AGE);
                elapsed.set(Some(started.elapsed()));
                recorded
                    .borrow_mut()
                    .push(("selected-boundary-hold-released", origin.elapsed()));
            }
        });
        let cancel = CancellationToken::new();
        let run = tokio::runtime::Handle::current().block_on(execute(
            &settings,
            Model::new(Scenario::Normal),
            &cancel,
        ));
        // Original execute has already awaited session, actor and peer cleanup.
        let ledger = settings.rows();
        let expected_mutations = vec![
            (13524, json!({"type":1})),
            (13574, json!({"box_id":1})),
            (13574, json!({"box_id":2})),
            (13574, json!({"box_id":3})),
        ];
        let phase_hold_valid = holds.get() == 1
            && hold_elapsed
                .get()
                .is_some_and(|duration| duration >= AGE);
        let completed = run.result.as_ref().is_ok_and(|summary| {
            summary.task == "donate"
                && summary.kind == Kind::Completed
                && summary.done == 4
        }) && run.peer.mutations == expected_mutations
            && run.peer.coin == 75000
            && ledger.len() == 4
            && ledger.iter().all(|row| row.state == "confirmed");
        if !completed || !phase_hold_valid || original_alias != json!(false) {
            eprintln!(
                "[donation-boundary-age-red] phase={phase} result={:#?}",
                run.result,
            );
            eprintln!(
                "[donation-boundary-age-phases] phase={phase} hold_count={} actual_hold={:?} phases={:#?}",
                holds.get(),
                hold_elapsed.get(),
                phases.borrow(),
            );
            eprintln!(
                "[donation-boundary-age-peer] phase={phase} awaited_peer={:#?} clock_requests={}",
                run.peer,
                run.peer.commands.iter().filter(|row| row.0 == 1199).count(),
            );
            let ledger_rows: Vec<Value> = ledger
                .iter()
                .map(|row| {
                    json!({
                        "state":row.state,
                        "quote":row.quote,
                        "after":row.after,
                        "resolutions":row.resolutions,
                    })
                })
                .collect();
            eprintln!(
                "[donation-boundary-age-ledger] phase={phase} rows={}",
                serde_json::to_string_pretty(&ledger_rows).unwrap(),
            );
        }
        assert_eq!(original_alias, false, "phase={phase}");
        assert_eq!(holds.get(), 1, "phase={phase}");
        assert!(
            phase_hold_valid,
            "phase={phase}: the selected boundary must age by at least10.05s",
        );
        let peer = result(run, Kind::Completed, 4);
        assert_eq!(peer.mutations, expected_mutations, "phase={phase}");
        assert_eq!(ledger.len(), 4, "phase={phase}");
        assert!(
            ledger.iter().all(|row| row.state == "confirmed"),
            "phase={phase}",
        );
        assert_eq!(peer.coin, 75000, "phase={phase}");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn donation_engine_after_guild_read_age_retains_original_four_action_completion() {
    completes_after_one_boundary_hold("after-guild-read").await;
}

#[tokio::test]
async fn donation_engine_after_own_read_age_retains_original_four_action_completion() {
    completes_after_one_boundary_hold("after-own-read").await;
}

#[tokio::test]
async fn donation_engine_after_coin_refresh_age_retains_original_four_action_completion() {
    completes_after_one_boundary_hold("after-coin-refresh").await;
}

#[tokio::test]
async fn donation_engine_before_planning_age_retains_original_four_action_completion() {
    completes_after_one_boundary_hold("before-planning").await;
}

#[tokio::test]
async fn donation_read_boundary19_before_business_read_refreshes_without_mutation_retry() {
    completes_after_one_boundary_hold("before-business-read").await;
}

#[tokio::test]
async fn donation_read_boundary19_before_coin_refresh_refreshes_without_mutation_retry() {
    completes_after_one_boundary_hold("before-coin-refresh").await;
}
