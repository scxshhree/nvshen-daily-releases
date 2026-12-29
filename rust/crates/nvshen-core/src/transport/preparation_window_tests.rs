use super::*;

#[derive(Clone, Copy, Debug)]
enum Fault {
    None,
    Expired,
    Cancel,
    Settings,
}

async fn preparation_window(fault: Fault) {
    tokio::task::spawn_blocking(move || {
        let settings = Settings::new(json!({"donate":true,"claim":true,"types":[1]}));
        let observed = Rc::new(Cell::new(None));
        let requested = Duration::from_millis(if matches!(fault, Fault::Expired) {
            10050
        } else {
            9200
        });
        let _delay = testing::install_preparation_delay(requested, observed.clone());
        let cancel = CancellationToken::new();
        let hook_cancel = cancel.clone();
        let store = settings.store.clone();
        let revision = settings.saved.revision.clone();
        let mut reached = false;
        let _hook = testing::install(move |label| {
            if label == "after-typed-guard" && !reached {
                reached = true;
                match fault {
                    Fault::Cancel => hook_cancel.cancel(),
                    Fault::Settings => {
                        store.inject_external_change_for_test(revision.as_deref(),|document| {document["params"]["donate"]["do_donate"]=json!(false);document["params"]["donate"]["claim"]=json!(false);}).unwrap();
                    }
                    _ => {}
                }
            }
        });
        let run = tokio::runtime::Handle::current().block_on(execute(
            &settings,
            Model::new(Scenario::Normal),
            &cancel,
        ));
        let elapsed = observed
            .get()
            .expect("actual typed preparation boundary was reached");
        assert!(elapsed >= requested, "{fault:?}: {elapsed:?}");
        let summary = run.result.as_ref().unwrap();
        let rows = settings.rows();
        eprintln!(
            "PREPARATION_WINDOW fault={fault:?} age={elapsed:?} kind={:?} done={} mutations={:?}",
            summary.kind, summary.done, run.peer.mutations
        );
        if matches!(fault, Fault::None) {
            assert!(
                elapsed < Duration::from_secs(10),
                "positive must exercise the 9..10s window"
            );
            assert_eq!(summary.kind, Kind::Completed, "{}", summary.detail);
            assert_eq!(summary.done, 4);
            assert_eq!(
                run.peer.mutations,
                [
                    (13524, json!({"type":1})),
                    (13574, json!({"box_id":1})),
                    (13574, json!({"box_id":2})),
                    (13574, json!({"box_id":3})),
                ]
            );
            assert_eq!(run.peer.coin, 75000);
            assert_eq!(rows.len(), 4);
            assert!(rows.iter().all(|row| row.state == "confirmed"));
        } else {
            assert_eq!(summary.kind, Kind::Failed);
            assert_eq!(summary.done, 0);
            assert!(run.peer.mutations.is_empty());
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].state, "not_sent");
            assert_eq!(run.peer.coin, 50000);
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn prepared_guard_between_nine_and_ten_seconds_keeps_original_four_actions() {
    preparation_window(Fault::None).await;
}

#[tokio::test]
async fn prepared_guard_after_ten_seconds_refuses_without_a_new_native_action() {
    preparation_window(Fault::Expired).await;
}

#[tokio::test]
async fn prepared_guard_nine_second_window_still_refuses_cancellation() {
    preparation_window(Fault::Cancel).await;
}

#[tokio::test]
async fn prepared_guard_nine_second_window_still_refuses_settings_change() {
    preparation_window(Fault::Settings).await;
}
