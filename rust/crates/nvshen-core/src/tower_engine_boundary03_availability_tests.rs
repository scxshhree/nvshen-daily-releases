//! Real age holds at read/settled-plan boundaries, with original guards retained.
use super::*;
use crate::transport::tower_sweep_tests::boundary03_fixture::{self, ClockReply};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const AGE: Duration = Duration::from_millis(10050);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Cancel,
    Settings,
    Source,
    Disconnect,
    Frozen,
    Rollback,
    NewDay,
    FailedClock,
    RoleChanged,
    OwnedCancel,
}

impl Refusal {
    fn reply(self) -> ClockReply {
        match self {
            Self::Frozen => ClockReply::Frozen,
            Self::Rollback => ClockReply::Rollback,
            Self::NewDay => ClockReply::NewDay,
            Self::FailedClock => ClockReply::Failed,
            Self::RoleChanged => ClockReply::RoleChanged,
            _ => ClockReply::Advancing,
        }
    }

    fn queries(self) -> usize {
        usize::from(matches!(
            self,
            Self::Frozen | Self::Rollback | Self::NewDay | Self::FailedClock | Self::RoleChanged
        ))
    }
}

struct HeldRun {
    result: ResultSummary,
    ledger: Result<Value, String>,
    retained_lock: bool,
    trace: crate::transport::tower_sweep_tests::Trace,
    holds: usize,
    elapsed: Option<Duration>,
    phases: Vec<(&'static str, Duration)>,
    released_queries: usize,
    cancelled: bool,
    source_before: Vec<u8>,
    source_after: std::io::Result<Vec<u8>>,
    care_before: Vec<u8>,
    care_after: std::io::Result<Vec<u8>>,
    diagnostic_before_close: Option<crate::transport::diagnostics::CloseDiagnostic>,
    diagnostic_after_close: Option<crate::transport::diagnostics::CloseDiagnostic>,
}

#[cfg(windows)]
fn run_held(phase: &'static str, visit: usize, refusal: Option<Refusal>) -> HeldRun {
    let runtime = tokio::runtime::Handle::current();
    let (harness, peer_control) = runtime.block_on(boundary03_fixture::new());
    let harness = Rc::new(harness);
    let source_before = std::fs::read(harness.source.path().join("task_params.json")).unwrap();
    let care_before = std::fs::read(harness.source.path().join("unattended_settings.json")).unwrap();
    let phases = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&phases);
    let visits = Rc::new(Cell::new(0usize));
    let seen = Rc::clone(&visits);
    let holds = Rc::new(Cell::new(0usize));
    let held = Rc::clone(&holds);
    let elapsed = Rc::new(Cell::new(None));
    let duration = Rc::clone(&elapsed);
    let hook_harness = Rc::clone(&harness);
    let hook_control = Arc::clone(&peer_control);
    let started = Instant::now();
    let installed = clock_boundary_testing::install(move |label| {
        recorded.borrow_mut().push((label, started.elapsed()));
        if label != phase {
            return;
        }
        seen.set(seen.get() + 1);
        if seen.get() != visit || held.get() != 0 {
            return;
        }
        held.set(1);
        let at = Instant::now();
        std::thread::sleep(AGE);
        duration.set(Some(at.elapsed()));
        hook_control.release(refusal.map_or(ClockReply::Advancing, Refusal::reply));
        match refusal {
            Some(Refusal::Cancel | Refusal::OwnedCancel) => hook_harness.cancel.cancel(),
            Some(Refusal::Settings) => hook_harness.drift(),
            Some(Refusal::Source) => {
                std::fs::write(hook_harness.source.path().join("task_params.json"), b"{}").unwrap();
            }
            Some(Refusal::Disconnect) => hook_harness.session.disconnect(),
            _ => {}
        }
        recorded
            .borrow_mut()
            .push(("selected-hold-released", started.elapsed()));
    });
    let result = runtime.block_on(engine(&harness).run());
    let ledger = boundary03_fixture::ledger(&harness);
    let retained_lock = harness.lock_exists();
    let source_after = std::fs::read(harness.source.path().join("task_params.json"));
    let care_after = std::fs::read(harness.source.path().join("unattended_settings.json"));
    let diagnostic_before_close = harness.session.close_diagnostic();
    let observer = harness.session.observer();
    let cancelled = harness.cancel.is_cancelled();
    drop(installed);
    let harness = match Rc::try_unwrap(harness) {
        Ok(harness) => harness,
        Err(_) => panic!("boundary hook must release its original harness before cleanup"),
    };
    let trace = runtime.block_on(harness.finish());
    let diagnostic_after_close = observer.close_diagnostic();
    let phases = phases.borrow().clone();
    HeldRun {
        result,
        ledger,
        retained_lock,
        trace,
        holds: holds.get(),
        elapsed: elapsed.get(),
        phases,
        released_queries: peer_control.queries(),
        cancelled,
        source_before,
        source_after,
        care_before,
        care_after,
        diagnostic_before_close,
        diagnostic_after_close,
    }
}

