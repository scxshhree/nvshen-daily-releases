//! Negative controls for the first aged after-guild-read boundary.
use super::*;
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant as MonotonicInstant,
};

const AGE: Duration = Duration::from_millis(10050);
const PHASE: &str = "after-guild-read";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Cancel,
    Settings,
    Disconnect,
    RawRollback,
    NewDay,
    FailedRead,
}

impl Control {
    fn clock_requests(self) -> u64 {
        u64::from(matches!(self, Self::RawRollback | Self::NewDay | Self::FailedRead))
    }
}

async fn control_peer(
    mut peer: TcpStream,
    control: Control,
    aged: Arc<AtomicBool>,
    mut finished: oneshot::Receiver<()>,
    stopped: std::sync::mpsc::SyncSender<()>,
) -> PeerReport {
    let model = Model::new(Scenario::Normal);
    let mut report = PeerReport {
        commands: Vec::new(),
        mutations: Vec::new(),
        coin: model.coin,
    };
    let mut index = 0;
    let mut replied = false;
    loop {
        let next = tokio::select! {
            biased;
            _ = &mut finished => {
                let _ = stopped.send(());
                break;
            },
            next = request(&mut peer, &mut index) => next,
        };
        let Some((command, values)) = next else {
            break;
        };
        report.commands.push((command, values.clone()));
        let response = match command {
            13518 => {
                assert_eq!(report.commands.len(), 1, "{control:?}");
                assert_eq!(values, json!({}));
                guild(model.gid)
            }
            1199 => {
                assert!(aged.load(Ordering::SeqCst), "{control:?}");
                assert_eq!(values, json!({}));
                assert!(!replied, "no second native time read: {control:?}");
                replied = true;
                match control {
                    Control::RawRollback => frame(1199, json!({"time":NOW - 1})),
                    Control::NewDay => frame(1199, json!({"time":NOW + 86400})),
                    Control::FailedRead => break,
                    _ => panic!("context failure must precede any time query: {control:?}"),
                }
            }
            other => panic!("no business continuation after boundary refusal: {control:?} {other}"),
        };
        peer.write_all(&response).await.unwrap();
    }
    report
}

