use super::super::set_final_date_boundary;
use super::*;
use crate::receipts::hotel_date::set_final_date_durable_boundary;
use std::sync::Mutex;

type RunRow = (
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
);
type StepRow = (String, i64, String, String, Option<String>, i64, i64);

#[derive(Clone, Debug, PartialEq)]
struct Storage {
    runs: Vec<RunRow>,
    steps: Vec<StepRow>,
}
fn storage(path: &std::path::Path) -> Storage {
    let db = rusqlite::Connection::open(path).unwrap();
    let mut runs = db
        .prepare(
            "SELECT id,identity,cycle,day,state,target_json,prefix_json,after_json,created,updated
        FROM hotel_date_runs ORDER BY id",
        )
        .unwrap();
    let runs = runs
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<RunRow>, _>>()
        .unwrap();
    let mut steps = db
        .prepare(
            "SELECT run_id,idx,state,before_json,after_json,created,updated
        FROM hotel_date_steps ORDER BY run_id,idx",
        )
        .unwrap();
    let steps = steps
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<StepRow>, _>>()
        .unwrap();
    Storage { runs, steps }
}
#[derive(Clone)]
struct PrefixSnapshot {
    identity: String,
    run_id: String,
    prefix: Vec<Value>,
    bytes: Vec<u8>,
    stored: Storage,
}
fn snapshot(path: &std::path::Path) -> PrefixSnapshot {
    let stored = storage(path);
    assert_eq!(stored.runs.len(), 1);
    let run = &stored.runs[0];
    let prefix: Vec<Value> = serde_json::from_str(&run.6).unwrap();
    PrefixSnapshot {
        identity: run.1.clone(),
        run_id: run.0.clone(),
        prefix,
        bytes: std::fs::read(path).unwrap(),
        stored,
    }
}
fn final_wait(run: &Run) -> u64 {
    run.summary
        .evidence
        .iter()
        .filter_map(|value| value["receiptWaits"].as_array())
        .flatten()
        .filter(|value| value["stage"] == "final-handoff")
        .filter_map(|value| value["elapsedMillis"].as_u64())
        .max()
        .unwrap_or(0)
}

