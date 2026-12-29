//! Child of the original transport donation engine tests.
use super::*;
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Instant as MonotonicInstant,
};

const AGE: Duration = Duration::from_millis(10050);

fn unchanged_before_send(settings: &Settings, run: &Executed, reason: &str) {
    let summary = run.result.as_ref().unwrap();
    assert_eq!(summary.kind, Kind::Failed, "{}", summary.detail);
    assert_eq!(summary.done, 0);
    assert_eq!(summary.remaining_rewards, 1);
    assert_eq!(summary.evidence.len(), 1);
    assert_eq!(summary.evidence[0]["notSent"], true);
    assert_eq!(summary.evidence[0]["confirmed"], false);
    assert_eq!(summary.evidence[0]["receiptSettled"], true);
    assert!(run.peer.mutations.is_empty());
    assert_eq!(run.peer.coin, 50000);
    let ledger = settings.rows();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].state, "not_sent");
    assert_eq!(
        ledger[0].quote["revisions"]["settings"],
        settings.saved.revision.clone().unwrap(),
    );
    assert_eq!(ledger[0].quote["action"]["DonateCoin"]["guild"]["id"], 9);
    assert_eq!(
        ledger[0].after.as_ref().unwrap()["kind"],
        "same-live-proven-unsent",
    );
    assert_eq!(ledger[0].after.as_ref().unwrap()["reason"], reason);
    assert_eq!(ledger[0].resolutions.len(), 1);
    assert_eq!(ledger[0].resolutions[0]["resolution"], "live-not-sent");
    assert_eq!(ledger[0].resolutions[0]["reason"], reason);
    settings.no_free_ledger();
}

#[tokio::test]
async fn donation_reservation_clock_fresh_control_keeps_the_original_clock_count() {
    tokio::task::spawn_blocking(|| {
        let settings = Settings::new(json!({"do_donate":true,"claim":false,"types":[1]}));
        let phases = Rc::new(RefCell::new(Vec::new()));
        let recorded = Rc::clone(&phases);
        let _hook = testing::install(move |label| recorded.borrow_mut().push(label));
        let run = tokio::runtime::Handle::current().block_on(execute(
            &settings,
            Model::new(Scenario::Normal),
            &CancellationToken::new(),
        ));
        let phases = phases.borrow();
        let offsets: Vec<_> = phases
            .iter()
            .enumerate()
            .filter_map(|(index, label)| (*label == "after-reservation").then_some(index))
            .collect();
        assert_eq!(offsets.len(), 1);
        assert_eq!(
            &phases[offsets[0] + 1..offsets[0] + 4],
            &["before-clock", "after-clock", "before-ordinary-guard"],
            "a fresh after-reservation boundary must not add a clock helper call",
        );
        let peer = result(run, Kind::Completed, 1);
        assert_eq!(peer.commands.iter().filter(|row| row.0 == 1199).count(), 0);
        assert_eq!(peer.mutations, vec![(13524, json!({"type":1}))]);
        assert_eq!(peer.coin, 30000);
        let ledger = settings.rows();
        assert_eq!(ledger.len(), 1);
        assert_eq!(ledger[0].state, "confirmed");
    })
    .await
    .unwrap();
}

#[derive(Clone, Copy)]
enum ContextChange {
    Cancel,
    Settings,
}