struct ControlRun {
    executed: Executed,
    diagnostic_before_close: Option<CloseDiagnostic>,
    diagnostic: CloseDiagnostic,
    holds: usize,
    hold_elapsed: Option<Duration>,
    clock_calls: usize,
    phases: Vec<(&'static str, Duration)>,
    cancelled: bool,
    connected_before_close: bool,
    disconnect_peer_stopped: bool,
}

async fn execute_control(settings: &Settings, control: Control) -> ControlRun {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let session = Arc::new(session);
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
    let cancel = CancellationToken::new();
    let hook_cancel = cancel.clone();
    let hook_session = Arc::clone(&session);
    let store = settings.store.clone();
    let revision = settings.saved.revision.clone();
    let phases = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&phases);
    let holds = Rc::new(Cell::new(0usize));
    let held = Rc::clone(&holds);
    let actual_hold = Rc::new(Cell::new(None::<Duration>));
    let elapsed = Rc::clone(&actual_hold);
    let clock_calls = Rc::new(Cell::new(0usize));
    let clocks = Rc::clone(&clock_calls);
    let aged = Arc::new(AtomicBool::new(false));
    let released = Arc::clone(&aged);
    let (finished, finish) = oneshot::channel();
    let finished = Rc::new(RefCell::new(Some(finished)));
    let finish_peer = Rc::clone(&finished);
    let (stopped, peer_stopped) = std::sync::mpsc::sync_channel(1);
    let disconnect_peer_stopped = Rc::new(Cell::new(false));
    let peer_quiet = Rc::clone(&disconnect_peer_stopped);
    let origin = MonotonicInstant::now();
    let _hook = testing::install(move |label| {
        recorded.borrow_mut().push((label, origin.elapsed()));
        if label == "before-clock" && held.get() != 0 {
            clocks.set(clocks.get() + 1);
        }
        if label != PHASE || held.get() != 0 {
            return;
        }
        held.set(1);
        let started = MonotonicInstant::now();
        std::thread::sleep(AGE);
        elapsed.set(Some(started.elapsed()));
        released.store(true, Ordering::SeqCst);
        match control {
            Control::Cancel => hook_cancel.cancel(),
            Control::Settings => {
                store.inject_external_change_for_test(revision.as_deref(),|document| {document["params"]["donate"]["do_donate"]=json!(false);document["params"]["donate"]["claim"]=json!(false);}).unwrap();
            }
            Control::Disconnect => {
                if let Some(finished) = finish_peer.borrow_mut().take() {
                    let _ = finished.send(());
                }
                // Retire the fixture read before the deliberate local disconnect.
                peer_quiet.set(peer_stopped.recv_timeout(Duration::from_secs(2)).is_ok());
                hook_session.disconnect();
            }
            Control::RawRollback | Control::NewDay | Control::FailedRead => {}
        }
    });
    let actor = tokio::spawn(actor.run());
    let server = tokio::spawn(control_peer(peer, control, aged, finish, stopped));
    let result = match Engine::new(
        &session,
        &role,
        &scope,
        &clock,
        &settings.admission,
        &settings.selected,
        settings.held.as_ref(),
        &identity,
        &cancel,
    ) {
        Ok(engine) => Ok(engine.run().await),
        Err(error) => Err(error),
    };
    let diagnostic_before_close = session.close_diagnostic();
    let connected_before_close = session.is_connected();
    if let Some(finished) = finished.borrow_mut().take() {
        let _ = finished.send(());
    }
    session.close().await;
    actor.await.unwrap();
    let peer = server.await.unwrap();
    let diagnostic = session.close_diagnostic().unwrap();
    settings.no_free_ledger();
    let phases = phases.borrow().clone();
    ControlRun {
        executed: Executed { result, peer },
        diagnostic_before_close,
        diagnostic,
        holds: holds.get(),
        hold_elapsed: actual_hold.get(),
        clock_calls: clock_calls.get(),
        phases,
        cancelled: cancel.is_cancelled(),
        connected_before_close,
        disconnect_peer_stopped: disconnect_peer_stopped.get(),
    }
}