fn report(run: &HeldRun, phase: &'static str, visit: usize, refusal: Option<Refusal>) {
    eprintln!(
        "[tower-boundary03-held] phase={phase} visit={visit} refusal={refusal:?} \
         holds={} actual_hold={:?} released_clock_queries={} kind={:?} done={} \
         remaining={} detail={:?} ledger={:?} retained_lock={} cancelled={} \
         commands={:?} mutations={:?} actor_peer_joined=true phases={:?} \
         close_before={:?} close_after={:?}",
        run.holds, run.elapsed, run.released_queries, run.result.kind, run.result.done,
        run.result.remaining_rewards, run.result.detail, run.ledger, run.retained_lock,
        run.cancelled, run.trace.commands, run.trace.mutations, run.phases,
        run.diagnostic_before_close, run.diagnostic_after_close,
    );
}

fn assert_hold(run: &HeldRun) {
    assert_eq!(run.holds, 1);
    assert!(run.elapsed.is_some_and(|elapsed| elapsed >= AGE));
    assert_eq!(
        run.phases.iter().filter(|entry|entry.0 == "selected-hold-released").count(),
        1,
    );
}

#[cfg(windows)]
async fn positive(phase: &'static str, visit: usize) {
    tokio::task::spawn_blocking(move || {
        let run = run_held(phase, visit, None);
        report(&run, phase, visit, None);
        assert_hold(&run);
        assert_eq!(
            run.result.kind,
            Kind::Completed,
            "TOWER_BOUNDARY03_AGE_ONLY_AVAILABILITY: phase={phase} visit={visit} {}",
            run.result.detail,
        );
        assert_eq!(run.result.done, 3);
        assert_eq!(run.result.remaining_rewards, 0);
        assert_eq!(
            run.ledger.as_ref().unwrap(),
            &json!({
                "sweeps":["confirmed","confirmed","confirmed"],"floors":[55,55,55],
                "debit":[1,20,20],"buys":["confirmed"],"links":1
            }),
        );
        assert!(!run.retained_lock);
        assert!(!run.cancelled);
        assert!(run.released_queries >= 1, "age-only replacement must use actual1199");
        assert_eq!(run.trace.mutations, vec![11324,11324,11321,11324]);
        assert_eq!(run.source_after.as_ref().unwrap(), &run.source_before);
        assert_eq!(run.care_after.as_ref().unwrap(), &run.care_before);
        let committed:Vec<_> = run.result.evidence.iter()
            .filter(|entry|entry["kind"] == "committed-tower-prefix")
            .map(|entry|(entry["done"].as_u64(),entry["bought"].as_u64()))
            .collect();
        assert_eq!(
            committed,
            vec![(Some(1),Some(0)),(Some(2),Some(0)),(Some(2),Some(1)),(Some(3),Some(1))],
        );
        assert!(run.trace.commands.iter().all(|command|
            matches!(command,11320|10400|20030|10300|1199|11324|11321)));
    }).await.unwrap();
}