#[tokio::test]
async fn final_receipt_drift_never_sends_or_rewrites_the_changed_tuple() {
    for prefix in [0usize, 1, 2] {
        for drift in [
            "run-target",
            "run-delete",
            "run-terminal",
            "foreign-identity",
            "step-before",
            "step-delete",
            "step-terminal",
            "prefix",
        ] {
            let changed = Arc::new(Mutex::new(None));
            let captured = changed.clone();
            set_final_date_durable_boundary(Some(Box::new(move |target| {
                let path = target.admission().journal_path();
                if parsed_prefix(path) != prefix {
                    return Ok(());
                }
                let db = rusqlite::Connection::open(path)
                    .map_err(|error| error.to_string())?;
                let id: String = db
                    .query_row("SELECT id FROM hotel_date_runs", [], |row| row.get(0))
                    .map_err(|error| error.to_string())?;
                match drift {
                    "run-target" => {
                        let raw: String = db
                            .query_row("SELECT target_json FROM hotel_date_runs", [], |row| {
                                row.get(0)
                            })
                            .map_err(|error| error.to_string())?;
                        let mut target: Value =
                            serde_json::from_str(&raw).map_err(|error| error.to_string())?;
                        target["repeatIndex"] = json!(999);
                        db.execute(
                            "UPDATE hotel_date_runs SET target_json=?",
                            [target.to_string()],
                        )
                        .map_err(|error| error.to_string())?;
                    }
                    "run-delete" => {
                        db.execute("DELETE FROM hotel_date_steps WHERE run_id=?", [&id])
                            .map_err(|error| error.to_string())?;
                        db.execute("DELETE FROM hotel_date_runs WHERE id=?", [&id])
                            .map_err(|error| error.to_string())?;
                    }
                    "run-terminal" => {
                        db.execute_batch("UPDATE hotel_date_runs SET state='confirmed',after_json='{\"external\":true}'")
                            .map_err(|error|error.to_string())?;
                    }
                    "foreign-identity" => {
                        db.execute("UPDATE hotel_date_runs SET identity=?", ["b".repeat(64)])
                            .map_err(|error| error.to_string())?;
                    }
                    "step-before" => {
                        db.execute("UPDATE hotel_date_steps SET before_json='{\"external\":true}' WHERE run_id=? AND idx=?",
                            rusqlite::params![id,prefix as i64]).map_err(|error|error.to_string())?;
                    }
                    "step-delete" => {
                        db.execute(
                            "DELETE FROM hotel_date_steps WHERE run_id=? AND idx=?",
                            rusqlite::params![id, prefix as i64],
                        )
                        .map_err(|error| error.to_string())?;
                    }
                    "step-terminal" => {
                        db.execute("UPDATE hotel_date_steps SET state='not_sent',after_json='{\"external\":true}'
                            WHERE run_id=? AND idx=?",rusqlite::params![id,prefix as i64]).map_err(|error|error.to_string())?;
                    }
                    _ => {
                        db.execute_batch(
                            "UPDATE hotel_date_runs SET prefix_json='[{\"external\":true}]'",
                        )
                        .map_err(|error| error.to_string())?;
                    }
                }
                drop(db);
                *captured.lock().unwrap() = Some(storage(path));
                Ok(())
            })));
            let observed = run(json!({"times":1}), Fault::None, 5).await;
            set_final_date_durable_boundary(None);
            cleanup(&observed);
            assert_eq!(observed.summary.kind, Kind::Failed, "{prefix} {drift}");
            assert_eq!(observed.summary.done, 0);
            assert_eq!(writes(&observed, 11023), usize::from(prefix > 0));
            assert_eq!(writes(&observed, 11024), prefix.saturating_sub(1));
            assert_eq!(known_nodes(&observed), prefix.saturating_sub(1));
            let changed = changed
                .lock()
                .unwrap()
                .take()
                .expect("The exact post-check read was not reached");
            assert_eq!(
                storage(&observed.path.path().join("free-rewards-v1.sqlite3")),
                changed,
                "Refusal must not repair/delete/relabel external receipt changes: {prefix} {drift}"
            );
        }
    }
}

#[derive(Clone)]
struct WaitInputs {
    source: std::path::PathBuf,
    store: Store,
    revision: Option<String>,
    cancel: CancellationToken,
    peer: Arc<std::net::TcpStream>,
}
#[derive(Default)]
struct WaitReport {
    before: usize,
    after: usize,
    mutated: bool,
    joined: bool,
    native_sent: bool,
}
fn parsed_prefix(path: &std::path::Path) -> usize {
    let db = rusqlite::Connection::open(path).unwrap();
    let prefix: String = db
        .query_row("SELECT prefix_json FROM hotel_date_runs", [], |row| {
            row.get(0)
        })
        .unwrap();
    serde_json::from_str::<Vec<Value>>(&prefix).unwrap().len()
}

fn send_native(peer: &std::net::TcpStream, raw: &[u8]) {
    let mut peer = peer.try_clone().unwrap();
    let mut sent = 0;
    let started = std::time::Instant::now();
    while sent < raw.len() {
        match std::io::Write::write(&mut peer, &raw[sent..]) {
            Ok(0) => panic!("Native boundary peer closed before the final SQL wait ended"),
            Ok(count) => sent += count,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(started.elapsed() < WAIT);
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("Native boundary write failed: {error}"),
        }
    }
}

async fn waited_boundary(drift: &'static str, prefix: usize) -> (Run, Arc<Mutex<WaitReport>>) {
    let inputs = Arc::new(Mutex::new(None));
    let saved = inputs.clone();
    set_date_response_boundary(Some(Box::new(move |command, reads, control, _, peer| {
        if command == 11027 && reads == 2 {
            *saved.lock().unwrap() = Some(WaitInputs {
                source: control.source.clone(),
                store: control.store.clone(),
                revision: control.revision.clone(),
                cancel: control.cancel.clone(),
                peer: Arc::new(peer.try_clone().unwrap()),
            });
        }
        Ok(())
    })));
    let report = Arc::new(Mutex::new(WaitReport::default()));
    let workers = Arc::new(Mutex::new(None::<std::thread::JoinHandle<()>>));
    let recorded = report.clone();
    let pending = workers.clone();
    set_final_date_durable_boundary(Some(Box::new(move |target| {
        let path = target.admission().journal_path();
        if parsed_prefix(path) != prefix {
            return Ok(());
        }
        if recorded.lock().unwrap().before == 1 && pending.lock().unwrap().is_none() {
            let input: WaitInputs = inputs
                .lock()
                .unwrap()
                .clone()
                .expect("Final network refresh must precede final SQL");
            let raw = match drift {
                "role" => frame(
                    10301,
                    json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80}),
                ),
                "day" => frame(1199, json!({"time":NOW+86400})),
                "rollback" => frame(1199, json!({"time":NOW-20})),
                "roster" => frame(
                    11025,
                    json!({"sort_type":0,"num":1000,"buy_num":0,
                    "partners":[{"partner_id":42,"bid":10503}]}),
                ),
                "quota" => frame(
                    11027,
                    json!({"partner_id":10512,"plot_num":3,"max_times":5}),
                ),
                "history" => frame(
                    11024,
                    json!({"code":1,"msg":"","add_point":100,"total_point":100,"rewards":[]}),
                ),
                _ => Vec::new(),
            };
            let path = path.to_path_buf();
            let report = recorded.clone();
            let (ready, locked) = std::sync::mpsc::channel();
            *pending.lock().unwrap() = Some(std::thread::spawn(move || {
                let db = rusqlite::Connection::open(path).unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                ready.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(150));
                match drift {
                    "source" => {
                        let mut raw = std::fs::read(&input.source).unwrap();
                        raw.push(b' ');
                        std::fs::write(&input.source, raw).unwrap();
                    }
                    "settings" => {
                        input.store.inject_external_change_for_test(input.revision.as_deref(),|document| {document["params"]["date"]["times"]=json!(0);}).unwrap();
                    }
                    "cancel" => input.cancel.cancel(),
                    _ => {}
                }
                if !raw.is_empty() {
                    send_native(&input.peer, &raw);
                }
                {
                    let mut report = report.lock().unwrap();
                    report.native_sent = !raw.is_empty();
                    report.mutated = true;
                }
                std::thread::sleep(Duration::from_millis(150));
                db.execute_batch("COMMIT").unwrap();
            }));
            locked.recv_timeout(WAIT).unwrap();
        }
        Ok(())
    })));
    let pending = workers.clone();
    let recorded = report.clone();
    set_final_date_boundary(Some(Box::new(move |actor, target, after_sql| {
        if parsed_prefix(target.admission().journal_path()) != prefix {
            return Ok(());
        }
        if !after_sql {
            if recorded.lock().unwrap().before == 0 {
                actor
                    .date_guard(target.admission(), &CancellationToken::new(), false)
                    .map_err(Error::before)?;
                recorded.lock().unwrap().before = 1;
            }
        } else {
            let Some(worker) = pending.lock().unwrap().take() else {
                return Ok(());
            };
            let joined = worker.join().is_ok();
            {
                let mut report = recorded.lock().unwrap();
                report.after += 1;
                report.joined = joined;
            }
            if !joined {
                return Err(Error::before(Cause::ScopeChanged));
            }
        }
        Ok(())
    })));
    let observed = run(json!({"times":1}), Fault::None, 5).await;
    set_final_date_boundary(None);
    set_final_date_durable_boundary(None);
    set_date_response_boundary(None);
    if let Some(worker) = workers.lock().unwrap().take() {
        report.lock().unwrap().joined = worker.join().is_ok();
    }
    (observed, report)
}

