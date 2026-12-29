//! Child of the unchanged service donation integration tests.
use super::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};

const AGE: Duration = Duration::from_millis(9050);
const CASE_LIMIT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Stable,
    AgeOnce,
    AgeTwice,
    RefreshInitial,
    CancelFirst,
    CancelReplacement,
    InvalidLatest,
    DayBeforeObserve,
    RollbackBeforeObserve,
    SettingsFirst,
    SettingsReplacement,
    NewClockAfterRead,
    InvalidAfterRead,
    RollbackAfterRead,
    DayAfterRead,
    NewClockAfterAck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadFailure {
    None,
    Eof,
    Timeout,
    Cancel,
    Malformed,
}

enum Push {
    Time(i64),
    Invalid,
}

struct ClockPeer {
    report: PeerReport,
    clocks: usize,
    clocks_before_business: usize,
    signatures: u32,
    clean_shutdown: bool,
}

async fn read_frame(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
) -> std::io::Result<(u16, Vec<u8>)> {
    loop {
        if buffer.len() >= 4 {
            let length = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
            if !(2..=MAX_BODY + 2).contains(&length) {
                return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
            }
            if buffer.len() >= length + 4 {
                let remaining = buffer.split_off(length + 4);
                let bytes = std::mem::replace(buffer, remaining);
                return codec::parse_frame(&bytes)
                    .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData));
            }
        }
        if stream.read_buf(buffer).await? == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        }
    }
}