#[cfg(windows)]
async fn negative(refusal: Refusal) {
    tokio::task::spawn_blocking(move || {
        let (phase,visit,confirmed) = if refusal == Refusal::OwnedCancel {
            ("after-read-inspection",2,0)
        } else {
            ("before-planning",3,2)
        };
        let run = run_held(phase,visit,Some(refusal));
        report(&run,phase,visit,Some(refusal));
        assert_hold(&run);
        assert_eq!(run.result.kind,Kind::Failed,"{refusal:?}");
        assert_eq!(run.result.done,confirmed,"{refusal:?}");
        assert_eq!(run.released_queries,refusal.queries(),"{refusal:?}");
        assert!(!run.result.detail.is_empty());
        let ledger = run.ledger.as_ref().unwrap();
        if refusal == Refusal::OwnedCancel {
            assert_eq!(ledger["sweeps"],json!(["attempted"]));
            assert_eq!(ledger["floors"],json!([55]));
            assert_eq!(ledger["debit"],Value::Null);
            assert_eq!(ledger["buys"],json!([]));
            assert_eq!(ledger["links"],0);
            assert!(run.retained_lock,"owned unknown cannot be cleared");
            assert_eq!(run.trace.mutations,vec![11324]);
            assert_eq!(run.result.remaining_rewards,3);
        } else {
            assert_eq!(ledger["sweeps"],json!(["confirmed","confirmed"]));
            assert_eq!(ledger["floors"],json!([55,55]));
            assert_eq!(run.trace.mutations,vec![11324,11324]);
            assert_eq!(run.result.remaining_rewards,1);
            assert!(!run.retained_lock);
            if refusal == Refusal::RoleChanged {
                assert_eq!(ledger["debit"],json!([1,20,0]));
                assert_eq!(ledger["buys"],json!(["not_sent"]));
                assert_eq!(ledger["links"],1);
            } else {
                assert_eq!(ledger["debit"],Value::Null);
                assert_eq!(ledger["buys"],json!([]));
                assert_eq!(ledger["links"],0);
            }
        }
        assert_eq!(run.cancelled,matches!(refusal,Refusal::Cancel|Refusal::OwnedCancel));
        assert_eq!(run.care_after.as_ref().unwrap(),&run.care_before);
        if refusal == Refusal::Source {
            assert_eq!(run.source_after.as_ref().unwrap().as_slice(),b"{}");
        } else {
            assert_eq!(run.source_after.as_ref().unwrap(),&run.source_before);
        }
        let committed:Vec<_> = run.result.evidence.iter()
            .filter(|entry|entry["kind"] == "committed-tower-prefix")
            .map(|entry|entry["done"].as_u64())
            .collect();
        assert_eq!(
            committed,
            if confirmed == 0 {vec![]} else {vec![Some(1),Some(2)]},
        );
        if refusal == Refusal::FailedClock {
            let original = run.diagnostic_before_close.as_ref().unwrap();
            assert_eq!(original.command,Some(1199));
            assert_eq!(original.outcome,Some("unconfirmedRead"));
            assert_eq!(original.reason,crate::transport::diagnostics::CloseReason::PeerEof);
            assert_eq!(run.diagnostic_after_close.as_ref(),Some(original));
        }
    }).await.unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_after_initial_read_age_preserves_four_committed_steps() {
    positive("after-read-inspection",1).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_before_initial_planning_age_preserves_four_committed_steps() {
    positive("before-planning",1).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_after_owned_postread_age_preserves_original_wire_and_terminal() {
    positive("after-read-inspection",2).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_before_paid_planning_age_preserves_two_confirmed_free_steps() {
    positive("before-planning",3).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_cancel_stops_before_replacement_without_losing_prefix() {
    negative(Refusal::Cancel).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_settings_drift_stops_before_replacement_without_losing_prefix() {
    negative(Refusal::Settings).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_source_drift_stops_before_replacement_without_losing_prefix() {
    negative(Refusal::Source).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_disconnect_stops_before_replacement_without_losing_prefix() {
    negative(Refusal::Disconnect).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_frozen_native_replacement_has_no_second_query() {
    negative(Refusal::Frozen).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_raw_rollback_replacement_has_no_second_query() {
    negative(Refusal::Rollback).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_new_day_replacement_has_no_second_query() {
    negative(Refusal::NewDay).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_failed_native_read_has_no_second_query_or_replay() {
    negative(Refusal::FailedClock).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_native_role_change_cannot_send_the_frozen_paid_step() {
    negative(Refusal::RoleChanged).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_cancel_after_wire_preserves_original_unknown_without_refresh() {
    negative(Refusal::OwnedCancel).await;
}