#[tokio::test]
async fn final_sql_wait_rechecks_source_native_and_cancellation_without_another_network_refresh() {
    for prefix in [0usize, 2] {
        for drift in [
            "source", "settings", "role", "day", "rollback", "roster", "quota", "history", "cancel",
        ] {
            let (observed, report) = waited_boundary(drift, prefix).await;
            cleanup(&observed);
            let report = report.lock().unwrap();
            assert_eq!((report.before, report.after), (1, 1), "{prefix} {drift}");
            assert!(report.mutated && report.joined);
            assert_eq!(
                report.native_sent,
                matches!(
                    drift,
                    "role" | "day" | "rollback" | "roster" | "quota" | "history"
                )
            );
            assert!(
                final_wait(&observed) >= 100,
                "Final original SQL boundary did not wait: {prefix} {drift}"
            );
            assert_eq!(observed.summary.kind, Kind::Failed, "{prefix} {drift}");
            assert_eq!(observed.summary.done, 0);
            assert_eq!(writes(&observed, 11023), usize::from(prefix > 0));
            assert_eq!(writes(&observed, 11024), prefix.saturating_sub(1));
            assert_eq!(known_nodes(&observed), prefix.saturating_sub(1));
            assert_eq!(
                writes(&observed, 11027),
                2,
                "There must be no new network wait after the final SQL comparison"
            );
            let stored = storage(&observed.path.path().join("free-rewards-v1.sqlite3"));
            assert_eq!(stored.runs.len(), 1);
            assert_eq!(
                stored.runs[0].4,
                if prefix == 0 { "not_sent" } else { "attempted" }
            );
            let kept: Vec<Value> = serde_json::from_str(&stored.runs[0].6).unwrap();
            assert_eq!(kept.len(), prefix);
            assert_eq!(stored.steps.last().unwrap().2, "not_sent");
        }
    }
}