async fn clock_peer(
    mut stream: TcpStream,
    failure: ReadFailure,
    cancel: CancellationToken,
    mut incoming: tokio::sync::mpsc::UnboundedReceiver<Push>,
    mut shutdown: tokio::sync::oneshot::Receiver<()>,
) -> ClockPeer {
    stream.set_nodelay(true).unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    timeout(WAIT, stream.read_exact(&mut preamble))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preamble, PREAMBLE);
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut model = Model::new(Fault::None);
    let mut initial = role(7, false);
    initial.extend(full(model.coin));
    send(&mut stream, &initial).await;
    let mut report = PeerReport {
        commands: vec![],
        mutations: vec![],
        guild_reads: 0,
        barrier: None,
        changed_revision: None,
        coin: model.coin,
    };
    let deadline = Instant::now() + CASE_LIMIT;
    let mut notices = tokio::time::interval(Duration::from_millis(200));
    let mut base = NOW;
    let mut clock_origin = std::time::Instant::now();
    let mut buffer = vec![];
    let mut pending_signature = None;
    let mut signatures = 0u32;
    let mut clocks = 0usize;
    let mut clocks_before_business = None;
    let mut faulted = false;
    let mut push_open = true;
    let mut clean_shutdown = false;
    loop {
        let (command, body) = tokio::select! {
            biased;
            _ = tokio::time::sleep_until(deadline) => {
                panic!("bounded donation clock fixture exceeded its deadline");
            }
            received = read_frame(&mut stream, &mut buffer) => {
                match received {
                    Ok(packet) => packet,
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(error)
                        if cfg!(windows)
                            && error.raw_os_error() == Some(10053)
                            && failure != ReadFailure::None
                            && faulted
                            && clocks == 2
                            && report.barrier == Some("failed-clock")
                            && report.commands.len() == 2
                            && report.commands.iter().all(|row| row.0 == 1199)
                            && report.guild_reads == 0
                            && report.mutations.is_empty()
                            && clocks_before_business.is_none()
                            && buffer.is_empty()
                            && pending_signature.is_none()
                            && signatures as usize == clocks =>
                    {
                        break;
                    }
                    Err(error) => panic!(
                        "native clock fixture read failed: {error}; failure={failure:?}, \
                         faulted={faulted}, clocks={clocks}, barrier={:?}, commands={:?}, \
                         mutations={:?}, guild_reads={}, buffered={}, pending_signature={}, \
                         signatures={signatures}",
                        report.barrier,
                        report.commands,
                        report.mutations,
                        report.guild_reads,
                        buffer.len(),
                        pending_signature.is_some(),
                    ),
                }
            }
            stopped = &mut shutdown => {
                stopped.expect("the fixture shutdown must be explicitly requested");
                assert!(buffer.is_empty(), "no partial request at owned peer shutdown");
                clean_shutdown = true;
                break;
            }
            message = incoming.recv(), if push_open => {
                let bytes = match message {
                    Some(Push::Time(time)) => {
                        base = time;
                        clock_origin = std::time::Instant::now();
                        frame(1199, json!({"time": time}))
                    }
                    Some(Push::Invalid) => codec::frame(1199, &[0]).unwrap(),
                    None => {
                        push_open = false;
                        continue;
                    }
                };
                if stream.write_all(&bytes).await.is_err() { break; }
                continue;
            }
            _ = notices.tick() => {
                // Ordinary native traffic prevents an unrelated idle heartbeat during AGE.
                let notice = frame(12741, json!({"msg": "donation-clock-boundary"}));
                if stream.write_all(&notice).await.is_err() { break; }
                continue;
            }
        };
        assert!(
            !faulted,
            "no signature or command after a failed native clock read"
        );
        let mut used = 0;
        let values = codec::decode_fields(
            &codec.schema.send[&command.to_string()],
            &body,
            &mut used,
            0,
        )
        .unwrap();
        assert_eq!(used, body.len());
        if command == 1197 {
            signatures += 1;
            assert_eq!(values["idx"], signatures);
            assert!(pending_signature.replace(values).is_none());
            continue;
        }
        if needs_signature(command) {
            let signature = pending_signature.take().expect("actual native signature");
            assert_eq!(
                signature,
                signing_fields(
                    command,
                    signatures,
                    signature["time"].as_u64().unwrap() as u32
                ),
            );
        } else {
            assert!(
                pending_signature.is_none(),
                "no signature before an unsigned request"
            );
        }
        report.commands.push((command, values.clone()));
        assert!(report.commands.len() < 128, "finite native request budget");
        if command != 1199 {
            clocks_before_business.get_or_insert(clocks);
        }
        let mut response = vec![];
        match command {
            1199 => {
                assert_eq!(values, json!({}));
                clocks += 1;
                if clocks_before_business.is_none() {
                    assert!(
                        clocks <= 2,
                        "no third observation read before business resumes"
                    );
                }
                if failure != ReadFailure::None && clocks == 2 {
                    faulted = true;
                    report.barrier = Some("failed-clock");
                    match failure {
                        ReadFailure::Eof => stream.shutdown().await.unwrap(),
                        ReadFailure::Timeout => {}
                        ReadFailure::Cancel => cancel.cancel(),
                        ReadFailure::Malformed => {
                            stream
                                .write_all(&codec::frame(1199, &[0]).unwrap())
                                .await
                                .unwrap();
                        }
                        ReadFailure::None => unreachable!(),
                    }
                    continue;
                }
                let elapsed = i64::try_from(clock_origin.elapsed().as_secs()).unwrap();
                response.extend(frame(1199, json!({"time": base + elapsed})));
            }
            13518 => {
                assert_eq!(values, json!({}));
                report.guild_reads += 1;
                response.extend(guild());
            }
            13523 => {
                assert_eq!(values, json!({}));
                response.extend(model.own_frame());
            }
            10300 => {
                assert_eq!(values, json!({}));
                response.extend(full(model.coin));
            }
            13524 => {
                assert_eq!(values, json!({"type": 1}));
                assert!(report.mutations.is_empty(), "no donation mutation retry");
                report.mutations.push((command, values));
                model.own[0] = 1;
                model.activity += 50;
                model.coin -= 20000;
                response.extend(frame(13524, json!({"code": 1, "msg": ""})));
                response.extend(delta(model.coin));
            }
            other => panic!("unregistered donation clock fixture command {other}"),
        }
        if stream.write_all(&response).await.is_err() {
            break;
        }
    }
    assert!(pending_signature.is_none(), "no orphan signature");
    report.coin = model.coin;
    ClockPeer {
        report,
        clocks,
        clocks_before_business: clocks_before_business.unwrap_or(clocks),
        signatures,
        clean_shutdown,
    }
}

fn push_observed(session: &Session, sender: &tokio::sync::mpsc::UnboundedSender<Push>, push: Push) {
    let before = session.native_clock_sequence();
    sender.send(push).unwrap();
    let due = std::time::Instant::now() + WAIT;
    while session.native_clock_sequence() == before {
        assert!(
            std::time::Instant::now() < due,
            "the actor did not consume the native push"
        );
        std::thread::yield_now();
    }
}

