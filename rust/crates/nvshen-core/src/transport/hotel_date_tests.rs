#![cfg(windows)]
use super::*;
use crate::{
    codec::Field,
    economic_callers::ExecutionAdmission,
    free_rewards::hotel_date::rules::Rules,
    free_rewards::{Engine, Kind},
    login::gateway::Role,
    receipts::Journal,
    settings::Store,
};
const NOW: i64 = 1793621877;
const WAIT: Duration = Duration::from_secs(9);

fn fixture_clock_time(elapsed: Duration) -> i64 {
    // Do not manufacture a rollback when an integer reply crosses a tick in transit.
    NOW + elapsed.as_secs() as i64 + i64::from(elapsed.subsec_nanos() != 0)
}

#[test]
fn fixture_clock_integer_reply_crossing_a_receive_tick_does_not_invent_a_rollback() {
    for micros in [0, 1, 999_900, 1_000_000, 1_000_001, 1_999_900] {
        let emitted = Duration::from_micros(micros);
        let received = emitted + Duration::from_micros(200);
        assert!(fixture_clock_time(emitted) >= NOW + received.as_secs() as i64);
        assert!(fixture_clock_time(emitted) <= NOW + emitted.as_secs() as i64 + 1);
    }
    assert_eq!(fixture_clock_time(Duration::ZERO), NOW);
    assert_eq!(fixture_clock_time(Duration::from_secs(1)), NOW + 1);
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    SplitRoster,
    FragmentedRoster,
    TruncatedRoster,
    NoPositive,
    Duplicate,
    WrongBid,
    QuotaTooHigh,
    StartReject,
    StartSkip,
    NodeReject,
    WrongReward,
    WrongPoint,
    WrongChain,
    Unchanged,
    ExtraDecrement,
    StaleAck,
    Source,
    Settings,
    Role,
    Day,
    Rollback,
    SqlReserve,
    SqlPrepare,
    QueueQuota,
    QueueRoster,
    NodeEof,
    NodePartial,
    NodeTimeout,
    NodeCancel,
    NodeReceiptFailure,
    RunReceiptFailure,
    FinalError,
    SecondStartFailure,
    ReceiptChanged,
    SqlRunReserve,
    DelayedQuota,
    ResumeLast,
    ResumeWrongPoints,
    LoveInfoPush,
    PartnerUpdate,
    UpdateDuringQuota,
    PartnerReplaced,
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
fn roster(fault: Fault, reads: usize) -> Value {
    let bid = if fault == Fault::NoPositive {
        1
    } else if fault == Fault::QueueRoster && reads >= 6 {
        10503
    } else {
        10512
    };
    let mut rows = vec![json!({"partner_id":42,"bid":bid})];
    if fault == Fault::PartnerReplaced && reads > 1 {
        rows[0]["partner_id"] = json!(43);
    }
    if fault == Fault::Duplicate {
        rows.push(json!({"partner_id":42,"bid":10503}));
    }
    json!({"sort_type":0,"num":1000,"buy_num":0,"partners":rows})
}
async fn request(peer: &mut TcpStream, codec: &Codec) -> Result<Option<(u16, Value)>, String> {
    let mut header = [0; 4];
    if peer
        .read(&mut header[..1])
        .await
        .map_err(|error| error.to_string())?
        == 0
    {
        return Ok(None);
    }
    peer.read_exact(&mut header[1..])
        .await
        .map_err(|error| error.to_string())?;
    let size = u32::from_be_bytes(header) as usize;
    if !(2..=4096).contains(&size) {
        return Err("Invalid fixture request size".into());
    }
    let mut body = vec![0; size];
    peer.read_exact(&mut body)
        .await
        .map_err(|error| error.to_string())?;
    let command = u16::from_be_bytes(body[..2].try_into().unwrap());
    let fields = codec
        .schema
        .send
        .get(&command.to_string())
        .ok_or("Unknown fixture command")?;
    let mut position = 0;
    let value = codec::decode_fields(fields, &body[2..], &mut position, 0)
        .map_err(|error| error.to_string())?;
    if position != size - 2 {
        return Err("Fixture request has a tail".into());
    }
    Ok(Some((command, value)))
}
#[derive(Default)]
struct Report {
    commands: Vec<(u16, Value)>,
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
    quota: u8,
}
type DateResponseBoundary =
    Box<dyn FnMut(u16, usize, &Control, &mut Vec<u8>, &std::net::TcpStream) -> Result<(), String>>;
std::thread_local! {
    static DATE_RESPONSE_BOUNDARY:std::cell::RefCell<Option<DateResponseBoundary>>=
        const{std::cell::RefCell::new(None)};
}
fn set_date_response_boundary(boundary: Option<DateResponseBoundary>) {
    DATE_RESPONSE_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
}
fn date_response_boundary(
    command: u16,
    reads: usize,
    control: &Control,
    response: &mut Vec<u8>,
    peer: &std::net::TcpStream,
) -> Result<(), String> {
    DATE_RESPONSE_BOUNDARY.with(|slot| {
        slot.borrow_mut().as_mut().map_or(Ok(()), |boundary| {
            boundary(command, reads, control, response, peer)
        })
    })
}
async fn serve(peer: TcpStream, fault: Fault, control: Control) -> Report {
    serve_date(peer, fault, control, None).await
}

async fn serve_date(mut peer: TcpStream, fault: Fault, control: Control, manual_day: Option<u32>) -> Report {
    let original = peer.into_std().unwrap();
    let boundary_peer = original.try_clone().unwrap();
    peer = TcpStream::from_std(original).unwrap();
    let codec = Codec::bundled().unwrap();
    let rules = Rules::bundled().unwrap();
    let mut report = Report::default();
    let mut reads = 0;
    let mut rosters = 0;
    let mut starts = 0;
    let mut nodes = 0;
    let mut quota = control.quota;
    let mut point = 0;
    if matches!(fault, Fault::ResumeLast | Fault::ResumeWrongPoints) {
        quota -= 1;
        nodes = 3;
        point = if fault == Fault::ResumeLast { 400 } else { 399 };
    }
    let mut daily_submitted = false;
    let mut delayed = fixture03::DelayedRun::default();
    let sql_fixture = match fixture03::sql_fixture(fault, &control) {
        Ok(value) => value,
        Err(error) => {
            report.errors.push(error);
            return report;
        }
    };
    loop {
        let incoming = tokio::time::timeout(WAIT, request(&mut peer, codec)).await;
        let (command, value) = match incoming {
            Ok(Ok(Some(row))) => row,
            Ok(Ok(None)) => {
                report.clean = true;
                break;
            }
            Ok(Err(error)) => {
                report.errors.push(error);
                break;
            }
            Err(_) => {
                report.errors.push("Fixture deadline".into());
                break;
            }
        };
        if command == 1197 {
            continue;
        }
        report.commands.push((command, value.clone()));
        let mut response = match command {
            1199 => frame(
                1199,
                json!({"time":fixture_clock_time(control.origin.elapsed()) - NOW + manual_day.map_or(NOW, i64::from)
                +if fault==Fault::Day{86400}else if fault==Fault::Rollback{-10}else{0}}),
            ),
            10400 if manual_day.is_some() => {
                let day = manual_day.unwrap();
                let rows = crate::tasks::daily_task_ids().into_iter().map(|id| {
                    if id == 90025 {
                        json!({"id":id,"finish":if daily_submitted {2} else {u8::from(nodes == 4)},
                            "accept_time":day,"progress":[{"id":-7,"finish":u8::from(nodes == 4),
                            "target":0,"target_val":1,"value":u32::from(nodes == 4),"ext_data":[]}]})
                    } else {
                        json!({"id":id,"finish":2,"accept_time":day,"progress":[]})
                    }
                }).collect::<Vec<_>>();
                frame(10400, json!({"quest_list":rows}))
            }
            10406 if manual_day.is_some() => {
                assert_eq!(value, json!({"id":90025}));
                assert_eq!(nodes, 4);
                assert!(!daily_submitted);
                daily_submitted = true;
                frame(10406, json!({"id":90025,"flag":1,"msg":""}))
            }
            20300 if manual_day.is_some() => frame(20300,
                json!({"activity_box":([25,50,75,100].map(|activity| json!({"activity":activity})))})),
            11025 => {
                rosters += 1;
                if matches!(fault, Fault::FragmentedRoster | Fault::TruncatedRoster) {
                    let mut first = frame(11025,
                        json!({"sort_type":0,"num":1000,"buy_num":0,"partners":[]}));
                    let next = frame(11025, roster(Fault::None, rosters));
                    first.extend_from_slice(&next[..7]);
                    peer.write_all(&first).await.unwrap();
                    if fault == Fault::TruncatedRoster {
                        continue;
                    }
                    tokio::time::sleep(Duration::from_millis(35)).await;
                    peer.write_all(&next[7..]).await.unwrap();
                    continue;
                }
                if fault == Fault::SplitRoster {
                    let mut bytes = frame(
                        11025,
                        json!({"sort_type":0,"num":1000,"buy_num":0,"partners":[]}),
                    );
                    bytes.extend(frame(11025, roster(Fault::None, rosters)));
                    bytes
                } else {
                    frame(11025, roster(fault, rosters))
                }
            }
            11027 => {
                reads += 1;
                if value != json!({"partner_id":10512}) {
                    report.errors.push("Instance ID used instead of BID".into());
                    break;
                }
                if fault == Fault::FinalError && reads >= 4 {
                    let _ = peer.shutdown().await;
                    report.clean = true;
                    break;
                }
                let mut observed = if fault == Fault::QuotaTooHigh {
                    6
                } else {
                    quota
                };
                if fault == Fault::DelayedQuota {
                    observed = delayed.observed(quota);
                }
                if fault == Fault::QueueQuota && reads >= 2 {
                    observed = observed.saturating_sub(1);
                }
                if nodes >= 4 && fault == Fault::Unchanged {
                    observed = control.quota;
                }
                if nodes >= 4 && fault == Fault::ExtraDecrement {
                    observed = observed.saturating_sub(1);
                }
                frame(
                    11027,
                    json!({"partner_id":if fault==Fault::WrongBid{42}else{10512},"plot_num":observed,"max_times":5,"cur_unlock_point":point}),
                )
            }
            11023 => {
                starts += 1;
                if value["partner_bid"] != 10512
                    || !rules
                        .plots
                        .contains_key(&(value["plot_id"].as_u64().unwrap() as u32))
                {
                    report.errors.push("Wrong original date target".into());
                    break;
                }
                if quota == 0 {
                    report.errors.push("Date started with zero quota".into());
                    break;
                }
                if fault == Fault::DelayedQuota {
                    if let Err(error) = delayed.start(&value, quota) {
                        report.errors.push(error);
                        break;
                    }
                }
                quota -= 1;
                frame(
                    11023,
                    json!({"code":if fault==Fault::StartReject||fault==Fault::SecondStartFailure&&starts==2{0}else{1},
                    "msg":"","skip":if fault==Fault::StartSkip{1-value["skip"].as_u64().unwrap()}else{value["skip"].as_u64().unwrap()}}),
                )
            }
            11024 => {
                nodes += 1;
                let plot = value["plot_id"].as_u64().unwrap() as u32;
                let id = value["progress"].as_u64().unwrap() as u32;
                if value["partner_bid"] != 10512 {
                    report.errors.push("Wrong node BID".into());
                    break;
                }
                let node = rules.node(plot, id).unwrap();
                if node.reward.is_empty() {
                    report.errors.push("Non-reward node sent".into());
                    break;
                }
                if fault == Fault::DelayedQuota {
                    if let Err(error) = delayed.node(&value) {
                        report.errors.push(error);
                        break;
                    }
                }
                point += node.point;
                if nodes == 2 {
                    match fault {
                        Fault::NodeEof => {
                            let _ = peer.shutdown().await;
                            report.clean = true;
                            break;
                        }
                        Fault::NodePartial => {
                            let response = frame(
                                11024,
                                json!({"code":1,"msg":"","add_point":node.point,"total_point":point,"rewards":[]}),
                            );
                            let _ = peer.write_all(&response[..7]).await;
                            let _ = peer.shutdown().await;
                            report.clean = true;
                            break;
                        }
                        Fault::NodeTimeout => continue,
                        Fault::NodeCancel => {
                            control.cancel.cancel();
                            continue;
                        }
                        Fault::NodeReceiptFailure => {
                            let db = rusqlite::Connection::open(&control.journal).unwrap();
                            db.execute_batch("CREATE TRIGGER deny_date_node BEFORE UPDATE OF state ON hotel_date_steps
                                WHEN NEW.state='confirmed' AND NEW.idx=2
                                BEGIN SELECT RAISE(ABORT,'fixture node save failure'); END;").unwrap();
                        }
                        _ => {}
                    }
                }
                if fault == Fault::RunReceiptFailure && nodes == 4 {
                    let db = rusqlite::Connection::open(&control.journal).unwrap();
                    db.execute_batch("CREATE TRIGGER deny_date_run BEFORE UPDATE OF state ON hotel_date_runs
                        WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'fixture run save failure'); END;").unwrap();
                }
                let reward = if fault == Fault::WrongReward {
                    json!([{"item_id":3,"item_num":999}])
                } else {
                    json!(node
                        .reward
                        .iter()
                        .map(|row| json!({"item_id":row[0],"item_num":row[1]}))
                        .collect::<Vec<_>>())
                };
                frame(
                    11024,
                    json!({"code":if fault==Fault::NodeReject{0}else{1},"msg":"",
                    "add_point":node.point+if fault==Fault::WrongPoint{1}else{0},
                    "total_point":point+if fault==Fault::WrongChain&&nodes==2{1}else{0},"rewards":reward}),
                )
            }
            _ => match public38_fixture::extra_response(command) {
                Some(response) => response,
                None => {
                    report
                        .errors
                        .push(format!("Forbidden fixture command {command}"));
                    break;
                }
            },
        };
        if command == 11024 && matches!(fault, Fault::PartnerUpdate | Fault::PartnerReplaced) {
            response.extend(frame(11007, json!({})));
        }
        if command == 11024 && fault == Fault::LoveInfoPush {
            response.extend(frame(11027,json!({"partner_id":10512,"plot_num":quota,"cur_unlock_point":point})));
        }
        if command == 11027 && reads == 2 {
            match fault {
                Fault::UpdateDuringQuota => {
                    let mut prefix = frame(11007, json!({}));
                    prefix.extend(frame(11007, json!({})));
                    prefix.extend(response);
                    response = prefix;
                }
                Fault::Day | Fault::Rollback => {
                    let mut prefix = frame(1199, json!({"time":if fault==Fault::Day {NOW+86400} else {NOW-10}}));
                    prefix.extend(response);
                    response = prefix;
                }
                Fault::QueueRoster => {
                    let mut prefix = frame(11025, roster(Fault::QueueRoster, 6));
                    prefix.extend(response);
                    response = prefix;
                }
                Fault::Source => {
                    let mut bytes = std::fs::read(&control.source).unwrap();
                    bytes.push(b' ');
                    std::fs::write(&control.source, bytes).unwrap();
                }
                Fault::Settings => {
                    control.store.inject_external_change_for_test(control.revision.as_deref(),|document| {document["params"]["date"]["times"]=json!(0);}).unwrap();
                }
                Fault::Role => {
                    let mut prefix = frame(
                        10301,
                        json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80}),
                    );
                    prefix.extend(response);
                    response = prefix;
                }
                _ => {}
            }
        }
        if command == 11027 && reads == 2 && fault == Fault::StaleAck {
            let mut prefix = frame(
                11024,
                json!({"code":1,"msg":"","add_point":100,"total_point":100,"rewards":[]}),
            );
            prefix.extend(response);
            response = prefix;
        }
        if command == 11027 && reads == 2 && fault == Fault::ReceiptChanged {
            let db = rusqlite::Connection::open(&control.journal).unwrap();
            db.execute_batch("UPDATE hotel_date_runs SET target_json='{}'")
                .unwrap();
        }
        if let Err(error) =
            date_response_boundary(command, reads, &control, &mut response, &boundary_peer)
        {
            report.errors.push(error);
            break;
        }
        if let Err(error) = peer.write_all(&response).await {
            report.errors.push(error.to_string());
            break;
        }
    }
    if let Some(fixture) = sql_fixture {
        match fixture.finish() {
            Ok(observed) => {
                report.sql_hold = observed.held_and_contended
                    && observed.worker_joined
                    && observed.busy_callbacks > 0;
                eprintln!(
                    "DATE38_SQL_FIXTURE stage={} event=joined callbacks={}",
                    observed.stage, observed.busy_callbacks
                );
            }
            Err(error) => report.errors.push(error),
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
    let joined = match tokio::time::timeout(WAIT, &mut actor).await {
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
                    errors: vec!["Peer cleanup timeout".into()],
                    ..Report::default()
                },
                false,
            )
        }
    };
    (report, closed && joined && peer_join)
}
async fn run(options: Value, fault: Fault, quota: u8) -> Run {
    let source = tempfile::tempdir().unwrap();
    let path = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"date":options})).unwrap(),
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
    actor.heartbeat_interval = Duration::from_secs(3600);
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
        .hotel_date_origin("fixture", "fixture", &role, &session, &scope, &clock)
        .unwrap();
    let cancel = CancellationToken::new();
    let control = Control {
        source: source.path().join("task_params.json"),
        journal: path.path().join("free-rewards-v1.sqlite3"),
        store,
        revision: saved.revision,
        cancel: cancel.clone(),
        origin,
        quota,
    };
    let actor = tokio::spawn(actor.run());
    let peer = tokio::spawn(serve(peer, fault, control));
    let journal = Journal::new(&path.path().join("free-rewards-v1.sqlite3"));
    let engine = Engine::new(&session, &journal, admission.identity(), &cancel).unwrap();
    let summary = engine.hotel_date(admission.clone()).await;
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
        .all(|(command, _)| [1199, 11025, 11027, 11023, 11024].contains(command)));
    assert!(!run.path.path().join("diamond_spending.sqlite3").exists());
}
fn writes(run: &Run, command: u16) -> usize {
    run.report
        .commands
        .iter()
        .filter(|(value, _)| *value == command)
        .count()
}
fn known_nodes(run: &Run) -> usize {
    run.summary
        .evidence
        .iter()
        .filter_map(|value| value.get("knownNodeActions").and_then(Value::as_u64))
        .map(|value| value as usize)
        .sum()
}
#[tokio::test]
async fn partner_update_during_quota_refreshes_once() {
    let r = run(json!({"times":1}), Fault::UpdateDuringQuota, 5).await;
    cleanup(&r);
    assert_eq!(r.summary.done, 1, "{}", r.summary.detail);
    assert_eq!(writes(&r,11025),2);
    assert_eq!(writes(&r,11023),1);
    assert_eq!(writes(&r,11024),4);
}
#[tokio::test]
async fn partner_update_rechecks_without_restarting() {
    let r = run(json!({"times":1}), Fault::PartnerUpdate, 5).await;
    cleanup(&r);
    assert_eq!(r.summary.done, 1, "{}", r.summary.detail);
    assert_eq!(writes(&r,11023),1);
    assert_eq!(writes(&r,11024),4);
    assert!(writes(&r,11025)>1);
}
#[tokio::test]
async fn partner_update_rejects_replacement() {
    let r = run(json!({"times":1}), Fault::PartnerReplaced, 5).await;
    cleanup(&r);
    assert_eq!(r.summary.done,0);
    assert!(writes(&r,11025)>1);
    assert_eq!(writes(&r,11024),1);
}
#[tokio::test]
async fn love_info_push_between_nodes_uses_updated_quota_without_restarting() {
    let result = run(json!({"times":1,"partner":10512,"plot":103}), Fault::LoveInfoPush, 4).await;
    cleanup(&result);
    assert_eq!(result.summary.done, 1, "{}", result.summary.detail);
    assert_eq!(writes(&result,11023), 1);
    assert_eq!(writes(&result,11024), 4);
    assert_eq!(known_nodes(&result),4);
}
#[tokio::test]
async fn five_dates_do_not_query_the_clock_per_node() {
    let result = run(json!({"times":5,"partner":10512,"plot":103}), Fault::None, 5).await;
    cleanup(&result);
    assert_eq!(result.summary.done, 5, "{}", result.summary.detail);
    assert_eq!(writes(&result, 11023), 5);
    assert_eq!(writes(&result, 11024), 20);
    assert_eq!(writes(&result, 11025), 5);
    assert!(writes(&result, 1199) < 5);
}
#[tokio::test]
async fn complete_original_run_claims_only_four_ordered_nodes_then_independent_quota() {
    let run = run(json!({"times":1}), Fault::None, 5).await;
    cleanup(&run);
    assert_eq!(run.summary.kind, Kind::Completed, "{}", run.summary.detail);
    assert_eq!(run.summary.done, 1);
    assert_eq!(writes(&run, 11025), 1);
    assert_eq!(writes(&run, 11027), 4);
    assert_eq!(writes(&run, 11023), 1);
    assert_eq!(writes(&run, 11024), 4);
    assert_eq!(known_nodes(&run), 4);
    let nodes = run
        .report
        .commands
        .iter()
        .filter(|(command, _)| *command == 11024)
        .map(|(_, value)| value["progress"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(nodes, [13, 21, 27, 40]);
    let db = rusqlite::Connection::open(run.path.path().join("free-rewards-v1.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM hotel_date_runs", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "confirmed"
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM hotel_date_steps WHERE state='confirmed'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        5
    );
}
#[tokio::test]
async fn delayed_native_quota_change_is_allowed_until_exact_independent_final_decrement() {
    let run = run(json!({"times":1}), Fault::DelayedQuota, 5).await;
    cleanup(&run);
    assert_eq!(run.summary.kind, Kind::Completed, "{}", run.summary.detail);
    assert_eq!(run.summary.done, 1);
    assert_eq!(writes(&run, 11023), 1);
    assert_eq!(writes(&run, 11024), 4);
}
#[tokio::test]
async fn original_tiers_keep_order_and_stop_at_remaining_native_quota() {
    let options = json!({"tiers":[{"id":"first","plot":104,"times":1,"dia":200},{"id":"second","plot":103,"times":2,"dia":200}]});
    let run = run(options, Fault::None, 2).await;
    cleanup(&run);
    assert_eq!(run.summary.done, 2);
    let plots = run
        .report
        .commands
        .iter()
        .filter(|(command, _)| *command == 11023)
        .map(|(_, value)| value["plot_id"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(plots, [104, 103]);
    assert_eq!(writes(&run, 11023), 2);
}
#[tokio::test]
async fn zero_empty_disabled_preview_and_skip_never_add_unselected_nodes() {
    for options in [
        json!({"times":0}),
        json!({"tiers":[]}),
        json!({"tiers":[{"plot":103,"times":5,"enabled":false}]}),
    ] {
        let run = run(options, Fault::None, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Skipped);
        assert!(run.report.commands.is_empty());
        assert!(!run.path.path().join("free-rewards-v1.sqlite3").exists());
    }
    let preview = run(json!({"dry_run":true}), Fault::None, 3).await;
    cleanup(&preview);
    assert_eq!(preview.summary.kind, Kind::Queried);
    assert_eq!(writes(&preview, 11023), 0);
    assert!(!preview.path.path().join("free-rewards-v1.sqlite3").exists());
    let skip = run(json!({"times":1,"skip":true}), Fault::None, 5).await;
    cleanup(&skip);
    assert_eq!(skip.summary.done, 1);
    assert_eq!(writes(&skip, 11024), 0);
    let zero = run(json!({"times":1}), Fault::None, 0).await;
    cleanup(&zero);
    assert_eq!(zero.summary.done, 0);
    assert_eq!(writes(&zero, 11023), 0);
}
#[tokio::test]
async fn date_roster_fragmented_second_page_reads_zero_quota_without_repeating() {
    let result = run(json!({"times":5,"partner":10512}), Fault::FragmentedRoster, 0).await;
    cleanup(&result);
    assert_eq!(result.summary.kind, Kind::Ready, "{}", result.summary.detail);
    assert_eq!(result.summary.done, 0);
    assert_eq!(result.report.commands.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>(),
               [11025, 11027]);
}

#[tokio::test]
async fn date_roster_truncated_second_page_times_out_without_any_action() {
    let result = run(json!({"times":5,"partner":10512}), Fault::TruncatedRoster, 5).await;
    cleanup(&result);
    assert_eq!(result.summary.kind, Kind::Failed);
    assert!(result.summary.detail.contains("超时"), "{}", result.summary.detail);
    assert_eq!(result.report.commands.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>(),
               [11025]);
}

#[tokio::test]
async fn positive_partial_roster_fallback_works_without_false_absence_or_duplicate_instances() {
    let split = run(json!({"times":1,"partner":10503}), Fault::SplitRoster, 5).await;
    cleanup(&split);
    assert_eq!(split.summary.done, 1);
    let none = run(json!({"times":1}), Fault::NoPositive, 5).await;
    cleanup(&none);
    assert_eq!(none.summary.kind, Kind::Queried);
    assert_eq!(writes(&none, 11023), 0);
    let duplicate = run(json!({"times":1}), Fault::Duplicate, 5).await;
    cleanup(&duplicate);
    assert_eq!(duplicate.summary.kind, Kind::Failed);
    assert_eq!(writes(&duplicate, 11023), 0);
}
#[tokio::test]
async fn native_wrong_bid_quota_role_day_clock_source_and_revision_stop_before_start() {
    for fault in [
        Fault::WrongBid,
        Fault::QuotaTooHigh,
        Fault::Role,
        Fault::Day,
        Fault::Rollback,
        Fault::Source,
        Fault::Settings,
    ] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(writes(&run, 11023), 0);
    }
}
#[tokio::test]
async fn exact_start_ack_and_skip_are_required_without_retry_or_node_claim() {
    for fault in [Fault::StartReject, Fault::StartSkip] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(writes(&run, 11023), 1);
        assert_eq!(writes(&run, 11024), 0);
        assert_eq!(run.summary.done, 0);
    }
}
#[tokio::test]
async fn configured_rewards_points_and_cumulative_chain_refuse_extra_nodes() {
    for fault in [
        Fault::NodeReject,
        Fault::WrongReward,
        Fault::WrongPoint,
        Fault::WrongChain,
    ] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(run.summary.done, 0);
        assert_eq!(writes(&run, 11023), 1);
        assert_eq!(
            writes(&run, 11024),
            if fault == Fault::WrongChain { 2 } else { 1 }
        );
        assert_eq!(known_nodes(&run), usize::from(fault == Fault::WrongChain));
    }
}
#[tokio::test]
async fn all_node_acks_without_exact_one_quota_decrement_do_not_complete_run() {
    for fault in [Fault::Unchanged, Fault::ExtraDecrement] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(run.summary.done, 0);
        assert_eq!(known_nodes(&run), 4);
        assert_eq!(writes(&run, 11024), 4);
    }
}
#[tokio::test]
async fn both_actual_sql_waits_and_final_actor_queue_preserve_original_target() {
    for fault in [
        Fault::SqlRunReserve,
        Fault::SqlReserve,
        Fault::SqlPrepare,
        Fault::QueueQuota,
        Fault::QueueRoster,
        Fault::StaleAck,
        Fault::ReceiptChanged,
    ] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(writes(&run, 11023), 0);
        if [Fault::SqlRunReserve, Fault::SqlReserve, Fault::SqlPrepare].contains(&fault) {
            assert!(run.report.sql_hold);
            let stage = if fault == Fault::SqlRunReserve {
                "run-reserve"
            } else if fault == Fault::SqlReserve {
                "step-reserve"
            } else {
                "step-prepare"
            };
            let maximum = run
                .summary
                .evidence
                .iter()
                .filter_map(|value| value["receiptWaits"].as_array())
                .flatten()
                .filter(|value| value["stage"] == stage)
                .filter_map(|value| value["elapsedMillis"].as_u64())
                .max()
                .unwrap_or(0);
            assert!(
                maximum >= 100,
                "Original SQLite boundary did not actually wait: {stage} {maximum}"
            );
        }
    }
}
#[tokio::test]
async fn eof_partial_timeout_and_cancel_after_first_node_keep_prefix_and_active_run_unknown() {
    for fault in [
        Fault::NodeEof,
        Fault::NodePartial,
        Fault::NodeTimeout,
        Fault::NodeCancel,
    ] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(run.summary.done, 0);
        assert_eq!(known_nodes(&run), 1);
        assert_eq!(writes(&run, 11023), 1);
        assert_eq!(writes(&run, 11024), 2);
        let db =
            rusqlite::Connection::open(run.path.path().join("free-rewards-v1.sqlite3")).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM hotel_date_runs", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            "attempted"
        );
        assert!(
            Journal::new(&run.path.path().join("free-rewards-v1.sqlite3"))
                .hotel_date_clear(&"a".repeat(64))
                .is_ok()
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM hotel_date_steps WHERE state='confirmed'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
    }
}
#[tokio::test]
async fn known_node_and_run_counts_survive_receipt_and_final_publication_failures() {
    for fault in [
        Fault::NodeReceiptFailure,
        Fault::RunReceiptFailure,
        Fault::FinalError,
    ] {
        let run = run(json!({"times":1}), fault, 5).await;
        cleanup(&run);
        assert_eq!(run.summary.kind, Kind::Failed);
        assert_eq!(
            known_nodes(&run),
            if fault == Fault::NodeReceiptFailure {
                2
            } else {
                4
            }
        );
        assert_eq!(
            run.summary.done,
            usize::from(fault != Fault::NodeReceiptFailure)
        );
        assert_eq!(writes(&run, 11023), 1);
        assert_eq!(
            writes(&run, 11024),
            if fault == Fault::NodeReceiptFailure {
                2
            } else {
                4
            }
        );
    }
}
#[tokio::test]
async fn confirmed_earlier_run_survives_second_start_unknown_without_replay() {
    let run = run(json!({"times":2}), Fault::SecondStartFailure, 5).await;
    cleanup(&run);
    assert_eq!(run.summary.kind, Kind::Failed);
    assert_eq!(run.summary.done, 1);
    assert_eq!(writes(&run, 11023), 2);
    assert_eq!(writes(&run, 11024), 4);
}
#[tokio::test]
async fn foreign_actor_and_independent_original_admission_cannot_run_a_captured_target() {
    let source = tempfile::tempdir().unwrap();
    let path = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("task_params.json"),
        br#"{"date":{"times":1}}"#,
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
    let (foreign, mut other_actor, other_peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    other_actor.heartbeat_interval = Duration::from_secs(3600);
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
        .hotel_date_origin("fixture", "fixture", &role, &session, &scope, &clock)
        .unwrap();
    let independent = original
        .hotel_date_origin("fixture", "fixture", &role, &session, &scope, &clock)
        .unwrap();
    let cancel = CancellationToken::new();
    let control = |actor: &Actor| Control {
        source: source.path().join("task_params.json"),
        journal: path.path().join("free-rewards-v1.sqlite3"),
        store: store.clone(),
        revision: saved.revision.clone(),
        cancel: cancel.clone(),
        origin: actor.native_clock.as_ref().unwrap().sampled_at_for_test(),
        quota: 5,
    };
    let own = control(&actor);
    let other = control(&other_actor);
    let actor = tokio::spawn(actor.run());
    let other_actor = tokio::spawn(other_actor.run());
    let peer = tokio::spawn(serve(peer, Fault::None, own));
    let other_peer = tokio::spawn(serve(other_peer, Fault::None, other));
    let observed = session
        .observe_hotel_date(admission.clone(), None, &cancel)
        .await;
    let journal = Journal::new(&path.path().join("free-rewards-v1.sqlite3"));
    let outcomes = if let Ok(Some(observation)) = &observed {
        if let Ok(target) = observation.target(0, 0) {
            if let Ok(permit) = journal.reserve_hotel_date(target.clone()) {
                let independent = session.run_hotel_date(independent, permit, &cancel).await;
                let foreign = match journal.reserve_hotel_date(target) {
                    Ok(permit) => foreign.run_hotel_date(admission, permit, &cancel).await,
                    Err(error) => Err(error.reason),
                };
                Some((independent, foreign))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    let (report, joined) = finish(&session, actor, peer).await;
    let (other_report, other_joined) = finish(&foreign, other_actor, other_peer).await;
    assert!(joined && other_joined);
    assert!(report.clean && other_report.clean);
    assert!(report.errors.is_empty() && other_report.errors.is_empty());
    assert!(observed.is_ok());
    let (independent, foreign) = outcomes.unwrap();
    assert!(independent.unwrap().failure.is_some());
    assert!(foreign.unwrap().failure.is_some());
    assert_eq!(
        report
            .commands
            .iter()
            .map(|(command, _)| *command)
            .collect::<Vec<_>>(),
        [11025, 11027]
    );
    assert!(other_report.commands.is_empty());
}

#[path = "hotel_date_boundary_tests.rs"]
mod boundary_tests;
#[path = "hotel_date_manual_daily_tests.rs"]
mod manual_daily_tests;
#[path = "hotel_date_public38_fixture.rs"]
pub(crate) mod public38_fixture;

#[path = "hotel_date_fixture03.rs"]
mod fixture03;
