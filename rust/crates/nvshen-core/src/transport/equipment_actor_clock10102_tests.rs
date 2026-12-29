use super::*;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClockCase {
    Control,
    Valid,
    Rollback,
    Rejected,
    Malformed,
    RawTail,
}

#[derive(Clone, Debug, Default)]
struct InjectionProof {
    reads_before_preview: Vec<u16>,
    preceding_clock: Option<i64>,
    injected: bool,
    clock_data: Option<Value>,
    tail_bytes: usize,
    write_completed: bool,
}

fn injection(codec: &Codec, case: ClockCase, preceding: i64) -> Option<Vec<u8>> {
    if case == ClockCase::Control {
        return None;
    }
    let timestamp = if case == ClockCase::Rollback {
        preceding - 1
    } else {
        preceding + 1
    };
    if case == ClockCase::Malformed {
        return Some(codec::frame(10102, &[1]).unwrap());
    }
    let values = json!({
        "code":u8::from(case != ClockCase::Rejected),"timestamp":timestamp
    });
    let mut body = codec::encode_fields(&codec.schema.recv["10102"], &values, 0).unwrap();
    if case == ClockCase::RawTail {
        body.push(0x7f);
    }
    Some(codec::frame(10102, &body).unwrap())
}

async fn serve_clock(
    mut peer: TcpStream,
    case: ClockCase,
    proof: Arc<Mutex<InjectionProof>>,
    started: std::time::Instant,
) -> PeerReport {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut report = PeerReport::default();
    let mut preceding_clock = None;
    loop {
        let incoming = tokio::time::timeout(WAIT, wire(&mut peer, &codec)).await;
        let (command, values) = match incoming {
            Ok(Ok(Some(value))) => value,
            Ok(Ok(None)) => {
                report.clean_end = true;
                break;
            }
            Ok(Err(error)) => {
                report.errors.push(error);
                break;
            }
            Err(_) => {
                report.errors.push("clock10102 peer teardown deadline".into());
                break;
            }
        };
        if command == 1197 {
            report.signatures += 1;
            continue;
        }
        report.requests.push((command, values.clone()));
        let response = match command {
            10400 => frame(
                10400,
                json!({"quest_list":[{
                    "id":90024,"finish":0,"accept_time":NOW,
                    "progress":[{
                        "id":1,"finish":0,"target":0,"target_val":1,
                        "value":0,"ext_data":[]
                    }]
                }]}),
            ),
            10501 => {
                let mut bytes = frame(
                    10501,
                    json!({"volume":200,"open_times":2,"item_list":[item(1,40101,1)]}),
                );
                bytes.extend(frame(10505, json!({"item_list":[item(2,40101,2)]})));
                bytes
            }
            10300 => frame(10302, json!({"lev":80,"coin":50000,"gold":100,"red_gold":7})),
            1199 => {
                let time = NOW + i64::try_from(started.elapsed().as_secs()).unwrap();
                preceding_clock = Some(time);
                frame(1199, json!({"time":time}))
            }
            11079 => {
                let before = report.requests[..report.requests.len() - 1]
                    .iter()
                    .map(|(command, _)| *command)
                    .collect::<Vec<_>>();
                if before != [10400, 10501, 10300, 1199]
                    || values != json!({"base_id":40102,"num":1})
                {
                    report.errors.push("clock10102 preview order/root/num changed".into());
                    break;
                }
                let Some(time) = preceding_clock else {
                    report.errors.push("clock10102 lacks actual preceding1199".into());
                    break;
                };
                let clock = injection(&codec, case, time);
                let decoded = clock
                    .as_ref()
                    .and_then(|bytes| codec.decode(10102, &bytes[6..]).ok());
                {
                    let mut retained = proof.lock().unwrap();
                    retained.reads_before_preview = before;
                    retained.preceding_clock = Some(time);
                    retained.injected = clock.is_some();
                    retained.clock_data = decoded.as_ref().map(|value| value.data.clone());
                    retained.tail_bytes = decoded.as_ref().map_or(0, |value| value.tail.len());
                }
                let mut bytes = clock.unwrap_or_default();
                bytes.extend(frame(
                    11079,
                    json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}),
                ));
                bytes
            }
            _ => {
                report.errors.push(format!("forbidden/unexpected clock10102 request {command}"));
                break;
            }
        };
        if let Err(error) = peer.write_all(&response).await {
            report.errors.push(error.to_string());
            break;
        }
        if command == 11079 {
            proof.lock().unwrap().write_completed = true;
        }
    }
    report
}

async fn start_clock(case: ClockCase) -> (Harness, Arc<Mutex<InjectionProof>>) {
    let settings = Settings::new(json!({}));
    let started = std::time::Instant::now();
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let admission = settings.read_admission(&session, &actor, &scope);
    let cancel = CancellationToken::new();
    let proof = Arc::new(Mutex::new(InjectionProof::default()));
    let actor = tokio::spawn(actor.run());
    let peer = tokio::spawn(serve_clock(peer, case, proof.clone(), started));
    (
        Harness {
            settings,
            session,
            cancel,
            admission,
            actor,
            peer,
        },
        proof,
    )
}

struct RetainedCurrent {
    before: Result<EquipmentObservation, Error>,
    after: Result<EquipmentObservation, Error>,
    original_current: Option<Result<(), NativeError>>,
    sent_and_readable: bool,
    closed: bool,
}