struct ClockRun {
    settings: Settings,
    executed: Executed,
    successes_per_call: Vec<usize>,
    clocks: usize,
    clocks_before_business: usize,
    signatures: u32,
    bootstrap_time: i64,
    connected_before_close: bool,
    diagnostic: crate::transport::CloseDiagnostic,
    sleeps: usize,
}

async fn run_case(change: Change, failure: ReadFailure) -> ClockRun {
    let settings = Settings::new(json!({"do_donate": true, "claim": false, "types": [1]}));
    let service = Arc::new(
        LoginService::with_lease_root(settings.destination.path().join("leases")).unwrap(),
    );
    let operation = Arc::new(service.begin().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let connect_cancel = CancellationToken::new();
    let (session, accepted) = tokio::join!(
        Session::connect(address, codec.clone(), &connect_cancel),
        timeout(WAIT, listener.accept()),
    );
    let session = Arc::new(session.unwrap());
    let (stream, _) = accepted.unwrap().unwrap();
    let (push, incoming) = tokio::sync::mpsc::unbounded_channel();
    let (shutdown, shutdown_requested) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(clock_peer(
        stream,
        failure,
        operation.cancel.clone(),
        incoming,
        shutdown_requested,
    ));
    let bootstrap_cancel = CancellationToken::new();
    let bootstrap = session
        .request(
            &codec,
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: WAIT,
            },
            &json!({}),
            &bootstrap_cancel,
        )
        .await
        .unwrap();
    let bootstrap_time = bootstrap.data.as_ref().unwrap()["time"].as_i64().unwrap();
    assert!(bootstrap_time >= NOW);
    assert_eq!(
        crate::spending::server_day(bootstrap_time).unwrap(),
        crate::spending::server_day(NOW).unwrap(),
    );
    let successes = Arc::new(Mutex::new(Vec::<usize>::new()));
    let observed = Arc::clone(&successes);
    let sleeps = Arc::new(AtomicUsize::new(0));
    let held = Arc::clone(&sleeps);
    let worker_service = Arc::clone(&service);
    let worker_operation = Arc::clone(&operation);
    let worker_session = Arc::clone(&session);
    let admission = settings.admission.clone();
    let selection = settings.selected.clone();
    let store = settings.store.clone();
    let revision = settings.saved.revision.clone();
    let result = tokio::task::spawn_blocking(move || {
        let hook_session = Arc::clone(&worker_session);
        let hook_cancel = worker_operation.cancel.clone();
        let mut call = 0usize;
        let mut observation = 0usize;
        let mut pushed = false;
        let push_origin = std::time::Instant::now();
        let _installed = crate::donation::engine::testing::install(move |label| {
            let after_read = label == "after-guild-read"
                && matches!(
                    change,
                    Change::NewClockAfterRead
                        | Change::InvalidAfterRead
                        | Change::RollbackAfterRead
                        | Change::DayAfterRead
                );
            let after_ack = label == "after-ack" && change == Change::NewClockAfterAck;
            if !pushed && (after_read || after_ack) {
                pushed = true;
                let update = match change {
                    Change::InvalidAfterRead => Push::Invalid,
                    Change::RollbackAfterRead => Push::Time(bootstrap_time - 1),
                    Change::DayAfterRead => Push::Time(bootstrap_time + 86400),
                    _ => Push::Time(
                        bootstrap_time
                            + i64::try_from(push_origin.elapsed().as_secs()).unwrap()
                            + 1,
                    ),
                };
                push_observed(&hook_session, &push, update);
                eprintln!("[donation-read-clock-push] change={change:?} label={label}");
                return;
            }
            if label == "before-clock" {
                call += 1;
                observation = 0;
                observed.lock().unwrap().push(0);
                if call == 1 {
                    match change {
                        Change::RefreshInitial => {
                            held.fetch_add(1, Ordering::SeqCst);
                            std::thread::sleep(AGE);
                        }
                        Change::DayBeforeObserve => {
                            push_observed(&hook_session, &push, Push::Time(NOW + 86400));
                        }
                        Change::RollbackBeforeObserve => {
                            push_observed(&hook_session, &push, Push::Time(NOW - 1));
                        }
                        _ => {}
                    }
                }
                return;
            }
            if label != "after-clock" {
                return;
            }
            observation += 1;
            assert!(
                observation <= 2,
                "a clock call cannot acquire a third successful observation"
            );
            *observed.lock().unwrap().last_mut().unwrap() = observation;
            if call != 1 {
                return;
            }
            let age = match change {
                Change::AgeOnce | Change::CancelReplacement | Change::SettingsReplacement => {
                    observation == 1
                }
                Change::AgeTwice => true,
                _ => false,
            };
            if age {
                held.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(AGE);
            }
            match change {
                Change::CancelFirst if observation == 1 => hook_cancel.cancel(),
                Change::CancelReplacement if observation == 2 => hook_cancel.cancel(),
                Change::InvalidLatest if observation == 1 => {
                    push_observed(&hook_session, &push, Push::Invalid);
                }
                Change::SettingsFirst if observation == 1 => {
                    store.inject_external_change_for_test(revision.as_deref(),|document| {
                        document["params"]["donate"]["do_donate"]=json!(false);
                        document["params"]["donate"]["claim"]=json!(false);
                    }).unwrap();
                }
                Change::SettingsReplacement if observation == 2 => {
                    store.inject_external_change_for_test(revision.as_deref(),|document| {
                        document["params"]["donate"]["do_donate"]=json!(false);
                        document["params"]["donate"]["claim"]=json!(false);
                    }).unwrap();
                }
                _ => {}
            }
        });
        tokio::runtime::Handle::current().block_on(worker_service.run_donation_task(
            &worker_operation,
            &worker_session,
            &selected(),
            &admission,
            &selection,
            &identity(),
        ))
    })
    .await
    .unwrap();
    let connected_before_close = session.is_connected();
    let first_diagnostic = session.close_diagnostic();
    service.finish(&operation);
    // Stop the peer's notice/read loop before explicitly closing the local socket.
    let _ = shutdown.send(());
    let peer = peer
        .await
        .expect("the native clock fixture must finish without ignored panic");
    if connected_before_close {
        assert!(
            peer.clean_shutdown,
            "a live fixture peer must acknowledge owned shutdown"
        );
    }
    session.close().await;
    let diagnostic = session.close_diagnostic().unwrap();
    if let Some(original) = first_diagnostic {
        assert_eq!(diagnostic, original, "the first close cause is retained");
    }
    settings.no_alternate_ledger();
    assert!(!session.is_connected());
    assert!(service.operation.lock().unwrap().is_none());
    assert_eq!(diagnostic.heartbeat_clocks_started, 0);
    assert_eq!(diagnostic.foreground_clocks_started as usize, peer.clocks);
    let successes_per_call = successes.lock().unwrap().clone();
    ClockRun {
        settings,
        executed: Executed {
            result,
            peer: peer.report,
            operation_cancelled: operation.cancel.is_cancelled(),
        },
        successes_per_call,
        clocks: peer.clocks,
        clocks_before_business: peer.clocks_before_business,
        signatures: peer.signatures,
        bootstrap_time,
        connected_before_close,
        diagnostic,
        sleeps: sleeps.load(Ordering::SeqCst),
    }
}

