//! Intentional phase aging with the original positive four-action criteria.
use super::*;
use std::{cell::RefCell, time::Instant as MonotonicInstant};

#[tokio::test]
async fn donation_engine_after_reservation_phase_hold_retains_original_four_action_completion() {
    tokio::task::spawn_blocking(|| {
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
            if label == "after-reservation" && held.get() == 0 {
                held.set(1);
                let started = MonotonicInstant::now();
                // This is the selected engine phase, not a network readiness wait.
                std::thread::sleep(Duration::from_millis(10050));
                elapsed.set(Some(started.elapsed()));
                recorded
                    .borrow_mut()
                    .push(("after-reservation-hold-released", origin.elapsed()));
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
                .is_some_and(|duration| duration >= Duration::from_millis(10050));
        let completed = run.result.as_ref().is_ok_and(|summary| {
            summary.task == "donate"
                && summary.kind == Kind::Completed
                && summary.done == 4
        }) && run.peer.mutations == expected_mutations
            && run.peer.coin == 75000
            && ledger.len() == 4
            && ledger.iter().all(|row| row.state == "confirmed");
        if !completed || !phase_hold_valid || original_alias != json!(false) {
            eprintln!("[donation-boundary-red] result={:#?}", run.result);
            eprintln!(
                "[donation-boundary-phases] hold_count={} actual_hold={:?} phases={:#?}",
                holds.get(),
                hold_elapsed.get(),
                phases.borrow(),
            );
            eprintln!(
                "[donation-boundary-peer] awaited_peer={:#?} clock_requests={}",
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
                "[donation-boundary-ledger] rows={}",
                serde_json::to_string_pretty(&ledger_rows).unwrap(),
            );
        }
        assert_eq!(original_alias, false);
        assert_eq!(holds.get(), 1);
        assert!(
            phase_hold_valid,
            "the selected phase must age by at least10.05s"
        );
        let peer = result(run, Kind::Completed, 4);
        assert_eq!(peer.mutations, expected_mutations);
        assert_eq!(ledger.len(), 4);
        assert!(ledger.iter().all(|row| row.state == "confirmed"));
        assert_eq!(peer.coin, 75000);
    })
    .await
    .unwrap();
}