async fn retained_current_control() -> RetainedCurrent {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let cancel = CancellationToken::new();
    let before = actor.equipment_current(&cancel).await;
    let sent = peer
        .write_all(&frame(10102, json!({"code":1,"timestamp":NOW+1})))
        .await;
    let readable = tokio::time::timeout(WAIT, actor.stream.readable()).await;
    let sent_and_readable = sent.is_ok() && matches!(readable, Ok(Ok(())));
    let after = if sent_and_readable {
        actor.equipment_current(&cancel).await
    } else {
        Err(Error::before(Cause::Timeout))
    };
    let original_current = before
        .as_ref()
        .ok()
        .map(|view| view.check_current(&session));
    let shutdown = actor.stream.shutdown().await;
    let mut byte = [0];
    let eof = tokio::time::timeout(WAIT, peer.read(&mut byte)).await;
    drop(actor);
    let closed = tokio::time::timeout(WAIT, session.close()).await;
    RetainedCurrent {
        before,
        after,
        original_current,
        sent_and_readable,
        closed: shutdown.is_ok() && matches!(eof, Ok(Ok(0))) && closed.is_ok(),
    }
}

#[tokio::test]
async fn equipment_actor_clock10102_postfreeze_refuses_stale_window_without_fallback() {
    let mut runs = Vec::new();
    for case in [
        ClockCase::Control,
        ClockCase::Valid,
        ClockCase::Rollback,
        ClockCase::Rejected,
        ClockCase::Malformed,
        ClockCase::RawTail,
    ] {
        let (harness, proof) = start_clock(case).await;
        let result = harness.inspect().await;
        let run = harness.finish(result).await;
        let proof = proof.lock().unwrap().clone();
        let selected = run
            .result
            .as_ref()
            .ok()
            .map(|view| view.evidence()["selectedRoot"].clone());
        eprintln!(
            "[equipment-clock10102-actor] case={case:?} proof={proof:?} requests={:?} stale_window_accepted={} selected_root={selected:?} retained_current={:?} outcome={:?} actor_joined={} peer_joined={} no_ledger={} consuming_commands=0",
            commands(&run),
            run.result.is_ok(),
            run.current,
            run.result.as_ref().err(),
            run.actor_joined,
            run.peer_joined,
            run.no_ledger,
        );
        runs.push((case, run, proof));
    }
    let current = retained_current_control().await;
    eprintln!(
        "[equipment-clock10102-actor-current] accepted10102={} old_current={:?} closed={} consuming_commands=0",
        current.after.is_ok(),
        current.original_current,
        current.closed,
    );

    for (case, run, proof) in &runs {
        assert_cleanup(run);
        assert_eq!(commands(run), vec![10400, 10501, 10300, 1199, 11079]);
        assert_eq!(run.report.requests.last().unwrap().1, json!({"base_id":40102,"num":1}));
        assert_eq!(run.report.signatures, 4);
        assert!(run.source_unchanged);
        assert_eq!(proof.reads_before_preview, [10400, 10501, 10300, 1199]);
        assert!(proof.write_completed);
        assert_eq!(proof.injected, *case != ClockCase::Control);
        let diagnostic = run.diagnostic.as_ref().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started, 1);
        assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        if *case != ClockCase::Control {
            let event = diagnostic
                .events
                .iter()
                .find(|event| {
                    event.command == 10102 && event.kind == diagnostics::EventKind::Received
                })
                .unwrap();
            assert_eq!(event.decoded, Some(*case != ClockCase::Malformed));
            assert_eq!(event.tail_bytes, Some(u32::from(*case == ClockCase::RawTail)));
        }
        if let Ok(observation) = &run.result {
            let evidence = readonly_evidence(observation);
            assert_eq!(evidence["selectedRoot"], 40102);
            assert_eq!(evidence["orderedRoots"].as_array().unwrap().len(), 1);
        }
        match case {
            ClockCase::Control => {
                assert!(run.result.is_ok());
                assert_eq!(run.current, Some(Ok(())));
            }
            ClockCase::Valid => {
                let data = proof.clock_data.as_ref().unwrap();
                assert_eq!(data["code"], 1);
                assert_eq!(data["timestamp"].as_i64(), proof.preceding_clock.map(|time| time + 1));
                assert_eq!(proof.tail_bytes, 0);
            }
            _ => {
                let error = run.result.as_ref().unwrap_err();
                assert_eq!(error.outcome, Outcome::UnconfirmedRead);
                assert!(matches!(error.cause, Cause::ScopeChanged | Cause::InvalidPacket));
                assert_eq!(diagnostic.command, Some(11079));
                assert_eq!(diagnostic.expected, Some(11079));
                assert_eq!(diagnostic.effect, Some("readOnly"));
            }
        }
    }
    assert!(current.sent_and_readable && current.closed);
    assert!(current.before.is_ok() && current.after.is_ok());
    let valid = runs
        .iter()
        .find(|(case, _, _)| *case == ClockCase::Valid)
        .unwrap();
    assert!(
        valid.1.result.is_err(),
        "CLOCK10102_RED_STALE_ACTOR: accepted valid10102 after bag freeze followed by a ready11079 published the stale window: {:?}",
        valid.1.result,
    );
    let error = valid.1.result.as_ref().unwrap_err();
    assert_eq!(error.outcome, Outcome::UnconfirmedRead);
    assert_eq!(error.cause, Cause::ScopeChanged);
    assert_eq!(valid.1.diagnostic.as_ref().unwrap().command, Some(11079));
    assert_eq!(valid.1.diagnostic.as_ref().unwrap().effect, Some("readOnly"));
    assert_eq!(current.original_current, Some(Err(NativeError::Invalidated)));
    let evidence = readonly_evidence(current.after.as_ref().unwrap());
    assert_eq!(evidence["clock10102"]["command"], 10102);
    assert_eq!(evidence["clock10102"]["data"]["code"], 1);
    assert_eq!(evidence["clock10102"]["data"]["timestamp"], NOW + 1);
    assert!(evidence["clock1199"].is_null());
}