fn no_business_or_receipt(run: &ClockRun) {
    summary(&run.executed, Kind::Failed, 0);
    assert!(run.executed.peer.commands.iter().all(|row| row.0 == 1199));
    assert!(run.executed.peer.mutations.is_empty());
    assert!(!run.settings.ledger().exists());
    assert_eq!(run.signatures as usize, run.clocks);
    assert!(run.successes_per_call.iter().all(|count| *count <= 2));
}

#[tokio::test]
async fn clock_fixture_owned_shutdown_cannot_hide_ready_partial_request_bytes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (server, _) = listener.accept().await.unwrap();
    let mut bytes = PREAMBLE.to_vec();
    bytes.extend([0, 0]);
    client.write_all(&bytes).await.unwrap();
    server.readable().await.unwrap();
    let (_push, incoming) = tokio::sync::mpsc::unbounded_channel();
    let (shutdown, stopped) = tokio::sync::oneshot::channel();
    shutdown.send(()).unwrap();
    let peer = tokio::spawn(clock_peer(
        server,
        ReadFailure::None,
        CancellationToken::new(),
        incoming,
        stopped,
    ));
    match timeout(WAIT, peer).await.unwrap() {
        Err(error) => {
            assert!(error.is_panic());
            let panic = error.into_panic();
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("");
            assert!(
                message.contains("no partial request at owned peer shutdown"),
                "{message}"
            );
        }
        Ok(_) => panic!("owned shutdown hid partial native request bytes"),
    }
}