#[tokio::test]
async fn unchanged_real_final_sql_wait_keeps_the_original_start_nodes_and_settlement() {
    let (observed, report) = waited_boundary("unchanged", 0).await;
    cleanup(&observed);
    let report = report.lock().unwrap();
    assert_eq!((report.before, report.after), (1, 1));
    assert!(report.mutated && report.joined);
    assert!(final_wait(&observed) >= 100);
    assert_eq!(
        observed.summary.kind,
        Kind::Completed,
        "{}",
        observed.summary.detail
    );
    assert_eq!(observed.summary.done, 1);
    assert_eq!(writes(&observed, 11023), 1);
    assert_eq!(writes(&observed, 11024), 4);
    assert_eq!(known_nodes(&observed), 4);
    assert_eq!(
        storage(&observed.path.path().join("free-rewards-v1.sqlite3")).runs[0].4,
        "confirmed"
    );
}

async fn valid_prefixes() -> Vec<PrefixSnapshot> {
    let snapshots = Arc::new(Mutex::new(Vec::new()));
    let captured = snapshots.clone();
    set_final_date_boundary(Some(Box::new(move |_, target, after_sql| {
        if !after_sql {
            captured
                .lock()
                .unwrap()
                .push(snapshot(target.admission().journal_path()));
        }
        Ok(())
    })));
    let captured = snapshots.clone();
    set_date_response_boundary(Some(Box::new(move |command, reads, control, _, _| {
        if command == 11027 && reads == 3 {
            captured.lock().unwrap().push(snapshot(&control.journal));
        }
        Ok(())
    })));
    let observed = run(json!({"times":1}), Fault::None, 5).await;
    set_final_date_boundary(None);
    set_date_response_boundary(None);
    cleanup(&observed);
    assert_eq!(
        observed.summary.kind,
        Kind::Completed,
        "{}",
        observed.summary.detail
    );
    assert_eq!(observed.summary.done, 1);
    let result = std::mem::take(&mut *snapshots.lock().unwrap());
    assert_eq!(
        result
            .iter()
            .map(|value| value.prefix.len())
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    result
}

async fn reopen_context(
    path: &std::path::Path,
    options: Value,
    next_day: bool,
    label: &str,
) -> (crate::free_rewards::ResultSummary, Report, bool) {
    let source = tempfile::tempdir().unwrap();
    let settings = tempfile::tempdir().unwrap();
    let mut options = options.as_object().unwrap().clone();
    options.insert("callerAlias".into(), json!(label));
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"date":options})).unwrap(),
    )
    .unwrap();
    let store = Store::new(settings.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = ExecutionAdmission::load(&store, saved.revision.as_deref(), path).unwrap();
    let (session, mut actor, peer, old_scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let role = Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let scope = if next_day {
        let mut raw = frame(1199, json!({"time":NOW+86400}));
        while let Some(packet) =
            take_buffered_packet(&mut raw, &actor.codec, &mut actor.sequence).unwrap()
        {
            actor.remember(packet).unwrap();
        }
        RunScope::synthetic(&role, NOW + 86400, actor.session_nonce).unwrap()
    } else {
        old_scope
    };
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let origin = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let admission = original
        .hotel_date_origin("fixture", "fixture", &role, &session, &scope, &clock)
        .unwrap();
    assert_eq!(
        admission.identity(),
        crate::spending::identity("fixture", "fixture", 7, "ns_300").unwrap()
    );
    let cancel = CancellationToken::new();
    let control = Control {
        source: source.path().join("task_params.json"),
        journal: path.to_path_buf(),
        store,
        revision: saved.revision,
        cancel: cancel.clone(),
        origin,
        quota: 5,
    };
    let actor = tokio::spawn(actor.run());
    let peer = tokio::spawn(serve(peer, Fault::None, control));
    let journal = Journal::new(path);
    let engine = Engine::new(&session, &journal, admission.identity(), &cancel).unwrap();
    let summary = engine.hotel_date(admission.clone()).await;
    drop(engine);
    drop(admission);
    let (report, joined) = finish(&session, actor, peer).await;
    (summary, report, joined)
}

#[tokio::test]
async fn valid_actual_start_and_every_node_prefix_pass_storage_then_block_same_identity_reopen() {
    let snapshots = valid_prefixes().await;
    let expected_identity = crate::spending::identity("fixture", "fixture", 7, "ns_300").unwrap();
    for snapshot in snapshots {
        for reserved in [false, true] {
            if reserved && snapshot.prefix.len() == 5 {
                continue;
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("free-rewards-v1.sqlite3");
            std::fs::write(&path, &snapshot.bytes).unwrap();
            assert_eq!(snapshot.identity, expected_identity);
            assert_eq!(storage(&path), snapshot.stored);
            if reserved {
                let db = rusqlite::Connection::open(&path).unwrap();
                db.execute(
                    "UPDATE hotel_date_steps SET state='reserved' WHERE run_id=? AND idx=?",
                    rusqlite::params![snapshot.run_id, snapshot.prefix.len() as i64],
                )
                .unwrap();
                if snapshot.prefix.is_empty() {
                    db.execute(
                        "UPDATE hotel_date_runs SET state='reserved' WHERE id=?",
                        [&snapshot.run_id],
                    )
                    .unwrap();
                }
            }
            let original = storage(&path);
            let journal = Journal::new(&path);
            assert!(journal.hotel_date_validate_live_fixture(&snapshot.identity,&snapshot.run_id).is_ok(),
                "A valid prefix must pass schema/proof/prefix validation before the active-run refusal");
            let error = Journal::new(&path)
                .hotel_date_clear(&snapshot.identity)
                .unwrap_err();
            assert_eq!(
                error,
                "Original date run is unresolved; no replay across day/options/aliases"
            );
            assert_eq!(storage(&path), original);
            for (next_day, label, options) in [
                (false, "date", json!({"times":1})),
                (
                    true,
                    "hotel-date",
                    json!({"partner":10503,"plot":104,"times":2}),
                ),
                (
                    true,
                    "renamed-date",
                    json!({"tiers":[{"id":"new-label","plot":103,"times":1,"dia":200}]}),
                ),
            ] {
                let (summary, report, joined) =
                    reopen_context(&path, options, next_day, label).await;
                assert!(joined && report.clean && report.errors.is_empty());
                assert!(report.commands.is_empty());
                assert_eq!(summary.kind, Kind::Failed);
                assert_eq!(summary.done, 0);
                assert_eq!(summary.detail, error);
                assert_eq!(storage(&path), original);
            }
            let prefix: Vec<Value> = serde_json::from_str(&original.runs[0].6).unwrap();
            assert_eq!(prefix, snapshot.prefix);
            for (index, row) in original.steps.iter().enumerate() {
                let before: Value = serde_json::from_str(&row.3).unwrap();
                assert!(before.as_object().is_some_and(|value| !value.is_empty()));
                assert_eq!(before["index"], index);
                if index < snapshot.prefix.len() {
                    assert_eq!(row.2, "confirmed");
                    assert_eq!(
                        serde_json::from_str::<Value>(row.4.as_ref().unwrap()).unwrap(),
                        snapshot.prefix[index]
                    );
                }
            }
        }
    }
}