async fn refused_context(change: ContextChange) {
    tokio::task::spawn_blocking(move || {
        let settings = Settings::new(json!({"do_donate":true,"claim":false,"types":[1]}));
        let cancel = CancellationToken::new();
        let hook_cancel = cancel.clone();
        let store = settings.store.clone();
        let revision = settings.saved.revision.clone();
        let holds = Rc::new(Cell::new(0usize));
        let held = Rc::clone(&holds);
        let actual_hold = Rc::new(Cell::new(None::<Duration>));
        let elapsed = Rc::clone(&actual_hold);
        let clocks_after_hold = Rc::new(Cell::new(0usize));
        let clocks = Rc::clone(&clocks_after_hold);
        let _hook = testing::install(move |label| {
            if label == "before-clock" && held.get() != 0 {
                clocks.set(clocks.get() + 1);
            }
            if label != "after-reservation" || held.get() != 0 {
                return;
            }
            held.set(1);
            let started = MonotonicInstant::now();
            // Age the actual selected phase; this is not a readiness wait.
            std::thread::sleep(AGE);
            elapsed.set(Some(started.elapsed()));
            match change {
                ContextChange::Cancel => hook_cancel.cancel(),
                ContextChange::Settings => {
                    store.inject_external_change_for_test(revision.as_deref(),|document| {document["params"]["donate"]["do_donate"]=json!(false);document["params"]["donate"]["claim"]=json!(false);}).unwrap();
                }
            }
        });
        let run = tokio::runtime::Handle::current().block_on(execute(
            &settings,
            Model::new(Scenario::Normal),
            &cancel,
        ));
        assert_eq!(holds.get(), 1);
        assert!(actual_hold.get().is_some_and(|elapsed| elapsed >= AGE));
        assert_eq!(clocks_after_hold.get(), 0);
        assert_eq!(
            run.peer.commands,
            vec![(13518, json!({})), (13523, json!({})), (10300, json!({}))],
        );
        match change {
            ContextChange::Cancel => {
                assert!(cancel.is_cancelled());
                unchanged_before_send(&settings, &run, "Cancelled");
            }
            ContextChange::Settings => {
                assert!(!cancel.is_cancelled());
                assert!(settings
                    .admission
                    .recheck_selected_settings(&settings.selected)
                    .is_err());
                unchanged_before_send(&settings, &run, "RevisionChanged");
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn donation_reservation_clock_expiry_then_cancel_stops_without_refresh() {
    refused_context(ContextChange::Cancel).await;
}

#[tokio::test]
async fn donation_reservation_clock_expiry_then_settings_drift_stops_without_refresh() {
    refused_context(ContextChange::Settings).await;
}

#[derive(Clone, Copy, Debug)]
enum RefreshFailure {
    Eof,
    Cancel,
    Malformed,
}

async fn failed_refresh_peer(
    mut peer: TcpStream,
    failure: RefreshFailure,
    cancel: CancellationToken,
    aged: Arc<AtomicBool>,
) -> PeerReport {
    let model = Model::new(Scenario::Normal);
    let mut report = PeerReport {
        commands: vec![],
        mutations: vec![],
        coin: model.coin,
    };
    let mut index = 0;
    let mut failed = false;
    while let Some((command, values)) = request(&mut peer, &mut index).await {
        assert!(
            !failed,
            "no command or retry after a failed native clock read"
        );
        report.commands.push((command, values.clone()));
        let response = match command {
            13518 => {
                assert_eq!(values, json!({}));
                guild(model.gid)
            }
            13523 => {
                assert_eq!(values, json!({}));
                model.own_frame()
            }
            10300 => {
                assert_eq!(values, json!({}));
                full(model.coin)
            }
            1199 => {
                assert_eq!(values, json!({}));
                assert!(aged.load(Ordering::SeqCst));
                assert_eq!(
                    report.commands.iter().filter(|row| row.0 == 1199).count(),
                    1,
                    "the failed initial refresh is the only native query",
                );
                failed = true;
                match failure {
                    RefreshFailure::Eof => break,
                    RefreshFailure::Cancel => {
                        cancel.cancel();
                        continue;
                    }
                    RefreshFailure::Malformed => codec::frame(1199, &[0]).unwrap(),
                }
            }
            other => panic!("unexpected command before failed-refresh settlement: {other}"),
        };
        peer.write_all(&response).await.unwrap();
    }
    assert!(
        failed,
        "the fixture must reach the first native clock refresh"
    );
    report
}

async fn execute_failed_refresh(
    settings: &Settings,
    failure: RefreshFailure,
    cancel: &CancellationToken,
    aged: Arc<AtomicBool>,
) -> (Executed, CloseDiagnostic) {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let mut initial = role(9);
    initial.extend(full(50000));
    remember(&mut actor, initial);
    actor.heartbeat_interval = Duration::from_secs(3600);
    let clock = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    let role = selected();
    let scope = RunScope::from_native(&session, &role, NOW, &clock).unwrap();
    let identity = identity();
    let actor = tokio::spawn(actor.run());
    let server = tokio::spawn(failed_refresh_peer(peer, failure, cancel.clone(), aged));
    let result = match Engine::new(
        &session,
        &role,
        &scope,
        &clock,
        &settings.admission,
        &settings.selected,
        settings.held.as_ref(),
        &identity,
        cancel,
    ) {
        Ok(engine) => Ok(engine.run().await),
        Err(error) => Err(error),
    };
    let original_diagnostic = session.close_diagnostic().unwrap();
    session.close().await;
    actor.await.unwrap();
    let peer = server.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap(), original_diagnostic);
    assert!(!session.is_connected());
    settings.no_free_ledger();
    (Executed { result, peer }, original_diagnostic)
}

#[tokio::test]
async fn donation_reservation_clock_failed_first_refresh_has_no_second_query() {
    for failure in [
        RefreshFailure::Eof,
        RefreshFailure::Cancel,
        RefreshFailure::Malformed,
    ] {
        tokio::task::spawn_blocking(move || {
            let settings = Settings::new(json!({"do_donate":true,"claim":false,"types":[1]}));
            let cancel = CancellationToken::new();
            let aged = Arc::new(AtomicBool::new(false));
            let held = Arc::clone(&aged);
            let holds = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&holds);
            let clock_calls = Arc::new(AtomicUsize::new(0));
            let observed = Arc::clone(&clock_calls);
            let _hook = testing::install(move |label| {
                if label == "before-clock" && held.load(Ordering::SeqCst) {
                    observed.fetch_add(1, Ordering::SeqCst);
                }
                if label == "after-reservation" && counted.fetch_add(1, Ordering::SeqCst) == 0 {
                    let started = MonotonicInstant::now();
                    std::thread::sleep(AGE);
                    assert!(started.elapsed() >= AGE);
                    held.store(true, Ordering::SeqCst);
                }
            });
            let (run, diagnostic) = tokio::runtime::Handle::current()
                .block_on(execute_failed_refresh(&settings, failure, &cancel, aged));
            assert_eq!(holds.load(Ordering::SeqCst), 1, "{failure:?}");
            assert_eq!(clock_calls.load(Ordering::SeqCst), 1, "{failure:?}");
            assert_eq!(
                run.peer.commands,
                vec![
                    (13518, json!({})),
                    (13523, json!({})),
                    (10300, json!({})),
                    (1199, json!({})),
                ],
                "{failure:?}",
            );
            assert_eq!(diagnostic.outcome, Some("unconfirmedRead"), "{failure:?}");
            assert_eq!(diagnostic.foreground_clocks_started, 1);
            assert_eq!(diagnostic.heartbeat_clocks_started, 0);
            let reason = if matches!(failure, RefreshFailure::Cancel) {
                assert!(cancel.is_cancelled());
                "Cancelled"
            } else {
                assert!(!cancel.is_cancelled());
                "RevisionChanged"
            };
            unchanged_before_send(&settings, &run, reason);
        })
        .await
        .unwrap();
    }
}