#[tokio::test]
async fn donation_clock_fresh_control_has_no_extra_clock_or_business_retry() {
    let run = run_case(Change::Stable, ReadFailure::None).await;
    summary(&run.executed, Kind::Completed, 1);
    assert_eq!(run.successes_per_call[0], 1);
    assert_eq!(run.clocks_before_business, 1);
    assert_eq!(run.sleeps, 0);
    assert_eq!(
        run.executed.peer.mutations,
        vec![(13524, json!({"type": 1}))]
    );
    assert!(run.connected_before_close);
}

#[tokio::test]
async fn donation_clock_one_success_crossing_nine_seconds_replaces_without_changing_original_scope()
{
    let run = run_case(Change::AgeOnce, ReadFailure::None).await;
    summary(&run.executed, Kind::Completed, 1);
    assert_eq!(run.successes_per_call[0], 2);
    assert_eq!(run.clocks_before_business, 2);
    assert_eq!(run.sleeps, 1);
    assert_eq!(
        run.executed.peer.mutations,
        vec![(13524, json!({"type": 1}))]
    );
    assert!(run.connected_before_close);
    let entries = rows(&run.settings.ledger());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, "confirmed");
    assert_eq!(
        entries[0].quote["revisions"]["settings"],
        run.settings.saved.revision.clone().unwrap(),
    );
    let publication = &entries[0].after.as_ref().unwrap()["native"]["evidence"]["publicationScope"];
    let started = publication["startedServerTime"].as_i64().unwrap();
    assert!(started >= run.bootstrap_time);
    assert_eq!(
        publication["serviceDay"],
        crate::spending::server_day(run.bootstrap_time).unwrap()
    );
    assert_eq!(publication["sessionPinned"], true);
    assert!(publication["serverTime"].as_i64().unwrap() >= started + 9);
}

#[tokio::test]
async fn donation_clock_second_success_crossing_nine_seconds_stops_without_a_third_observation() {
    let run = run_case(Change::AgeTwice, ReadFailure::None).await;
    no_business_or_receipt(&run);
    assert_eq!(run.successes_per_call, vec![2]);
    assert_eq!(run.clocks, 2);
    assert_eq!(run.sleeps, 2);
    assert!(run.connected_before_close);
    assert_eq!(
        run.executed.result.as_ref().unwrap().detail,
        crate::transport::Cause::ScopeChanged.to_string(),
    );
}

#[tokio::test]
async fn donation_clock_failed_initial_observation_never_gets_a_replacement() {
    for failure in [
        ReadFailure::Eof,
        ReadFailure::Timeout,
        ReadFailure::Cancel,
        ReadFailure::Malformed,
    ] {
        let run = run_case(Change::RefreshInitial, failure).await;
        no_business_or_receipt(&run);
        assert_eq!(run.successes_per_call, vec![0], "{failure:?}");
        assert_eq!(run.clocks, 2);
        assert_eq!(run.sleeps, 1);
        assert!(!run.connected_before_close);
        assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
    }
}

#[tokio::test]
async fn donation_clock_failed_replacement_observation_never_gets_a_third_read() {
    for failure in [
        ReadFailure::Eof,
        ReadFailure::Timeout,
        ReadFailure::Cancel,
        ReadFailure::Malformed,
    ] {
        let run = run_case(Change::AgeOnce, failure).await;
        no_business_or_receipt(&run);
        assert_eq!(run.successes_per_call, vec![1], "{failure:?}");
        assert_eq!(run.clocks, 2);
        assert_eq!(run.sleeps, 1);
        assert!(!run.connected_before_close);
        assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
    }
}

#[tokio::test]
async fn donation_clock_cancel_or_original_settings_drift_returns_after_the_successful_observation()
{
    for change in [
        Change::CancelFirst,
        Change::SettingsFirst,
        Change::CancelReplacement,
        Change::SettingsReplacement,
    ] {
        let run = run_case(change, ReadFailure::None).await;
        no_business_or_receipt(&run);
        let replacement = matches!(
            change,
            Change::CancelReplacement | Change::SettingsReplacement
        );
        assert_eq!(
            run.successes_per_call,
            vec![if replacement { 2 } else { 1 }]
        );
        assert_eq!(run.clocks, if replacement { 2 } else { 1 });
        assert!(run.connected_before_close);
        if matches!(change, Change::CancelFirst | Change::CancelReplacement) {
            assert!(run.executed.operation_cancelled);
        } else {
            assert!(run
                .settings
                .admission
                .recheck_selected_settings(&run.settings.selected)
                .is_err());
        }
    }
}

