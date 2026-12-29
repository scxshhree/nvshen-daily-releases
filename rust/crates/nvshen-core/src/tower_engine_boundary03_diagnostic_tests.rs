//! A new traced run; the original twelve tests and failed result stay unchanged.
use super::*;
use std::{cell::RefCell, rc::Rc, time::Instant};

fn retained_rows(harness: &Harness) -> Result<Value, String> {
    let path = harness.source.path().join("diamond_spending.sqlite3");
    if !path.exists() {
        return Ok(json!({"sweeps":[],"debit":null,"links":0}));
    }
    let db = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|error| error.to_string())?;
    let exists = |name: &str| -> Result<bool, String> {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [name],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())
    };
    let sweeps = if exists("tower_sweeps")? {
        let mut query = db
            .prepare("SELECT state FROM tower_sweeps ORDER BY rowid")
            .map_err(|error| error.to_string())?;
        let values = query
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?;
        values
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    } else {
        Vec::new()
    };
    let debit = if exists("entries")? {
        Some(
            db.query_row(
                "SELECT COUNT(*),COALESCE(SUM(reserved),0),COALESCE(SUM(spent),0) FROM entries",
                [],
                |row| {
                    Ok((
                        row.get::<_, u32>(0)?,
                        row.get::<_, u32>(1)?,
                        row.get::<_, u32>(2)?,
                    ))
                },
            )
            .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let links: u32 = if exists("tower_funding_links")? {
        db.query_row("SELECT COUNT(*) FROM tower_funding_links", [], |row| row.get(0))
            .map_err(|error| error.to_string())?
    } else {
        0
    };
    Ok(json!({"sweeps":sweeps,"debit":debit,"links":links}))
}

#[cfg(windows)]
#[tokio::test]
async fn tower_boundary03_diagnostic_four_steps_keep_original_checks_and_cleanup() {
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Handle::current();
        let harness = runtime.block_on(Harness::new(Case::Success, Some(row()), State::default()));
        let source_before = std::fs::read(harness.source.path().join("task_params.json")).unwrap();
        let care_before =
            std::fs::read(harness.source.path().join("unattended_settings.json")).unwrap();
        let phases = Rc::new(RefCell::new(Vec::new()));
        let recorded = Rc::clone(&phases);
        let started = Instant::now();
        let installed = clock_boundary_testing::install(move |label| {
            recorded.borrow_mut().push((label, started.elapsed()));
        });
        let result = runtime.block_on(engine(&harness).run());
        let ledger = retained_rows(&harness);
        let retained_lock = harness.lock_exists();
        let source_after = std::fs::read(harness.source.path().join("task_params.json"));
        let care_after = std::fs::read(harness.source.path().join("unattended_settings.json"));
        let trace = runtime.block_on(harness.finish());
        drop(installed);
        let phases = phases.borrow().clone();
        eprintln!(
            "[tower-boundary03-diagnostic] kind={:?} done={} remaining={} detail={:?} \
             ledger={ledger:?} retained_lock={retained_lock} commands={:?} mutations={:?} \
             actor_peer_joined=true phases={phases:?}",
            result.kind, result.done, result.remaining_rewards, result.detail,
            trace.commands, trace.mutations,
        );
        assert_eq!(
            result.kind,
            Kind::Completed,
            "TOWER_BOUNDARY03_DIAGNOSTIC: new traced run failed after actor/peer cleanup: {}",
            result.detail,
        );
        assert_eq!(result.done, 3);
        assert_eq!(result.remaining_rewards, 0);
        assert_eq!(
            ledger.unwrap(),
            json!({"sweeps":["confirmed","confirmed","confirmed"],"debit":[1,20,20],"links":1}),
        );
        assert!(!retained_lock);
        assert_eq!(trace.mutations, vec![11324, 11324, 11321, 11324]);
        assert_eq!(source_after.unwrap(), source_before);
        assert_eq!(care_after.unwrap(), care_before);
        let committed: Vec<_> = result
            .evidence
            .iter()
            .filter(|entry| entry["kind"] == "committed-tower-prefix")
            .map(|entry| (entry["done"].as_u64(), entry["bought"].as_u64()))
            .collect();
        assert_eq!(
            committed,
            vec![(Some(1),Some(0)),(Some(2),Some(0)),(Some(2),Some(1)),(Some(3),Some(1))],
        );
        assert!(phases.iter().any(|entry| entry.0 == "after-sweep-commit"));
        assert!(phases.iter().any(|entry| entry.0 == "after-buy-commit"));
    })
    .await
    .unwrap();
}
