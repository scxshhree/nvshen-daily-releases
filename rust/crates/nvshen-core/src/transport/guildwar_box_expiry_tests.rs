use super::super::{set_final_expiry_boundary, Cause, Error, FinalExpiryBoundary};
use super::{cleanup, frame, run, Fault};
use crate::{free_rewards::Kind, transport::take_buffered_packet};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct BoundaryReport {
    visits: usize,
    before: i64,
    expiry: u32,
    injected: Option<u32>,
    unbounded_guard_valid: bool,
}
fn boundary(
    report: Arc<Mutex<BoundaryReport>>,
    offset: Option<u32>,
    refuse_unsent: bool,
) -> FinalExpiryBoundary {
    Box::new(move |actor, target| {
        let before = actor
            .native_clock
            .as_ref()
            .and_then(|clock| clock.server_time())
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        let expiry = target.end_time();
        let injected = offset
            .map(|offset| {
                expiry
                    .checked_add(offset)
                    .ok_or_else(|| Error::before(Cause::ScopeChanged))
            })
            .transpose()?;
        if let Some(time) = injected {
            let mut bytes = frame(1199, json!({"time":time}));
            while let Some(packet) =
                take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence)
                    .map_err(|failure| Error::before(failure.cause))?
            {
                actor
                    .remember(packet)
                    .map_err(|failure| Error::before(failure.cause))?;
            }
        }
        let unbounded = actor
            .guildbox_guard(target.admission(), &CancellationToken::new(), false)
            .is_ok();
        if refuse_unsent {
            let db = rusqlite::Connection::open(target.admission().journal_path())
                .map_err(|_| Error::before(Cause::ScopeChanged))?;
            db.execute_batch(
                "CREATE TRIGGER refuse_expiry_unsent BEFORE UPDATE OF state
                ON guildwar_box_receipts WHEN NEW.state='not_sent'
                BEGIN SELECT RAISE(ABORT,'fixture final-expiry not-sent failure'); END;",
            )
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        }
        let mut observed = report
            .lock()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        observed.visits += 1;
        observed.before = before;
        observed.expiry = expiry;
        observed.injected = injected;
        observed.unbounded_guard_valid = unbounded;
        Ok(())
    })
}

#[tokio::test]
async fn exact_or_later_expiry_after_final_read_is_unsent_with_original_window_retained() {
    for offset in [0, 1] {
        let report = Arc::new(Mutex::new(BoundaryReport::default()));
        set_final_expiry_boundary(Some(boundary(report.clone(), Some(offset), false)));
        let observed = run(Fault::None).await;
        set_final_expiry_boundary(None);
        cleanup(&observed);
        let report = report.lock().unwrap();
        assert_eq!(report.visits, 1);
        assert!(report.before < i64::from(report.expiry));
        assert_eq!(report.injected, report.expiry.checked_add(offset));
        assert!(report.unbounded_guard_valid);
        assert_eq!(observed.summary.kind, Kind::Failed);
        assert_eq!(observed.summary.done, 0);
        assert!(!observed.report.commands.contains(&24221));
        let db = rusqlite::Connection::open(observed.path.path().join("free-rewards-v1.sqlite3"))
            .unwrap();
        let (state, after, cycle): (String, String, String) = db
            .query_row(
                "SELECT state,after_json,cycle FROM guildwar_box_receipts",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, "not_sent");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&after).unwrap()["notSent"],
            true
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&cycle).unwrap(),
            json!(["guildwar-box", [3, "ns_300"], report.expiry])
        );
    }
}

#[tokio::test]
async fn final_expiry_not_sent_save_failure_retains_attempted_without_claim_or_replay() {
    let report = Arc::new(Mutex::new(BoundaryReport::default()));
    set_final_expiry_boundary(Some(boundary(report.clone(), Some(0), true)));
    let observed = run(Fault::None).await;
    set_final_expiry_boundary(None);
    cleanup(&observed);
    let report = report.lock().unwrap();
    assert_eq!(report.visits, 1);
    assert!(report.before < i64::from(report.expiry));
    assert_eq!(report.injected, Some(report.expiry));
    assert!(report.unbounded_guard_valid);
    assert_eq!(observed.summary.kind, Kind::Failed);
    assert_eq!(observed.summary.done, 0);
    assert!(observed.summary.detail.contains("not-sent receipt failed"));
    assert!(!observed.report.commands.contains(&24221));
    let db =
        rusqlite::Connection::open(observed.path.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (state, after): (String, Option<String>) = db
        .query_row(
            "SELECT state,after_json FROM guildwar_box_receipts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "attempted");
    assert_eq!(after, None);
}

#[tokio::test]
async fn unchanged_exact_final_boundary_preserves_the_original_single_claim_and_receipt() {
    let report = Arc::new(Mutex::new(BoundaryReport::default()));
    set_final_expiry_boundary(Some(boundary(report.clone(), None, false)));
    let observed = run(Fault::None).await;
    set_final_expiry_boundary(None);
    cleanup(&observed);
    let report = report.lock().unwrap();
    assert_eq!(report.visits, 1);
    assert!(report.before < i64::from(report.expiry));
    assert_eq!(report.injected, None);
    assert!(report.unbounded_guard_valid);
    assert_eq!(
        observed.summary.kind,
        Kind::Completed,
        "{}",
        observed.summary.detail
    );
    assert_eq!(observed.summary.done, 1);
    assert_eq!(
        observed
            .report
            .commands
            .iter()
            .filter(|command| **command == 24221)
            .count(),
        1
    );
    let db =
        rusqlite::Connection::open(observed.path.path().join("free-rewards-v1.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM guildwar_box_receipts", [], |row| row
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "confirmed"
    );
}