#[tokio::test]
async fn donation_clock_latest_invalid_native_sample_is_not_healed_or_reread() {
    let run = run_case(Change::InvalidLatest, ReadFailure::None).await;
    no_business_or_receipt(&run);
    assert_eq!(run.successes_per_call, vec![1]);
    assert_eq!(run.clocks, 1);
    assert_eq!(run.sleeps, 0);
    assert!(run.connected_before_close);
}

#[tokio::test]
async fn donation_clock_real_new_day_or_raw_rollback_is_not_a_successful_stale_retry() {
    for change in [Change::DayBeforeObserve, Change::RollbackBeforeObserve] {
        let run = run_case(change, ReadFailure::None).await;
        no_business_or_receipt(&run);
        assert_eq!(run.successes_per_call, vec![1], "{change:?}");
        assert_eq!(run.clocks, 1);
        assert_eq!(run.sleeps, 0);
        assert!(run.connected_before_close);
        let detail = &run.executed.result.as_ref().unwrap().detail;
        if change == Change::DayBeforeObserve {
            assert_eq!(detail, "The original donation service day changed");
        } else {
            assert_eq!(detail, &crate::transport::Cause::ScopeChanged.to_string());
        }
    }
}

#[tokio::test]
async fn donation_clock_newer_native_sample_after_read_completes_once() {
    let run = run_case(Change::NewClockAfterRead, ReadFailure::None).await;
    if !run
        .executed
        .result
        .as_ref()
        .is_ok_and(|value| value.kind == Kind::Completed)
    {
        eprintln!(
            "[donation-read-clock-result] result={:#?} peer={:#?}",
            run.executed.result, run.executed.peer,
        );
    }
    summary(&run.executed, Kind::Completed, 1);
    assert_eq!(
        run.executed.peer.mutations,
        vec![(13524, json!({"type": 1}))]
    );
    assert_eq!(
        run.clocks, 1,
        "the original actor adopts the actual newer sample"
    );
    assert_eq!(run.sleeps, 0);
    let entries = rows(&run.settings.ledger());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, "confirmed");
    assert_eq!(
        entries[0].quote["revisions"]["settings"],
        run.settings.saved.revision.clone().unwrap(),
    );
}

fn refused_after_first_guild(run: &ClockRun) {
    summary(&run.executed, Kind::Failed, 0);
    assert_eq!(run.executed.peer.guild_reads, 1);
    assert!(run.executed.peer.mutations.is_empty());
    assert_eq!(
        run.executed.peer.commands,
        vec![(1199, json!({})), (13518, json!({}))]
    );
    assert_eq!(
        run.clocks, 1,
        "a bad latest sample cannot cause a healing request"
    );
    assert!(!run.settings.ledger().exists());
    assert_eq!(run.sleeps, 0);
    assert!(run.connected_before_close);
}

#[tokio::test]
async fn donation_clock_invalid_native_sample_after_read_is_not_healed() {
    let run = run_case(Change::InvalidAfterRead, ReadFailure::None).await;
    refused_after_first_guild(&run);
}

#[tokio::test]
async fn donation_clock_raw_rollback_after_read_is_not_healed() {
    let run = run_case(Change::RollbackAfterRead, ReadFailure::None).await;
    refused_after_first_guild(&run);
}

#[tokio::test]
async fn donation_clock_new_native_day_after_read_stops() {
    let run = run_case(Change::DayAfterRead, ReadFailure::None).await;
    refused_after_first_guild(&run);
}

#[tokio::test]
async fn donation_clock_new_sample_after_ack_retains_attempt_without_replay() {
    let run = run_case(Change::NewClockAfterAck, ReadFailure::None).await;
    summary(&run.executed, Kind::Failed, 0);
    assert_eq!(
        run.executed.peer.mutations,
        vec![(13524, json!({"type": 1}))]
    );
    assert_eq!(
        run.executed.peer.guild_reads, 2,
        "no post-ACK replay or new read"
    );
    assert_eq!(run.clocks, 1);
    let entries = rows(&run.settings.ledger());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, "attempted");
    assert!(entries[0].after.is_none());
    assert_eq!(entries[0].resolutions.len(), 1);
    assert_eq!(entries[0].resolutions[0]["resolution"], "unknown");
}
