//! Real post-reservation age, unchanged quotes, and no recovery after handoff.
use super::*;
use crate::transport::{
    reservation04_testing,
    tower_sweep_tests::{
        boundary03_fixture,
        reservation04_fixture::{self, ClockReply},
    },
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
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
    QuotaExcursion,
    DailyExcursion,
    WalletExcursion,
    CombatExcursion,
    BeforeWireAge,
    SweepBeforeWireAge,
    UnknownBuy,
    CorruptQuote,
}

impl Refusal {
    fn reply(self) -> ClockReply {
        match self {
            Self::Frozen => ClockReply::Frozen,
            Self::Rollback => ClockReply::Rollback,
            Self::NewDay => ClockReply::NewDay,
            Self::FailedClock => ClockReply::Failed,
            Self::RoleChanged => ClockReply::RoleChanged,
            Self::QuotaExcursion => ClockReply::QuotaExcursion,
            Self::DailyExcursion => ClockReply::DailyExcursion,
            Self::WalletExcursion => ClockReply::WalletExcursion,
            Self::CombatExcursion => ClockReply::CombatExcursion,
            _ => ClockReply::Advancing,
        }
    }

    fn queries(self) -> usize {
        usize::from(matches!(
            self,
            Self::Frozen | Self::Rollback | Self::NewDay | Self::FailedClock
                | Self::RoleChanged | Self::QuotaExcursion | Self::DailyExcursion
                | Self::WalletExcursion | Self::CombatExcursion | Self::UnknownBuy
        ))
    }
}

fn immutable_rows(path: &Path) -> Result<Value, String> {
    let db = rusqlite::Connection::open_with_flags(
        path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).map_err(|error| error.to_string())?;
    let exists = |table: &str| -> Result<bool, String> {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [table], |row| row.get(0),
        ).map_err(|error| error.to_string())
    };
    let mut output = json!({"sweeps":[],"buys":[],"links":[],"entries":[]});
    for (key, table, sql) in [
        ("sweeps", "tower_sweeps", "SELECT id,quote_json,state FROM tower_sweeps ORDER BY rowid"),
        ("buys", "tower_first_buys", "SELECT id,quote_json,state FROM tower_first_buys ORDER BY rowid"),
    ] {
        if exists(table)? {
            let mut statement = db.prepare(sql).map_err(|error| error.to_string())?;
            let rows = statement.query_map([], |row| {
                Ok(json!({
                    "id":row.get::<_,String>(0)?,
                    "quote":row.get::<_,String>(1)?,
                    "state":row.get::<_,String>(2)?,
                }))
            }).map_err(|error| error.to_string())?;
            output[key] = json!(rows.collect::<Result<Vec<_>,_>>()
                .map_err(|error| error.to_string())?);
        }
    }
    if exists("tower_funding_links")? {
        let mut statement = db.prepare(
            "SELECT action_id,debit_id,identity,day,quote_sha256,policy_sha256,amount
             FROM tower_funding_links ORDER BY rowid",
        ).map_err(|error| error.to_string())?;
        let rows = statement.query_map([], |row| {
            Ok(json!([
                row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,
                row.get::<_,i64>(3)?,row.get::<_,String>(4)?,row.get::<_,String>(5)?,
                row.get::<_,i64>(6)?,
            ]))
        }).map_err(|error| error.to_string())?;
        output["links"] = json!(rows.collect::<Result<Vec<_>,_>>()
            .map_err(|error| error.to_string())?);
    }
    if exists("entries")? {
        let mut statement = db.prepare(
            "SELECT id,identity,day,category,reserved,created FROM entries ORDER BY rowid",
        ).map_err(|error| error.to_string())?;
        let rows = statement.query_map([], |row| {
            Ok(json!([
                row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,i64>(2)?,
                row.get::<_,String>(3)?,row.get::<_,i64>(4)?,row.get::<_,i64>(5)?,
            ]))
        }).map_err(|error| error.to_string())?;
        output["entries"] = json!(rows.collect::<Result<Vec<_>,_>>()
            .map_err(|error| error.to_string())?);
    }
    Ok(output)
}

