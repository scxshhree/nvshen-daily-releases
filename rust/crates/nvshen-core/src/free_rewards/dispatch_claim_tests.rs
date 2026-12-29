use super::*;
use crate::{
    codec::{self, Codec},
    login::gateway::Role,
    receipts::Journal,
    settings::dispatch_claim::{fixture_admission, fixture_execution, Entry},
    transport::{Packet, Session, PREAMBLE},
};
use rusqlite::Connection;
use serde_json::Value;
use std::{collections::BTreeSet, path::Path, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;

const NOW: u32 = 1793621877;
fn order(id: u32, status: u8, end: u32) -> Value {
    json!({"order_id":id,"order_bid":10003,"status":status,"end_time":end,
        "assign_ids":[{"partner_id":100+id}]})
}
fn state(rows: Vec<Value>) -> Value {
    json!({"order_list":rows,"free_times":0,"coin_times":3})
}
fn packet(codec: &Codec, command: u16, value: Value, sequence: u64) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(value),
        tail: vec![].into(),
    }
}
fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
    )
    .unwrap()
}
fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Dispatch fixture".into(),
        level: 30,
    }
}
fn role_data(codec: &Codec) -> Value {
    let mut value: Value = codec.schema.recv["10301"]
        .iter()
        .map(|field| {
            let value = match field.kind.as_str() {
                "string" => json!(""),
                "array" => json!([]),
                _ => json!(0),
            };
            (field.name.clone(), value)
        })
        .collect();
    value["rid"] = json!(7);
    value["srv_id"] = json!("ns_300");
    value["name"] = json!("Dispatch fixture");
    value
}
#[test]
fn native_schema_order_normalization_and_all_identity_counter_types_are_exact() {
    let before = state(vec![order(2, 3, NOW - 1), order(1, 1, 0)]);
    let parsed = native::State::parse(before.clone()).unwrap();
    assert_eq!(parsed.order_list[0].order_id, 1);
    for malformed in [
        json!({}),
        json!({"order_list":[],"free_times":true,"coin_times":0}),
        json!({"order_list":[],"free_times":256,"coin_times":0}),
        json!({"order_list":[],"free_times":0,"coin_times":4294967296u64}),
        state(vec![order(1, 3, NOW - 1), order(1, 3, NOW - 1)]),
        state(vec![order(0, 3, NOW - 1)]),
        state(vec![order(1, 0, NOW - 1)]),
        state(vec![order(1, 4, NOW - 1)]),
    ] {
        assert!(native::State::parse(malformed).is_err());
    }
    let mut duplicates = state(vec![order(1, 3, NOW - 1), order(2, 2, NOW + 100)]);
    duplicates["order_list"][1]["assign_ids"] = duplicates["order_list"][0]["assign_ids"].clone();
    assert!(native::State::parse(duplicates).is_err());
    assert_eq!(parsed.finished(), BTreeSet::from([2]));
}
#[test]
fn maturation_refuses_at_exact_time_and_never_silently_enlarges_finished_set() {
    let parsed =
        native::State::parse(state(vec![order(1, 3, NOW - 1), order(2, 2, NOW + 1)])).unwrap();
    parsed.check_maturation(i64::from(NOW)).unwrap();
    assert!(parsed.check_maturation(i64::from(NOW + 1)).is_err());
    assert_eq!(parsed.finished(), BTreeSet::from([1]));
}
#[test]
fn exact_ack_subset_and_independent_removal_preserve_unrelated_orders_and_counters() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = crate::assets::SessionNonce::generate();
    let before = native::State::parse(state(vec![
        order(1, 3, NOW - 1),
        order(2, 3, NOW - 1),
        order(3, 1, 0),
    ]))
    .unwrap();
    let quote = native::synthetic(before.clone(), nonce, 1);
    let claimed = BTreeSet::from([1]);
    let after = native::synthetic(before.without(&claimed).unwrap(), nonce, 3);
    let ack = packet(
        &codec,
        23806,
        json!({"flag":1,"msg":"","order_list":[{"order_id":1}]}),
        2,
    );
    let cache = VecDeque::from([
        packet(&codec, 23800, json!(before), 1),
        ack.clone(),
        packet(&codec, 23800, json!(after.state()), 3),
    ]);
    let settlement = native::settle(&quote, &ack, &after, &cache).unwrap();
    assert_eq!(settlement.claimed(), &claimed);
    assert!(settlement.belongs_to(&quote));
    assert_ne!(settlement.claimed(), &quote.state().finished());
    let foreign = native::synthetic(quote.state().clone(), nonce, 4);
    assert!(!settlement.belongs_to(&foreign));
}
#[test]
fn foreign_empty_duplicate_bad_flag_tail_or_unexplained_ack_never_settles() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = crate::assets::SessionNonce::generate();
    let before = native::State::parse(state(vec![order(1, 3, NOW - 1)])).unwrap();
    let quote = native::synthetic(before.clone(), nonce, 1);
    let after = native::synthetic(before.without(&BTreeSet::from([1])).unwrap(), nonce, 3);
    for value in [
        json!({"flag":0,"msg":"","order_list":[{"order_id":1}]}),
        json!({"flag":1,"msg":"","order_list":[]}),
        json!({"flag":1,"msg":"","order_list":[{"order_id":99}]}),
        json!({"flag":1,"msg":"","order_list":[{"order_id":1},{"order_id":1}]}),
    ] {
        let ack = packet(&codec, 23806, value, 2);
        let cache = VecDeque::from([
            packet(&codec, 23800, json!(before), 1),
            ack.clone(),
            packet(&codec, 23800, json!(after.state()), 3),
        ]);
        assert!(native::settle(&quote, &ack, &after, &cache).is_err());
    }
    let mut ack = packet(
        &codec,
        23806,
        json!({"flag":1,"msg":"","order_list":[{"order_id":1}]}),
        2,
    );
    ack.tail = vec![0].into();
    assert!(native::settle(
        &quote,
        &ack,
        &after,
        &VecDeque::from([packet(&codec, 23800, json!(before), 1), ack.clone()])
    )
    .is_err());
}
#[test]
fn single_order_push_cached_ack_eviction_and_counter_drift_invalidate_original_quote() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let nonce = crate::assets::SessionNonce::generate();
    let before = native::State::parse(state(vec![order(1, 3, NOW - 1)])).unwrap();
    let quote = native::synthetic(before.clone(), nonce, 1);
    let first = packet(&codec, 23800, json!(before), 1);
    for push in [
        packet(&codec, 23801, order(2, 3, NOW - 1), 2),
        packet(
            &codec,
            23806,
            json!({"flag":1,"msg":"","order_list":[{"order_id":1}]}),
            2,
        ),
        packet(
            &codec,
            23800,
            json!({"order_list":[order(1,3,NOW-1)],"free_times":1,"coin_times":3}),
            2,
        ),
    ] {
        assert!(quote
            .check_window(
                &codec,
                &VecDeque::from([first.clone(), push]),
                2,
                i64::from(NOW)
            )
            .is_err());
    }
    assert!(quote
        .check_window(&codec, &VecDeque::new(), 10, i64::from(NOW))
        .is_err());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Role,
    Server,
    Name,
    Day,
    Cancel,
    Source,
    Legacy,
    Push,
    Mature,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    Partial,
    Foreign,
    Duplicate,
    Empty,
    Rejected,
    NoRemoval,
    Counter,
    PushBefore,
    PushAfter,
    Mature,
    Role,
    Day,
    Cancel,
    Source,
    Legacy,
    Eof,
    StatFinalize,
    ReceiptFinalize,
    ReserveWait,
    AttemptWait,
    ReserveStable,
    AttemptStable,
    FinalQueue,
    CancelAfterAck,
    TailAck,
    ForeignServer,
    Name,
    WrongIdentity,
    ConfirmCancel,
    ConfirmSource,
    ReadEof(u8),
    ReadCancel(u8),
    AtRead(u8, Change),
}
struct Run {
    result: ResultSummary,
    commands: Vec<u16>,
}
#[cfg(windows)]
async fn execute(
    session: &Session,
    journal: &Journal,
    identity: &str,
    cancel: &CancellationToken,
    admission: &crate::settings::dispatch_claim::Admission,
    journal_path: &Path,
) -> ResultSummary {
    let engine = Engine::new(session, journal, identity, cancel).unwrap();
    let started = engine.clock().await.unwrap();
    let role = role();
    let scope = engine.mutation_scope(&role, started).unwrap();
    let clock = engine.last_clock.lock().unwrap().clone().unwrap();
    let execution = fixture_execution(admission, journal_path).unwrap();
    let caller = execution
        .dispatch_claim_origin(
            admission.entry(),
            "fixture",
            "gjx",
            &role,
            session,
            &scope,
            &clock,
        )
        .unwrap();
    engine.dispatch_claim(&caller).await
}
#[cfg(windows)]
async fn run(
    root: &Path,
    fault: Fault,
    dry: bool,
    disabled: bool,
    journal: Option<Journal>,
) -> Run {
    let admission = fixture_admission(
        root,
        json!({"claim_only":true,"dry_run":dry}),
        Entry::DispatchOnly,
    )
    .unwrap();
    let identity = crate::spending::identity(
        if fault == Fault::WrongIdentity {
            "other"
        } else {
            "fixture"
        },
        "gjx",
        7,
        "ns_300",
    )
    .unwrap();
    let legacy_path = admission.folder().join("unattended.json");
    if disabled {
        let admission = fixture_admission(
            &root.join("disabled"),
            json!({"claim_first":false}),
            Entry::DispatchFirstPart,
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut commands = vec![];
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    continue;
                }
                assert_eq!(command, 1199);
                commands.push(command);
                let mut response = frame(&codec, 10301, &role_data(&codec));
                response.extend(frame(&codec, 1199, &json!({"time":NOW})));
                stream.write_all(&response).await.unwrap();
            }
            commands
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let path = root.join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let result = execute(&session, &journal, &identity, &cancel, &admission, &path).await;
        session.close().await;
        return Run {
            result,
            commands: peer.await.unwrap(),
        };
    }
    let journal_path = root.join("free-rewards-v1.sqlite3");
    let journal = journal.unwrap_or_else(|| Journal::new(&journal_path));
    let stats = admission.folder().join("diamond_spending.sqlite3");
    let db = Connection::open(&stats).unwrap();
    db.execute_batch("CREATE TABLE dispatch_rewards(identity TEXT NOT NULL,order_key TEXT NOT NULL,
        day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));").unwrap();
    drop(db);
    let server_source = admission.folder().join("task_params.json");
    let server_journal = journal_path.clone();
    let wait_threads = Arc::new(std::sync::Mutex::new(vec![]));
    if matches!(
        fault,
        Fault::ReserveWait | Fault::AttemptWait | Fault::ReserveStable | Fault::AttemptStable
    ) {
        let phase = if matches!(fault, Fault::ReserveWait | Fault::ReserveStable) {
            crate::receipts::dispatch_claim::Boundary::Reservation
        } else {
            crate::receipts::dispatch_claim::Boundary::Attempt
        };
        let changed = server_source.clone();
        let path = journal_path.clone();
        let threads = wait_threads.clone();
        crate::receipts::dispatch_claim::set_boundary(
            phase,
            Box::new(move || {
                let (held, wait) = std::sync::mpsc::channel();
                let thread = std::thread::spawn(move || {
                    let db = Connection::open(path).unwrap();
                    db.execute_batch(
                        "CREATE TABLE IF NOT EXISTS dispatch_wait_fixture(id INTEGER);
                    BEGIN IMMEDIATE;",
                    )
                    .unwrap();
                    held.send(()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if matches!(fault, Fault::ReserveWait | Fault::AttemptWait) {
                        std::fs::write(changed, b"{}").unwrap();
                    }
                    db.execute_batch("COMMIT").unwrap();
                });
                wait.recv().unwrap();
                threads.lock().unwrap().push(thread);
            }),
        );
    }
    if fault == Fault::FinalQueue {
        let changed = server_source.clone();
        crate::transport::dispatch_claim::set_queue_boundary(Box::new(move || {
            std::fs::write(changed, b"{}").unwrap();
        }));
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let cancel = CancellationToken::new();
    let remote_cancel = cancel.clone();
    if matches!(fault, Fault::ConfirmCancel | Fault::ConfirmSource) {
        let changed = server_source.clone();
        let cancel = cancel.clone();
        crate::receipts::dispatch_claim::set_boundary(
            crate::receipts::dispatch_claim::Boundary::Confirmation,
            Box::new(move || {
                if fault == Fault::ConfirmCancel {
                    cancel.cancel();
                } else {
                    std::fs::write(changed, b"{}").unwrap();
                }
            }),
        );
    }
    let peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        stream.read_exact(&mut preamble).await.unwrap();
        let mut commands = vec![];
        let mut reads = 0;
        let mut sent = false;
        let mut previous = 0;
        let mut signature: Option<Value> = None;
        let anchor = std::time::Instant::now();
        let mut current = state(vec![
            order(1, 3, NOW - 1),
            order(2, 3, NOW - 1),
            order(3, 2, NOW + 100),
        ]);
        while let Ok(size) = stream.read_u32().await {
            let mut bytes = vec![0; size as usize];
            stream.read_exact(&mut bytes).await.unwrap();
            let command = u16::from_be_bytes([bytes[0], bytes[1]]);
            let mut used = 0;
            let value = codec::decode_fields(
                &codec.schema.send[&command.to_string()],
                &bytes[2..],
                &mut used,
                0,
            )
            .unwrap();
            assert_eq!(used, bytes.len() - 2);
            if command == 1197 {
                previous += 1;
                assert_eq!(value["idx"], previous);
                assert!(signature.replace(value).is_none());
                continue;
            }
            let signed = signature.take().unwrap();
            assert_eq!(
                signed,
                crate::transport::signing_fields(
                    command,
                    previous,
                    signed["time"].as_u64().unwrap() as u32
                )
            );
            assert!([1199, 23800, 23806].contains(&command));
            commands.push(command);
            let mut pushes = vec![];
            let reply = match command {
                1199 => {
                    if commands.len() == 1 {
                        pushes.extend(frame(&codec, 10301, &role_data(&codec)));
                    }
                    json!({"time":NOW+anchor.elapsed().as_secs() as u32})
                }
                23800 => {
                    reads += 1;
                    if fault == Fault::ReadEof(reads) {
                        break;
                    }
                    if fault == Fault::ReadCancel(reads) {
                        remote_cancel.cancel();
                    }
                    if let Fault::AtRead(at, change) = fault {
                        if reads == at && !sent {
                            match change {
                                Change::Role | Change::Server | Change::Name => {
                                    let mut value = role_data(&codec);
                                    match change {
                                        Change::Role => value["rid"] = json!(8),
                                        Change::Server => value["srv_id"] = json!("ns_301"),
                                        _ => value["name"] = json!("Foreign"),
                                    }
                                    pushes.extend(frame(&codec, 10301, &value));
                                }
                                Change::Day => {
                                    pushes.extend(frame(&codec, 1199, &json!({"time":NOW+86400})))
                                }
                                Change::Cancel => remote_cancel.cancel(),
                                Change::Source => std::fs::write(&server_source, b"{}").unwrap(),
                                Change::Legacy => std::fs::write(&legacy_path, b"{}").unwrap(),
                                Change::Push => {
                                    pushes.extend(frame(&codec, 23801, &order(3, 3, NOW - 1)))
                                }
                                Change::Mature => current["order_list"][2]["end_time"] = json!(NOW),
                            }
                        }
                    }
                    if !sent && reads == 3 {
                        match fault {
                            Fault::PushBefore => {
                                pushes.extend(frame(&codec, 23801, &order(3, 3, NOW - 1)))
                            }
                            Fault::Mature => current["order_list"][2]["end_time"] = json!(NOW),
                            Fault::Source => std::fs::write(&server_source, b"{}").unwrap(),
                            Fault::Legacy => std::fs::write(&legacy_path, b"{}").unwrap(),
                            Fault::Role => {
                                let mut value = role_data(&codec);
                                value["rid"] = json!(8);
                                pushes.extend(frame(&codec, 10301, &value));
                            }
                            Fault::ForeignServer => {
                                let mut value = role_data(&codec);
                                value["srv_id"] = json!("ns_301");
                                pushes.extend(frame(&codec, 10301, &value));
                            }
                            Fault::Name => {
                                let mut value = role_data(&codec);
                                value["name"] = json!("Foreign");
                                pushes.extend(frame(&codec, 10301, &value));
                            }
                            Fault::Day => {
                                pushes.extend(frame(&codec, 1199, &json!({"time":NOW+86400})))
                            }
                            Fault::Cancel => remote_cancel.cancel(),
                            _ => {}
                        }
                    }
                    current.clone()
                }
                23806 => {
                    assert!(!sent);
                    assert_eq!(value, json!({}));
                    sent = true;
                    if fault == Fault::Eof {
                        break;
                    }
                    let ids = match fault {
                        Fault::Partial => vec![1],
                        Fault::Foreign => vec![99],
                        Fault::Duplicate => vec![1, 1],
                        Fault::Empty => vec![],
                        _ => vec![1, 2],
                    };
                    if !matches!(fault, Fault::NoRemoval | Fault::Rejected) {
                        current["order_list"].as_array_mut().unwrap().retain(|row| {
                            !ids.contains(&(row["order_id"].as_u64().unwrap() as u32))
                        });
                    }
                    if fault == Fault::Counter {
                        current["coin_times"] = json!(4);
                    }
                    if fault == Fault::PushAfter {
                        pushes.extend(frame(&codec, 23801, &order(3, 2, NOW + 100)));
                    }
                    if fault == Fault::StatFinalize {
                        Connection::open(&stats)
                            .unwrap()
                            .execute_batch(
                                "CREATE TRIGGER refuse_stats BEFORE UPDATE ON dispatch_rewards
                            BEGIN SELECT RAISE(ABORT,'fixture statistics finalization'); END;",
                            )
                            .unwrap();
                    }
                    if fault == Fault::ReceiptFinalize {
                        Connection::open(&server_journal).unwrap().execute_batch("CREATE TRIGGER refuse_claim BEFORE UPDATE ON dispatch_claim_receipts_v1
                            WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'fixture receipt finalization'); END;").unwrap();
                    }
                    if fault == Fault::CancelAfterAck {
                        remote_cancel.cancel();
                    }
                    json!({"flag":if fault==Fault::Rejected {0}else{1},"msg":"","order_list":ids.into_iter().map(|id| json!({"order_id":id})).collect::<Vec<_>>()})
                }
                _ => unreachable!(),
            };
            let mut response = if command == 23806 && fault == Fault::TailAck {
                let mut body =
                    codec::encode_fields(&codec.schema.recv["23806"], &reply, 0).unwrap();
                body.push(0);
                codec::frame(23806, &body).unwrap()
            } else {
                frame(&codec, command, &reply)
            };
            if command == 1199 && commands.len() == 1 {
                pushes.extend(response);
                response = pushes;
            } else {
                response.extend(pushes);
            }
            if stream.write_all(&response).await.is_err() {
                break;
            }
        }
        commands
    });
    let session = Session::connect(
        address,
        Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
        &cancel,
    )
    .await
    .unwrap();
    let result = execute(
        &session,
        &journal,
        &identity,
        &cancel,
        &admission,
        &journal_path,
    )
    .await;
    session.close().await;
    let commands = peer.await.unwrap();
    for thread in wait_threads.lock().unwrap().drain(..) {
        thread.join().unwrap();
    }
    Run { result, commands }
}
#[cfg(windows)]
#[tokio::test]
async fn signed_native_batch_confirms_two_orders_with_one_empty_request() {
    let folder = tempfile::tempdir().unwrap();
    let observed = run(folder.path(), Fault::None, false, false, None).await;
    assert_eq!(
        observed.result.kind,
        Kind::Completed,
        "{}",
        observed.result.detail
    );
    assert_eq!(observed.result.done, 2);
    assert_eq!(
        observed.commands.iter().filter(|id| **id == 23806).count(),
        1
    );
    let db = Connection::open(folder.path().join("free-rewards-v1.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "confirmed"
    );
}
#[cfg(windows)]
#[tokio::test]
async fn subset_settles_exact_count_and_never_chases_remaining_orders() {
    let folder = tempfile::tempdir().unwrap();
    let observed = run(folder.path(), Fault::Partial, false, false, None).await;
    assert_eq!(observed.result.kind, Kind::Failed);
    assert_eq!(observed.result.done, 1);
    assert_eq!(observed.result.remaining_rewards, 1);
    assert_eq!(
        observed.commands.iter().filter(|id| **id == 23806).count(),
        1
    );
}
#[cfg(windows)]
#[tokio::test]
async fn dry_and_disabled_routes_never_create_a_reward_receipt_or_send_claims() {
    for (dry, disabled) in [(true, false), (false, true)] {
        let folder = tempfile::tempdir().unwrap();
        let observed = run(folder.path(), Fault::None, dry, disabled, None).await;
        assert_eq!(observed.result.done, 0);
        assert!(!observed.commands.contains(&23806));
        assert!(!folder.path().join("free-rewards-v1.sqlite3").exists());
        if disabled {
            assert!(observed.commands.iter().all(|command| *command == 1199));
        }
    }
}
#[cfg(windows)]
#[tokio::test]
async fn original_changed_maturing_push_source_role_day_cancel_stops_before_wire() {
    for fault in [
        Fault::PushBefore,
        Fault::Mature,
        Fault::Source,
        Fault::Legacy,
        Fault::Role,
        Fault::Day,
        Fault::Cancel,
        Fault::ForeignServer,
        Fault::Name,
        Fault::ReserveWait,
        Fault::AttemptWait,
        Fault::FinalQueue,
    ] {
        let folder = tempfile::tempdir().unwrap();
        let observed = run(folder.path(), fault, false, false, None).await;
        assert_eq!(observed.result.kind, Kind::Failed, "{fault:?}");
        assert_eq!(observed.result.done, 0, "{fault:?}");
        assert!(!observed.commands.contains(&23806), "{fault:?}");
    }
}
#[cfg(windows)]
#[tokio::test]
async fn bad_ack_unknown_eof_or_changed_independent_state_keeps_attempted_fence() {
    for fault in [
        Fault::Foreign,
        Fault::Duplicate,
        Fault::Empty,
        Fault::Rejected,
        Fault::NoRemoval,
        Fault::Counter,
        Fault::PushAfter,
        Fault::Eof,
        Fault::CancelAfterAck,
        Fault::TailAck,
    ] {
        let folder = tempfile::tempdir().unwrap();
        let observed = run(folder.path(), fault, false, false, None).await;
        assert_eq!(observed.result.kind, Kind::Failed, "{fault:?}");
        assert_eq!(observed.result.done, 0, "{fault:?}");
        assert_eq!(
            observed.commands.iter().filter(|id| **id == 23806).count(),
            1,
            "{fault:?}"
        );
        let db = Connection::open(folder.path().join("free-rewards-v1.sqlite3")).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            "attempted",
            "{fault:?}"
        );
    }
}
#[cfg(windows)]
#[tokio::test]
async fn terminal_receipt_failure_preserves_independently_known_count_and_unresolved_fence() {
    let folder = tempfile::tempdir().unwrap();
    let observed = run(folder.path(), Fault::ReceiptFinalize, false, false, None).await;
    assert_eq!(observed.result.kind, Kind::Failed);
    assert_eq!(observed.result.done, 2);
    assert_eq!(observed.result.remaining_rewards, 0);
    assert!(observed
        .result
        .detail
        .contains("terminal receipt persistence failed"));
    assert_eq!(
        observed.commands.iter().filter(|id| **id == 23806).count(),
        1
    );
    assert!(observed
        .result
        .evidence
        .iter()
        .any(|row| row["command"] == 23806
            && row["confirmed"] == true
            && row["receiptPersisted"] == false));
    assert!(observed
        .result
        .evidence
        .iter()
        .any(|row| row["kind"] == "dispatch-receipt-warning"
            && row["nativeClaimRemainsKnown"] == true
            && row["receiptRemainsUnresolved"] == true
            && row["orders"] == 2));
    let path = folder.path().join("free-rewards-v1.sqlite3");
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "attempted"
    );
    assert_eq!(
        db.query_row(
            "SELECT after_json FROM dispatch_claim_receipts_v1",
            [],
            |row| row.get::<_, Option<String>>(0)
        )
        .unwrap(),
        None
    );
    let statistics =
        Connection::open(folder.path().join("source/diamond_spending.sqlite3")).unwrap();
    assert_eq!(
        statistics
            .query_row(
                "SELECT COUNT(*) FROM dispatch_rewards WHERE state='confirmed'",
                [],
                |row| row.get::<_, usize>(0)
            )
            .unwrap(),
        0
    );
}
#[cfg(windows)]
#[tokio::test]
async fn statistics_failure_after_settlement_preserves_native_count_and_receipt() {
    let folder = tempfile::tempdir().unwrap();
    let observed = run(folder.path(), Fault::StatFinalize, false, false, None).await;
    assert_eq!(
        observed.result.kind,
        Kind::Completed,
        "{}",
        observed.result.detail
    );
    assert_eq!(observed.result.done, 2);
    assert!(observed
        .result
        .evidence
        .iter()
        .any(|row| row["kind"] == "dispatch-statistics-warning"
            && row["nativeClaimRemainsSettled"] == true));
    let db = Connection::open(folder.path().join("free-rewards-v1.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "confirmed"
    );
}
#[cfg(windows)]
#[tokio::test]
async fn cancellation_or_eof_at_every_list_boundary_never_replays_or_counts_a_read() {
    for boundary in 1..=6 {
        for fault in [Fault::ReadEof(boundary), Fault::ReadCancel(boundary)] {
            let folder = tempfile::tempdir().unwrap();
            let observed = run(folder.path(), fault, false, false, None).await;
            assert_eq!(observed.result.kind, Kind::Failed, "{fault:?}");
            assert_eq!(observed.result.done, 0, "{fault:?}");
            assert!(
                observed.commands.iter().filter(|id| **id == 23806).count() <= 1,
                "{fault:?}"
            );
        }
    }
}
#[cfg(windows)]
#[tokio::test]
async fn unchanged_real_sql_waits_preserve_the_original_batch_without_changing_clock_rules() {
    for fault in [Fault::ReserveStable, Fault::AttemptStable] {
        let folder = tempfile::tempdir().unwrap();
        let observed = run(folder.path(), fault, false, false, None).await;
        assert_eq!(
            observed.result.kind,
            Kind::Completed,
            "{}",
            observed.result.detail
        );
        assert_eq!(observed.result.done, 2);
        assert_eq!(
            observed.commands.iter().filter(|id| **id == 23806).count(),
            1
        );
    }
}
#[cfg(windows)]
#[tokio::test]
async fn detached_engine_account_or_journal_cannot_replace_original_execution_admission() {
    let folder = tempfile::tempdir().unwrap();
    let wrong = Journal::new(&folder.path().join("foreign/free-rewards-v1.sqlite3"));
    let observed = run(folder.path(), Fault::None, false, false, Some(wrong)).await;
    assert_eq!(observed.result.kind, Kind::Failed);
    assert!(!observed.commands.contains(&23806));
    assert!(!folder.path().join("foreign").exists());
    let folder = tempfile::tempdir().unwrap();
    let observed = run(folder.path(), Fault::WrongIdentity, false, false, None).await;
    assert_eq!(observed.result.kind, Kind::Failed);
    assert!(!observed.commands.contains(&23800));
    assert!(!observed.commands.contains(&23806));
}
#[cfg(windows)]
#[tokio::test]
async fn every_preparation_list_boundary_rechecks_actor_day_source_legacy_and_maturation() {
    for boundary in 2..=5 {
        for change in [
            Change::Role,
            Change::Server,
            Change::Name,
            Change::Day,
            Change::Cancel,
            Change::Source,
            Change::Legacy,
            Change::Push,
            Change::Mature,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let observed = run(
                folder.path(),
                Fault::AtRead(boundary, change),
                false,
                false,
                None,
            )
            .await;
            assert_eq!(
                observed.result.kind,
                Kind::Failed,
                "boundary {boundary}: {change:?}"
            );
            assert_eq!(observed.result.done, 0);
            assert!(
                !observed.commands.contains(&23806),
                "boundary {boundary}: {change:?}"
            );
        }
    }
}
#[cfg(windows)]
#[tokio::test]
async fn context_loss_during_terminal_sql_keeps_already_settled_count_and_statistics_warning() {
    for fault in [Fault::ConfirmCancel, Fault::ConfirmSource] {
        let folder = tempfile::tempdir().unwrap();
        let observed = run(folder.path(), fault, false, false, None).await;
        assert_eq!(observed.result.kind, Kind::Failed);
        assert_eq!(observed.result.done, 2);
        assert!(observed
            .result
            .evidence
            .iter()
            .any(|row| row["kind"] == "dispatch-statistics-warning"
                && row["nativeClaimRemainsSettled"] == true));
        let db = Connection::open(folder.path().join("free-rewards-v1.sqlite3")).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            "confirmed"
        );
    }
}

#[cfg(windows)]
#[path = "dispatch_claim_durable_tests.rs"]
mod durable_tests;

#[cfg(all(test, windows))]
#[path = "dispatch_claim_schema_actor_tests.rs"]
mod schema_boundary_tests;