async fn refuses_aged_control(control: Control) {
    tokio::task::spawn_blocking(move || {
        let settings = Settings::new(json!({"donate":true,"claim":true,"types":[1]}));
        let original_source = std::fs::read(settings.source.path().join("task_params.json")).unwrap();
        let run = tokio::runtime::Handle::current().block_on(execute_control(&settings, control));
        let ledger = settings.rows();
        let summary = run.executed.result.as_ref().unwrap();
        let expected_clocks = control.clock_requests();
        let mut commands = vec![(13518, json!({}))];
        if expected_clocks != 0 {
            commands.push((1199, json!({})));
        }
        let valid = summary.kind == Kind::Failed
            && summary.done == 0
            && summary.evidence.is_empty()
            && run.executed.peer.mutations.is_empty()
            && run.executed.peer.commands == commands
            && ledger.is_empty()
            && run.holds == 1
            && run.hold_elapsed.is_some_and(|duration| duration >= AGE)
            && run.clock_calls as u64 == expected_clocks
            && run.diagnostic.foreground_clocks_started == expected_clocks
            && run.disconnect_peer_stopped == (control == Control::Disconnect);
        if !valid {
            eprintln!("[boundary-age-control] control={control:?} result={:#?}", run.executed.result);
            eprintln!(
                "[boundary-age-control-phases] holds={} hold={:?} clock_calls={} phases={:#?}",
                run.holds, run.hold_elapsed, run.clock_calls, run.phases,
            );
            eprintln!("[boundary-age-control-peer] peer={:#?}", run.executed.peer);
            eprintln!("[boundary-age-control-close] diagnostic={:#?}", run.diagnostic);
            let rows: Vec<Value> = ledger
                .iter()
                .map(|row| json!({
                    "state":row.state,"quote":row.quote,"after":row.after,
                    "resolutions":row.resolutions,
                }))
                .collect();
            eprintln!("[boundary-age-control-ledger] rows={rows:#?}");
        }
        assert_eq!(summary.task, "donate", "{control:?}");
        assert_eq!(summary.kind, Kind::Failed, "{control:?}: {}", summary.detail);
        assert_eq!(summary.done, 0, "{control:?}");
        assert!(!summary.detail.is_empty(), "{control:?}");
        assert!(summary.evidence.is_empty(), "{control:?}");
        assert_eq!(run.holds, 1, "{control:?}");
        assert!(run.hold_elapsed.is_some_and(|duration| duration >= AGE), "{control:?}");
        assert_eq!(run.clock_calls as u64, expected_clocks, "{control:?}");
        assert_eq!(run.executed.peer.commands, commands, "{control:?}");
        assert!(run.executed.peer.mutations.is_empty(), "{control:?}");
        assert_eq!(run.executed.peer.coin, 50000, "{control:?}");
        assert_eq!(run.diagnostic.foreground_clocks_started, expected_clocks, "{control:?}");
        assert_eq!(run.diagnostic.foreground_clocks_completed, expected_clocks, "{control:?}");
        assert_eq!(run.diagnostic.heartbeat_clocks_started, 0, "{control:?}");
        assert_eq!(run.diagnostic.heartbeat_clocks_completed, 0, "{control:?}");
        assert!(ledger.is_empty(), "{control:?}");
        assert!(!settings.path().exists(), "{control:?}");
        assert_eq!(
            std::fs::read(settings.source.path().join("task_params.json")).unwrap(),
            original_source,
            "{control:?}",
        );
        assert_eq!(
            settings.admission.reward_admission().params["donate"]["do_donate"],
            false,
        );
        assert_eq!(
            settings.admission.recheck_selected_settings(&settings.selected).is_err(),
            control == Control::Settings,
        );
        assert_eq!(run.cancelled, control == Control::Cancel);
        assert_eq!(run.disconnect_peer_stopped, control == Control::Disconnect);
        if let Some(original) = &run.diagnostic_before_close {
            assert_eq!(&run.diagnostic, original, "{control:?}");
        }
        match control {
            Control::RawRollback => {
                assert_eq!(summary.detail, Cause::ScopeChanged.to_string());
                assert!(run.connected_before_close);
            }
            Control::NewDay => {
                assert_eq!(summary.detail, "The original donation service day changed");
                assert!(run.connected_before_close);
            }
            Control::FailedRead => {
                assert!(summary.detail.starts_with("Donation native clock read failed:"));
                assert!(run.diagnostic_before_close.is_some());
                assert_eq!(run.diagnostic.command, Some(1199));
                assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
                assert_eq!(run.diagnostic.reason, CloseReason::PeerEof);
            }
            Control::Disconnect => assert!(!run.connected_before_close),
            Control::Cancel | Control::Settings => assert!(run.connected_before_close),
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn donation_boundary_age_refresh_cancel_stops_before_any_clock_query() {
    refuses_aged_control(Control::Cancel).await;
}

#[tokio::test]
async fn donation_boundary_age_refresh_original_settings_drift_stops_before_any_clock_query() {
    refuses_aged_control(Control::Settings).await;
}

#[tokio::test]
async fn donation_boundary_age_refresh_disconnect_stops_before_any_clock_query() {
    refuses_aged_control(Control::Disconnect).await;
}

#[tokio::test]
async fn donation_boundary_age_refresh_raw_rollback_stops_after_one_clock_query() {
    refuses_aged_control(Control::RawRollback).await;
}

#[tokio::test]
async fn donation_boundary_age_refresh_new_service_day_stops_after_one_clock_query() {
    refuses_aged_control(Control::NewDay).await;
}

#[tokio::test]
async fn donation_boundary_age_refresh_failed_first_clock_read_has_no_retry() {
    refuses_aged_control(Control::FailedRead).await;
}
