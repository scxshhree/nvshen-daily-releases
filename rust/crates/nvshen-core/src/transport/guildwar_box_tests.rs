#![cfg(windows)]
use super::*;
use crate::{
    codec::Field,
    economic_callers::ExecutionAdmission,
    free_rewards::{Engine, Kind},
    login::gateway::Role,
    receipts::Journal,
    settings::{guildwar_box::Route, Store},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const NOW: i64 = 1793621877;
const WAIT: Duration = Duration::from_secs(9);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    OtherClaim,
    Theft,
    Push,
    Window,
    Guild,
    Role,
    Day,
    Rollback,
    Source,
    Settings,
    Cancel,
    Partial,
    Eof,
    Timeout,
    AckNoOwner,
    StaleAck,
    PostError,
    Preview,
    Disabled,
    SqlReserve,
    SqlPrepare,
    QueueTheft,
    QueueGuild,
    ReceiptFailure,
    FinalError,
    BeforeReadAck,
    BeforeReadPush,
    ReceiptChanged,
    LegacyPending,
    UnsentFailure,
}

fn defaults(fields: &[Field]) -> Value {
    fields
        .iter()
        .map(|field| {
            (
                field.name.clone(),
                match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                },
            )
        })
        .collect()
}
fn frame(command: u16, overrides: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let mut value = defaults(&codec.schema.recv[&command.to_string()]);
    value
        .as_object_mut()
        .unwrap()
        .extend(overrides.as_object().unwrap().clone());
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}
fn role(guild: u32, rid: u32) -> Value {
    json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":80,"gid":guild,"gsrv_id":"ns_300"})
}
fn row(order: u16, rid: u32) -> Value {
    json!({"order":order,"rid":rid,"sid":if rid==0{""}else{"ns_300"},"name":"",
        "item_id":if rid==0{0}else{3},"item_num":if rid==0{0}else{100}})
}
fn boxes(owner: u32, other: u32, window: bool) -> Value {
    json!({"result":1,"end_time":NOW+if window{700}else{600},"status":1,
        "guild_war_box":[row(1,owner),row(2,other)]})
}
async fn request(peer: &mut TcpStream, codec: &Codec) -> Result<Option<(u16, Value)>, String> {
    let mut header = [0; 4];
    if peer
        .read(&mut header[..1])
        .await
        .map_err(|e| e.to_string())?
        == 0
    {
        return Ok(None);
    }
    peer.read_exact(&mut header[1..])
        .await
        .map_err(|e| e.to_string())?;
    let size = u32::from_be_bytes(header) as usize;
    if !(2..=4096).contains(&size) {
        return Err("bad fixture frame".into());
    }
    let mut body = vec![0; size];
    peer.read_exact(&mut body)
        .await
        .map_err(|e| e.to_string())?;
    let command = u16::from_be_bytes(body[..2].try_into().unwrap());
    let fields = codec
        .schema
        .send
        .get(&command.to_string())
        .ok_or("unknown fixture command")?;
    let mut position = 0;
    let value =
        codec::decode_fields(fields, &body[2..], &mut position, 0).map_err(|e| e.to_string())?;
    if position != size - 2 {
        return Err("fixture request tail".into());
    }
    Ok(Some((command, value)))
}
#[derive(Default)]
struct Report {
    commands: Vec<u16>,
    clean: bool,
    errors: Vec<String>,
    sql_hold: bool,
}
struct Control {
    source: std::path::PathBuf,
    journal: std::path::PathBuf,
    store: Store,
    revision: Option<String>,
    cancel: CancellationToken,
    origin: tokio::time::Instant,
}
async fn serve(mut peer: TcpStream, fault: Fault, control: Control) -> Report {
    let codec = Codec::bundled().unwrap();
    let origin = control.origin;
    let mut report = Report::default();
    let mut reads = 0;
    let mut claimed = false;
    let mut sql_workers = Vec::new();
    loop {
        let incoming = tokio::time::timeout(WAIT, request(&mut peer, codec)).await;
        let (command, value) = match incoming {
            Ok(Ok(Some(value))) => value,
            Ok(Ok(None)) => {
                report.clean = true;
                break;
            }
            Ok(Err(error)) => {
                report.errors.push(error);
                break;
            }
            Err(_) => {
                report.errors.push("fixture deadline".into());
                break;
            }
        };
        if command == 1197 {
            continue;
        }
        report.commands.push(command);
        let mut response = match command {
            1199 => frame(
                1199,
                json!({"time":NOW+origin.elapsed().as_secs()as i64
                +if fault==Fault::Day{86400}else if fault==Fault::Rollback{-10}else{0}}),
            ),
            24220 => {
                reads += 1;
                if fault == Fault::PostError && claimed {
                    let _ = peer.shutdown().await;
                    report.clean = true;
                    break;
                }
                if fault == Fault::FinalError && reads >= 6 {
                    let _ = peer.shutdown().await;
                    report.clean = true;
                    break;
                }
                let boundary = (fault == Fault::SqlReserve && reads == 1)
                    || (fault == Fault::SqlPrepare && reads == 2);
                if boundary {
                    let path = control.journal.clone();
                    let source = control.source.clone();
                    let (ready, locked) = std::sync::mpsc::channel();
                    let worker = std::thread::spawn(move || {
                        let db = rusqlite::Connection::open(path).unwrap();
                        db.execute_batch("BEGIN IMMEDIATE").unwrap();
                        ready.send(()).unwrap();
                        std::thread::sleep(Duration::from_millis(150));
                        let mut raw = std::fs::read(&source).unwrap();
                        raw.push(b' ');
                        std::fs::write(&source, raw).unwrap();
                        std::thread::sleep(Duration::from_millis(150));
                        db.execute_batch("COMMIT").unwrap();
                    });
                    locked.recv_timeout(WAIT).unwrap();
                    sql_workers.push(worker);
                    report.sql_hold = true;
                }
                let stolen =
                    reads >= 2 && fault == Fault::Theft || reads >= 4 && fault == Fault::QueueTheft;
                let other = if reads >= 2 && fault == Fault::OtherClaim {
                    8
                } else {
                    0
                };
                frame(
                    24220,
                    boxes(
                        if claimed && fault != Fault::AckNoOwner {
                            7
                        } else if stolen {
                            8
                        } else {
                            0
                        },
                        other,
                        reads >= 2 && fault == Fault::Window,
                    ),
                )
            }
            24221 => {
                if value != json!({"order":1}) {
                    report.errors.push("wrong original slot".into());
                    break;
                }
                claimed = true;
                if fault == Fault::ReceiptFailure {
                    let db = rusqlite::Connection::open(&control.journal).unwrap();
                    db.execute_batch(
                        "CREATE TRIGGER deny_guild_confirm BEFORE UPDATE OF state
                        ON guildwar_box_receipts WHEN NEW.state='confirmed'
                        BEGIN SELECT RAISE(ABORT,'fixture confirm failure'); END;",
                    )
                    .unwrap();
                }
                match fault {
                    Fault::Cancel => {
                        control.cancel.cancel();
                        continue;
                    }
                    Fault::Timeout => continue,
                    Fault::Eof => {
                        let _ = peer.shutdown().await;
                        report.clean = true;
                        break;
                    }
                    Fault::Partial => {
                        let response = frame(24221, json!({"result":1,"msg":""}));
                        let _ = peer.write_all(&response[..7]).await;
                        let _ = peer.shutdown().await;
                        report.clean = true;
                        break;
                    }
                    _ => {}
                }
                frame(24221, json!({"result":1,"msg":""}))
            }
            _ => {
                report.errors.push(format!("forbidden command {command}"));
                break;
            }
        };
        if command == 24220 && reads == 2 {
            let changed=match fault{
                Fault::Source=>std::fs::read(&control.source).and_then(|mut raw|{
                    raw.push(b' ');std::fs::write(&control.source,raw)
                }).map_err(|e|e.to_string()),
                Fault::Settings=>control.store.inject_external_change_for_test(control.revision.as_deref(),|document| {
                    for(key,value)in [("claim_box",json!(false)),("fight",json!(false)),("difficulty",json!(1)),("max_fight",json!(0)),("dry_run",json!(false))]{document["params"]["guildwar"][key]=value;}
                }),
                _=>Ok(()),
            };
            if let Err(error) = changed {
                report.errors.push(error);
                break;
            }
            match fault {
                Fault::Guild | Fault::Role => {
                    let mut prefix = frame(
                        10301,
                        role(
                            if fault == Fault::Guild { 4 } else { 3 },
                            if fault == Fault::Role { 8 } else { 7 },
                        ),
                    );
                    prefix.extend(response);
                    response = prefix;
                }
                Fault::Push => response.extend(frame(24223, row(2, 8))),
                Fault::StaleAck => response.extend(frame(24221, json!({"result":1,"msg":""}))),
                Fault::BeforeReadAck | Fault::BeforeReadPush => {
                    let mut prefix = if fault == Fault::BeforeReadAck {
                        frame(24221, json!({"result":1,"msg":""}))
                    } else {
                        frame(24223, row(2, 8))
                    };
                    prefix.extend(response);
                    response = prefix;
                }
                _ => {}
            }
        }
        if command == 24220 && reads == 4 && fault == Fault::QueueGuild {
            let mut prefix = frame(10301, role(4, 7));
            prefix.extend(response);
            response = prefix;
        }
        if command == 24220
            && reads == 3
            && [Fault::ReceiptChanged, Fault::LegacyPending].contains(&fault)
        {
            let db = rusqlite::Connection::open(&control.journal).unwrap();
            let changed = if fault == Fault::ReceiptChanged {
                db.execute_batch("UPDATE guildwar_box_receipts SET target_json='{}'")
            } else {
                db.execute_batch(
                    "INSERT INTO free_reward_receipts
                    SELECT 'old-native',identity,'guildwar','invalid-action','old-cycle',day,
                    'attempted','{}',NULL,1,1 FROM guildwar_box_receipts",
                )
            };
            if let Err(error) = changed {
                report.errors.push(error.to_string());
                break;
            }
        }
        if command == 24220 && reads == 3 && fault == Fault::UnsentFailure {
            let db = rusqlite::Connection::open(&control.journal).unwrap();
            db.execute_batch(
                "CREATE TRIGGER deny_guild_unsent BEFORE UPDATE OF state
                ON guildwar_box_receipts WHEN NEW.state='not_sent'
                BEGIN SELECT RAISE(ABORT,'fixture not-sent failure'); END;",
            )
            .unwrap();
            let mut raw = std::fs::read(&control.source).unwrap();
            raw.push(b' ');
            std::fs::write(&control.source, raw).unwrap();
        }
        if let Err(error) = peer.write_all(&response).await {
            report.errors.push(error.to_string());
            break;
        }
    }
    for worker in sql_workers {
        if worker.join().is_err() {
            report.errors.push("SQL fixture worker failed".into());
        }
    }
    report
}
struct Run {
    summary: crate::free_rewards::ResultSummary,
    report: Report,
    joined: bool,
    path: tempfile::TempDir,
}
async fn finish(
    session: &Session,
    mut actor: tokio::task::JoinHandle<()>,
    mut peer: tokio::task::JoinHandle<Report>,
) -> (Report, bool) {
    let closed = tokio::time::timeout(WAIT, session.close()).await.is_ok();
    let actor_join = match tokio::time::timeout(WAIT, &mut actor).await {
        Ok(value) => value.is_ok(),
        Err(_) => {
            actor.abort();
            let _ = actor.await;
            false
        }
    };
    let (report, peer_join) = match tokio::time::timeout(WAIT, &mut peer).await {
        Ok(Ok(value)) => (value, true),
        Ok(Err(error)) => (
            Report {
                errors: vec![error.to_string()],
                ..Report::default()
            },
            false,
        ),
        Err(_) => {
            peer.abort();
            let _ = peer.await;
            (
                Report {
                    errors: vec!["cleanup timeout".into()],
                    ..Report::default()
                },
                false,
            )
        }
    };
    (report, closed && actor_join && peer_join)
}
fn seed_guild(actor: &mut Actor) {
    actor.heartbeat_interval = Duration::from_secs(3600);
    let mut raw = frame(10301, role(3, 7));
    while let Some(packet) =
        take_buffered_packet(&mut raw, &actor.codec, &mut actor.sequence).unwrap()
    {
        actor.remember(packet).unwrap();
    }
}
async fn run(fault: Fault) -> Run {
    let source = tempfile::tempdir().unwrap();
    let path = tempfile::tempdir().unwrap();
    let params = json!({"guildwar":{"claim_box":fault!=Fault::Disabled,"fight":false,
        "dry_run":fault==Fault::Preview}});
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&params).unwrap(),
    )
    .unwrap();
    let store = Store::new(path.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &path.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    seed_guild(&mut actor);
    let role = Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let origin = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let admission = original
        .guildwar_box_origin(
            Route::GuildWar,
            "fixture",
            "fixture",
            &role,
            &session,
            &scope,
            &clock,
        )
        .unwrap();
    let cancel = CancellationToken::new();
    let control = Control {
        source: source.path().join("task_params.json"),
        journal: path.path().join("free-rewards-v1.sqlite3"),
        store,
        revision: saved.revision,
        cancel: cancel.clone(),
        origin,
    };
    let actor = tokio::spawn(actor.run());
    let peer = tokio::spawn(serve(peer, fault, control));
    let journal = Journal::new(&path.path().join("free-rewards-v1.sqlite3"));
    let engine = Engine::new(&session, &journal, admission.identity(), &cancel).unwrap();
    let summary = engine.guildwar_box(admission.clone()).await;
    let (report, joined) = finish(&session, actor, peer).await;
    Run {
        summary,
        report,
        joined,
        path,
    }
}
fn cleanup(run: &Run) {
    assert!(run.joined);
    assert!(run.report.clean);
    assert!(run.report.errors.is_empty(), "{:?}", run.report.errors);
    assert!(run
        .report
        .commands
        .iter()
        .all(|command| [1199, 24220, 24221].contains(command)));
    assert!(
        run.report
            .commands
            .iter()
            .filter(|command| **command == 24221)
            .count()
            <= 1
    );
    assert!(!run.path.path().join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn same_actor_single_box_settles_with_reopened_original_journal() {
    let run = run(Fault::None).await;
    cleanup(&run);
    assert_eq!(run.summary.kind, Kind::Completed, "{}", run.summary.detail);
    assert_eq!(run.summary.done, 1);
    assert_eq!(
        run.report
            .commands
            .iter()
            .filter(|command| **command == 24221)
            .count(),
        1
    );
    let db = rusqlite::Connection::open(run.path.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (state, cycle): (String, String) = db
        .query_row("SELECT state,cycle FROM guildwar_box_receipts", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(state, "confirmed");
    assert_eq!(
        serde_json::from_str::<Value>(&cycle).unwrap(),
        json!(["guildwar-box", [3, "ns_300"], NOW + 600])
    );
}
#[tokio::test]
async fn other_player_claim_is_allowed_but_target_theft_and_window_change_refuse() {
    let stable = run(Fault::OtherClaim).await;
    cleanup(&stable);
    assert_eq!(stable.summary.done, 1);
    for fault in [Fault::Theft, Fault::Window] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert!(!run.report.commands.contains(&24221));
    }
}
#[tokio::test]
async fn native_push_and_stale_ack_invalidate_requested_pre_sql_target() {
    for fault in [
        Fault::Push,
        Fault::StaleAck,
        Fault::BeforeReadAck,
        Fault::BeforeReadPush,
    ] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert!(!run.report.commands.contains(&24221));
    }
}
#[tokio::test]
async fn role_guild_day_rollback_source_and_saved_revision_changes_stop_before_write() {
    for fault in [
        Fault::Guild,
        Fault::Role,
        Fault::Day,
        Fault::Rollback,
        Fault::Source,
        Fault::Settings,
    ] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert!(!run.report.commands.contains(&24221));
    }
}
#[tokio::test]
async fn possible_write_eof_partial_timeout_cancel_and_missing_ownership_never_retry() {
    for fault in [
        Fault::Eof,
        Fault::Partial,
        Fault::Timeout,
        Fault::Cancel,
        Fault::AckNoOwner,
        Fault::PostError,
    ] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(
            run.report
                .commands
                .iter()
                .filter(|command| **command == 24221)
                .count(),
            1
        );
        let db =
            rusqlite::Connection::open(run.path.path().join("free-rewards-v1.sqlite3")).unwrap();
        let state: String = db
            .query_row("SELECT state FROM guildwar_box_receipts", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(state, "attempted");
    }
}
#[tokio::test]
async fn preview_and_disabled_never_create_receipts_or_gameplay_writes() {
    for fault in [Fault::Preview, Fault::Disabled] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.done, 0);
        assert!(!run.report.commands.contains(&24221));
        assert!(!run.path.path().join("free-rewards-v1.sqlite3").exists());
    }
}
#[tokio::test]
async fn actual_original_sql_reserve_and_prepare_waits_recheck_source_before_wire() {
    for fault in [Fault::SqlReserve, Fault::SqlPrepare] {
        let run = run(fault).await;
        cleanup(&run);
        assert!(run.report.sql_hold);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert!(!run.report.commands.contains(&24221));
    }
}
#[tokio::test]
async fn final_actor_queue_rechecks_original_target_and_native_guild() {
    for fault in [
        Fault::QueueTheft,
        Fault::QueueGuild,
        Fault::ReceiptChanged,
        Fault::LegacyPending,
        Fault::UnsentFailure,
    ] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert!(!run.report.commands.contains(&24221));
        if fault == Fault::UnsentFailure {
            assert!(run.summary.detail.contains("not-sent receipt failed"));
            let db = rusqlite::Connection::open(run.path.path().join("free-rewards-v1.sqlite3"))
                .unwrap();
            let state: String = db
                .query_row("SELECT state FROM guildwar_box_receipts", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(state, "attempted");
        }
    }
}
#[tokio::test]
async fn receipt_or_final_publication_failure_preserves_known_native_action_count() {
    for fault in [Fault::ReceiptFailure, Fault::FinalError] {
        let run = run(fault).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(run.summary.done, 1);
        assert_eq!(
            run.report
                .commands
                .iter()
                .filter(|command| **command == 24221)
                .count(),
            1
        );
    }
}
#[tokio::test]
async fn foreign_actor_and_distinct_original_admission_cannot_reuse_a_native_target() {
    let source = tempfile::tempdir().unwrap();
    let path = tempfile::tempdir().unwrap();
    let params = json!({"guildwar":{"claim_box":true,"fight":false,"dry_run":false}});
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&params).unwrap(),
    )
    .unwrap();
    let store = Store::new(path.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &path.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    let (foreign, mut foreign_actor, foreign_peer, _, _) =
        close_diagnostic_tests::seeded_actor().await;
    seed_guild(&mut actor);
    seed_guild(&mut foreign_actor);
    let role = Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original
        .guildwar_box_origin(
            Route::GuildWar,
            "fixture",
            "fixture",
            &role,
            &session,
            &scope,
            &clock,
        )
        .unwrap();
    let other = original
        .guildwar_box_origin(
            Route::GuildWar,
            "fixture",
            "fixture",
            &role,
            &session,
            &scope,
            &clock,
        )
        .unwrap();
    let cancel = CancellationToken::new();
    let control = |actor: &Actor| Control {
        source: source.path().join("task_params.json"),
        journal: path.path().join("free-rewards-v1.sqlite3"),
        store: store.clone(),
        revision: saved.revision.clone(),
        cancel: cancel.clone(),
        origin: actor.native_clock.as_ref().unwrap().sampled_at_for_test(),
    };
    let own_control = control(&actor);
    let foreign_control = control(&foreign_actor);
    let actor = tokio::spawn(actor.run());
    let foreign_actor = tokio::spawn(foreign_actor.run());
    let peer = tokio::spawn(serve(peer, Fault::None, own_control));
    let foreign_peer = tokio::spawn(serve(foreign_peer, Fault::None, foreign_control));
    let first = session
        .read_guildwar_box(admission.clone(), None, &cancel)
        .await;
    let refusals = if let Ok(observation) = &first {
        if let Some(target) = observation.target() {
            let other = session
                .read_guildwar_box(other, Some(target.clone()), &cancel)
                .await;
            let foreign = foreign
                .read_guildwar_box(admission, Some(target), &cancel)
                .await;
            Some((other, foreign))
        } else {
            None
        }
    } else {
        None
    };
    let (report, joined) = finish(&session, actor, peer).await;
    let (foreign_report, foreign_joined) = finish(&foreign, foreign_actor, foreign_peer).await;
    assert!(joined && foreign_joined);
    assert!(report.clean && foreign_report.clean);
    assert!(report.errors.is_empty() && foreign_report.errors.is_empty());
    assert!(first.is_ok());
    let (other, foreign) = refusals.unwrap();
    assert!(other.is_err() && foreign.is_err());
    assert_eq!(report.commands, [1199, 24220, 1199]);
    assert!(foreign_report.commands.is_empty());
    assert!(!path.path().join("free-rewards-v1.sqlite3").exists());
}

#[path = "guildwar_box_expiry_tests.rs"]
mod expiry_tests;