fn apply_refusal(
    refusal: Option<Refusal>,
    source: &Path,
    destination: &Path,
    revision: Option<&str>,
    cancel: &CancellationToken,
    stop: &CancellationToken,
) -> Result<(), String> {
    match refusal {
        Some(Refusal::Cancel) => cancel.cancel(),
        Some(Refusal::Disconnect) => stop.cancel(),
        Some(Refusal::Settings) => {
            crate::settings::Store::new(destination.join("settings.protected"))
                .inject_external_change_for_test(revision,|document| {
                    document["care"]["spending"]["reserve"]=json!(1001);
                })?;
        }
        Some(Refusal::Source) => {
            std::fs::write(source.join("task_params.json"), b"{}")
                .map_err(|error| error.to_string())?;
        }
        Some(Refusal::CorruptQuote) => {
            let db = rusqlite::Connection::open(source.join("diamond_spending.sqlite3"))
                .map_err(|error| error.to_string())?;
            if db.execute(
                "UPDATE tower_first_buys SET quote_json='{}' WHERE state='reserved'", [],
            ).map_err(|error| error.to_string())? != 1 {
                return Err("selected reserved quote must exist before corruption".into());
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Default)]
struct HoldState {
    elapsed: Option<Duration>,
    reserved: Option<Result<Value, String>>,
    refusal_result: Option<Result<(), String>>,
}

struct HeldRun {
    result: ResultSummary,
    ledger: Result<Value, String>,
    immutable: Result<Value, String>,
    retained_lock: bool,
    trace: crate::transport::tower_sweep_tests::Trace,
    holds: usize,
    hold: HoldState,
    phases: Vec<(&'static str, Duration)>,
    released_queries: usize,
    first_wire_queries: Option<usize>,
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
    let (harness, peer_control) = runtime.block_on(reservation04_fixture::new());
    let source_before = std::fs::read(harness.source.path().join("task_params.json")).unwrap();
    let care_before = std::fs::read(harness.source.path().join("unattended_settings.json")).unwrap();
    let source: PathBuf = harness.source.path().into();
    let destination: PathBuf = harness.destination.path().into();
    let revision = harness.revision.clone();
    let cancel = harness.cancel.clone();
    let seen = Arc::new(AtomicUsize::new(0));
    let visits = Arc::clone(&seen);
    let held = Arc::new(AtomicUsize::new(0));
    let holds = Arc::clone(&held);
    let state = Arc::new(Mutex::new(HoldState::default()));
    let retained_state = Arc::clone(&state);
    let control = Arc::clone(&peer_control);
    let on_phase = Arc::new(move |label: &'static str, stop: &CancellationToken| {
        if label != phase || visits.fetch_add(1, Ordering::SeqCst) + 1 != visit {
            return;
        }
        if holds.fetch_add(1, Ordering::SeqCst) != 0 {
            return;
        }
        let reserved = immutable_rows(&source.join("diamond_spending.sqlite3"));
        let at = Instant::now();
        std::thread::sleep(AGE);
        let elapsed = at.elapsed();
        control.release(
            refusal.map_or(ClockReply::Advancing, Refusal::reply),
            refusal == Some(Refusal::UnknownBuy),
        );
        let refusal_result = apply_refusal(
            refusal, &source, &destination, revision.as_deref(), &cancel, stop,
        );
        *retained_state.lock().unwrap() = HoldState {
            elapsed: Some(elapsed), reserved: Some(reserved),
            refusal_result: Some(refusal_result),
        };
    });
    let native_phase = Arc::clone(&on_phase);
    let native = reservation04_testing::install(
        harness.session.scope_nonce(), move |label, stop| native_phase(label, stop),
    );
    let phases = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&phases);
    let started = Instant::now();
    let engine_cancel = harness.cancel.clone();
    let engine_hook = clock_boundary_testing::install(move |label| {
        recorded.borrow_mut().push((label, started.elapsed()));
        on_phase(label, &engine_cancel);
    });
    let result = runtime.block_on(engine(&harness).run());
    let ledger = boundary03_fixture::ledger(&harness);
    let immutable = immutable_rows(&harness.source.path().join("diamond_spending.sqlite3"));
    let retained_lock = harness.lock_exists();
    let source_after = std::fs::read(harness.source.path().join("task_params.json"));
    let care_after = std::fs::read(harness.source.path().join("unattended_settings.json"));
    let diagnostic_before_close = harness.session.close_diagnostic();
    let observer = harness.session.observer();
    let cancelled = harness.cancel.is_cancelled();
    drop(engine_hook);
    drop(native);
    let trace = runtime.block_on(harness.finish());
    let diagnostic_after_close = observer.close_diagnostic();
    let hold = match Arc::try_unwrap(state) {
        Ok(state) => state.into_inner().unwrap(),
        Err(_) => panic!("Tower04 callback must be released before completed cleanup"),
    };
    let phases = phases.borrow().clone();
    HeldRun {
        result, ledger, immutable, retained_lock, trace, hold, phases,
        holds: held.load(Ordering::SeqCst),
        released_queries: peer_control.queries(), cancelled,
        first_wire_queries: peer_control.first_wire_queries(),
        source_before, source_after, care_before, care_after,
        diagnostic_before_close, diagnostic_after_close,
    }
}

fn report(run: &HeldRun, phase: &'static str, visit: usize, refusal: Option<Refusal>) {
    eprintln!(
        "[tower-reservation04-held] phase={phase} visit={visit} refusal={refusal:?} \
         holds={} actual_hold={:?} reserved_before={:?} refusal_action={:?} \
         released_clock_queries={} first_wire_queries={:?} kind={:?} done={} remaining={} detail={:?} \
         ledger={:?} immutable_after={:?} retained_lock={} cancelled={} \
         commands={:?} mutations={:?} actor_peer_joined=true phases={:?} \
         close_before={:?} close_after={:?}",
        run.holds, run.hold.elapsed, run.hold.reserved, run.hold.refusal_result,
        run.released_queries, run.first_wire_queries, run.result.kind, run.result.done,
        run.result.remaining_rewards, run.result.detail, run.ledger, run.immutable,
        run.retained_lock, run.cancelled, run.trace.commands, run.trace.mutations,
        run.phases, run.diagnostic_before_close, run.diagnostic_after_close,
    );
}

fn assert_hold(run: &HeldRun, phase: &'static str, visit: usize) {
    assert_eq!(run.holds, 1);
    assert!(run.hold.elapsed.is_some_and(|elapsed| elapsed >= AGE));
    assert!(run.hold.refusal_result.as_ref().unwrap().is_ok());
    let before = run.hold.reserved.as_ref().unwrap().as_ref().unwrap();
    let key = if phase.contains("buy") { "buys" } else { "sweeps" };
    let selected = before[key].as_array().unwrap().last().unwrap();
    assert_eq!(
        selected["state"],
        if phase.contains("before-wire") { "attempted" } else { "reserved" },
    );
    let quote: Value = serde_json::from_str(selected["quote"].as_str().unwrap()).unwrap();
    assert_eq!(quote["rid"], 7);
    assert_eq!(quote["server"], "ns_300");
    if key == "sweeps" {
        assert_eq!(quote["floor"], 55);
        assert_eq!(before["sweeps"].as_array().unwrap().len(), visit);
    } else {
        assert_eq!(before["sweeps"].as_array().unwrap().len(), 2);
        assert_eq!(before["buys"].as_array().unwrap().len(), 1);
        assert_eq!(before["links"].as_array().unwrap().len(), 1);
        assert_eq!(before["entries"].as_array().unwrap().len(), 1);
    }
}

fn assert_original_rows(run: &HeldRun) {
    let before = run.hold.reserved.as_ref().unwrap().as_ref().unwrap();
    let after = run.immutable.as_ref().unwrap();
    for key in ["sweeps", "buys"] {
        for original in before[key].as_array().unwrap() {
            let same = after[key].as_array().unwrap().iter()
                .find(|row| row["id"] == original["id"]).unwrap();
            assert_eq!(same["quote"], original["quote"], "same reserved quote: {key}");
        }
    }
    for key in ["links", "entries"] {
        for original in before[key].as_array().unwrap() {
            assert!(after[key].as_array().unwrap().contains(original), "same original {key}");
        }
    }
}

fn assert_prefix(run: &HeldRun, expected: &[(u64, u64)]) {
    let committed: Vec<_> = run.result.evidence.iter()
        .filter(|entry| entry["kind"] == "committed-tower-prefix")
        .map(|entry| (entry["done"].as_u64().unwrap(), entry["bought"].as_u64().unwrap()))
        .collect();
    assert_eq!(committed.as_slice(), expected);
}

#[cfg(windows)]
async fn positive(phase: &'static str, visit: usize) {
    tokio::task::spawn_blocking(move || {
        let run = run_held(phase, visit, None);
        report(&run, phase, visit, None);
        assert_hold(&run, phase, visit);
        assert_eq!(
            run.result.kind, Kind::Completed,
            "TOWER_RESERVATION04_AGE_ONLY_AVAILABILITY: phase={phase} visit={visit} {}",
            run.result.detail,
        );
        assert_eq!(run.result.done, 3);
        assert_eq!(run.result.remaining_rewards, 0);
        assert_eq!(
            run.ledger.as_ref().unwrap(),
            &json!({
                "sweeps":["confirmed","confirmed","confirmed"], "floors":[55,55,55],
                "debit":[1,20,20], "buys":["confirmed"], "links":1,
            }),
        );
        assert_original_rows(&run);
        assert!(!run.retained_lock);
        assert!(!run.cancelled);
        assert!(run.released_queries >= 1, "settled age-only replacement must use actual1199");
        assert!(
            run.first_wire_queries.is_some_and(|queries| queries >= 1),
            "the replacement1199 must precede the next real mutation",
        );
        assert_eq!(run.trace.mutations, vec![11324,11324,11321,11324]);
        assert_prefix(&run, &[(1,0),(2,0),(2,1),(3,1)]);
        assert_eq!(run.source_after.as_ref().unwrap(), &run.source_before);
        assert_eq!(run.care_after.as_ref().unwrap(), &run.care_before);
        assert!(run.trace.commands.iter().all(|command|
            matches!(command, 11320|10400|20030|10300|1199|11324|11321)));
    }).await.unwrap();
}

#[cfg(windows)]
async fn negative(refusal: Refusal) {
    tokio::task::spawn_blocking(move || {
        let phase = match refusal {
            Refusal::BeforeWireAge => "buy-before-wire-admission",
            Refusal::SweepBeforeWireAge => "sweep-before-wire-admission",
            _ => "buy-native-before-admission",
        };
        let run = run_held(phase, 1, Some(refusal));
        report(&run, phase, 1, Some(refusal));
        assert_hold(&run, phase, 1);
        assert_eq!(run.result.kind, Kind::Failed, "{refusal:?}");
        assert_eq!(run.released_queries, refusal.queries(), "{refusal:?}");
        assert_eq!(
            run.first_wire_queries,
            if refusal == Refusal::UnknownBuy {Some(1)} else {None},
            "no other negative may send after its selected hold: {refusal:?}",
        );
        assert!(!run.result.detail.is_empty());
        let ledger = run.ledger.as_ref().unwrap();
        if refusal == Refusal::SweepBeforeWireAge {
            assert_eq!(run.result.done, 0);
            assert_eq!(run.result.remaining_rewards, 3);
            assert_eq!(ledger, &json!({
                "sweeps":["not_sent"], "floors":[55], "debit":null, "buys":[], "links":0,
            }));
            assert!(run.trace.mutations.is_empty());
            assert!(!run.retained_lock);
            assert_prefix(&run, &[]);
        } else {
            assert_eq!(run.result.done, 2);
            assert_eq!(run.result.remaining_rewards, 1);
            assert_eq!(ledger["sweeps"], json!(["confirmed","confirmed"]));
            assert_eq!(ledger["floors"], json!([55,55]));
            assert_eq!(ledger["debit"], json!([1,20,0]));
            assert_eq!(ledger["links"], 1);
            assert_prefix(&run, &[(1,0),(2,0)]);
            if refusal == Refusal::UnknownBuy {
                assert_eq!(ledger["buys"], json!(["attempted"]));
                assert!(run.retained_lock);
                assert_eq!(run.trace.mutations, vec![11324,11324,11321]);
            } else if refusal == Refusal::CorruptQuote {
                assert_eq!(ledger["buys"], json!(["reserved"]));
                assert!(run.retained_lock);
                assert_eq!(run.trace.mutations, vec![11324,11324]);
            } else {
                assert_eq!(ledger["buys"], json!(["not_sent"]));
                assert!(!run.retained_lock);
                assert_eq!(run.trace.mutations, vec![11324,11324]);
            }
        }
        assert_eq!(run.cancelled, refusal == Refusal::Cancel);
        assert_eq!(run.care_after.as_ref().unwrap(), &run.care_before);
        if refusal == Refusal::Source {
            assert_eq!(run.source_after.as_ref().unwrap().as_slice(), b"{}");
        } else {
            assert_eq!(run.source_after.as_ref().unwrap(), &run.source_before);
        }
        if refusal == Refusal::CorruptQuote {
            let before = run.hold.reserved.as_ref().unwrap().as_ref().unwrap();
            let after = run.immutable.as_ref().unwrap();
            assert_eq!(after["buys"][0]["id"], before["buys"][0]["id"]);
            assert_eq!(after["buys"][0]["quote"], "{}");
            assert_eq!(after["links"], before["links"]);
            assert_eq!(after["entries"], before["entries"]);
            assert_eq!(after["sweeps"], before["sweeps"]);
        } else {
            assert_original_rows(&run);
        }
        if matches!(refusal, Refusal::FailedClock | Refusal::UnknownBuy) {
            let original = run.diagnostic_before_close.as_ref().unwrap();
            assert_eq!(original.command, Some(if refusal == Refusal::FailedClock {1199} else {11321}));
            assert_eq!(original.outcome, Some(if refusal == Refusal::FailedClock {
                "unconfirmedRead"
            } else {
                "unknownWrite"
            }));
            assert_eq!(original.reason, crate::transport::diagnostics::CloseReason::PeerEof);
            assert_eq!(run.diagnostic_after_close.as_ref(), Some(original));
        }
    }).await.unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_first_free_reserved_age_keeps_original_quote() {
    positive("sweep-native-before-admission",1).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_second_free_reserved_age_keeps_original_prefix() {
    positive("sweep-native-before-admission",2).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_paid_reserved_age_keeps_original_twenty_link() {
    positive("buy-native-before-admission",1).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_after_paid_reservation_age_keeps_same_funding_and_quote() {
    positive("after-buy-reserve",1).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_cancel_at_reserved_boundary_has_no_replacement() {
    negative(Refusal::Cancel).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_settings_drift_at_reserved_boundary_has_no_replacement() {
    negative(Refusal::Settings).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_source_drift_at_reserved_boundary_has_no_replacement() {
    negative(Refusal::Source).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_disconnect_at_reserved_boundary_has_no_replacement() {
    negative(Refusal::Disconnect).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_frozen_replacement_keeps_original_unsent_debit() {
    negative(Refusal::Frozen).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_rollback_replacement_keeps_original_unsent_debit() {
    negative(Refusal::Rollback).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_new_day_replacement_keeps_original_unsent_debit() {
    negative(Refusal::NewDay).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_failed_clock_keeps_first_eof_diagnostic_and_no_replay() {
    negative(Refusal::FailedClock).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_native_role_drift_cannot_send_reserved_buy() {
    negative(Refusal::RoleChanged).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_quota_excursion_restore_cannot_replan_reserved_buy() {
    negative(Refusal::QuotaExcursion).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_daily_excursion_restore_cannot_replan_reserved_buy() {
    negative(Refusal::DailyExcursion).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_wallet_excursion_restore_cannot_rebase_reserved_buy() {
    negative(Refusal::WalletExcursion).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_combat_excursion_restore_cannot_rebase_reserved_buy() {
    negative(Refusal::CombatExcursion).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_prepared_paid_wire_age_has_no_refresh_or_retry() {
    negative(Refusal::BeforeWireAge).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_prepared_free_wire_age_has_no_refresh_or_retry() {
    negative(Refusal::SweepBeforeWireAge).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_unknown_paid_wire_keeps_original_pending_and_lock() {
    negative(Refusal::UnknownBuy).await;
}

#[cfg(windows)]
#[tokio::test]
async fn tower_reservation04_corrupt_reserved_quote_remains_fenced_without_refresh() {
    negative(Refusal::CorruptQuote).await;
}
