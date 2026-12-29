use super::*;
use tokio::net::TcpListener;

const SECRET: &str = "CLOCK_CONTROL_PRIVATE_SENTINEL";

fn codec() -> Arc<Codec> {
    Arc::new(Codec::new(crate::PROTOCOL).unwrap())
}

async fn accept(listener: TcpListener) -> TcpStream {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    stream.read_exact(&mut preamble).await.unwrap();
    assert_eq!(preamble, PREAMBLE);
    stream
}

async fn frame(stream: &mut TcpStream) -> (u16, Vec<u8>) {
    let size = stream.read_u32().await.unwrap() as usize;
    let command = stream.read_u16().await.unwrap();
    let mut body = vec![0; size - 2];
    stream.read_exact(&mut body).await.unwrap();
    (command, body)
}

async fn clock(stream: &mut TcpStream, index: u32) {
    let (command, body) = frame(stream).await;
    assert_eq!(command, 1197);
    assert_eq!(body.len(), 44);
    assert_eq!(u16::from_be_bytes(body[..2].try_into().unwrap()), 32);
    assert_eq!(u32::from_be_bytes(body[34..38].try_into().unwrap()), index);
    let (command, body) = frame(stream).await;
    assert_eq!(command, 1199);
    assert!(body.is_empty());
}

fn response(command: u16, values: Value) -> Vec<u8> {
    codec::frame(
        command,
        &codec::encode_fields(&codec().schema.recv[&command.to_string()], &values, 0).unwrap(),
    )
    .unwrap()
}

async fn eof(stream: &mut TcpStream) {
    let mut byte = [0];
    assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
}

fn safe(report: &ClockControlReport) {
    assert_eq!(report.requested, 7);
    assert!(report.reads.len() <= 7);
    assert!(report.reads_started <= 7);
    assert!(report.replies <= report.reads_started);
    let raw = serde_json::to_string(report).unwrap();
    assert!(raw.len() <= diagnostics::MAX_SERIALIZED_BYTES + 4096);
    assert!(!raw.contains(SECRET));
    assert!(!raw.contains("\"sign\":"));
    assert!(!raw.contains("password"));
}

#[test]
fn clock_control_public_modes_are_fixed_and_have_no_count_or_interval_input() {
    assert_eq!(ClockControlMode::Burst.interval(), Duration::ZERO);
    assert_eq!(ClockControlMode::Spaced.interval(), Duration::from_secs(10));
}

#[tokio::test]
async fn clock_control_seven_real_replies_preserve_order_and_exclude_idle_heartbeats() {
    for mode in [ClockControlMode::Burst, ClockControlMode::Spaced] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let interval = if mode == ClockControlMode::Burst {
            Duration::ZERO
        } else {
            Duration::from_millis(60)
        };
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            for ordinal in 1..=7 {
                clock(&mut stream, ordinal).await;
                if mode == ClockControlMode::Spaced {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                let mut frames = response(12741, json!({"msg":SECRET}));
                frames.extend(response(1199, json!({"time":1793621877u32 + ordinal})));
                stream.write_all(&frames).await.unwrap();
            }
            eof(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session =
            Session::connect_with_heartbeat(address, codec(), &cancel, Duration::from_millis(5))
                .await
                .unwrap();
        let report = if mode == ClockControlMode::Burst {
            session
                .clock_control_for_probe(mode, &cancel)
                .await
                .unwrap()
        } else {
            session
                .clock_control_spec(ClockControlSpec { mode, interval }, &cancel)
                .await
                .unwrap()
        };
        assert!(report.completed);
        assert_eq!(report.reads_started, 7);
        assert_eq!(report.replies, 7);
        assert!(report.failure.is_none());
        assert!(report.close.is_none());
        assert_eq!(
            report
                .reads
                .iter()
                .map(|read| read.ordinal)
                .collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5, 6, 7]
        );
        for pair in report.reads.windows(2) {
            assert!(pair[1].started_millis - pair[0].started_millis >= clock_millis(interval));
            assert!(pair[1].receive_sequence.unwrap() > pair[0].receive_sequence.unwrap());
        }
        for read in &report.reads {
            assert!(read.replied_millis.unwrap() >= read.started_millis);
        }
        if !interval.is_zero() {
            assert!(
                report.reads.windows(2).any(|pair| pair[1]
                    .started_millis
                    .saturating_sub(pair[0].replied_millis.unwrap())
                    < clock_millis(interval)),
                "spacing must start at the write, not after the delayed reply"
            );
            assert!(
                report.elapsed_millis - report.reads[6].replied_millis.unwrap()
                    < clock_millis(interval)
            );
        }
        safe(&report);
        session.close().await;
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started, 7);
        assert_eq!(diagnostic.foreground_clocks_completed, 7);
        assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        assert_eq!(diagnostic.writes_started, 14);
        server.await.unwrap();
    }
}

#[tokio::test]
async fn clock_control_intervals_are_outside_each_six_second_io_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut stream = accept(listener).await;
        for index in 1..=7 {
            clock(&mut stream, index).await;
            stream
                .write_all(&response(1199, json!({"time":1793621877u32 + index})))
                .await
                .unwrap();
        }
        eof(&mut stream).await;
    });
    let cancel = CancellationToken::new();
    let session =
        Session::connect_with_heartbeat(address, codec(), &cancel, Duration::from_millis(5))
            .await
            .unwrap();
    let report = session
        .clock_control_spec(
            ClockControlSpec {
                mode: ClockControlMode::Spaced,
                interval: Duration::from_millis(1100),
            },
            &cancel,
        )
        .await
        .unwrap();
    assert!(report.completed);
    assert_eq!(report.replies, 7);
    assert!(report.elapsed_millis >= 6600);
    safe(&report);
    session.close().await;
    assert_eq!(
        session.close_diagnostic().unwrap().heartbeat_clocks_started,
        0
    );
    server.await.unwrap();
}

#[derive(Clone, Copy)]
enum Fault {
    Cancel,
    Notice,
    Eof,
}

#[tokio::test]
async fn clock_control_wait_and_active_failures_keep_their_distinct_read_outcomes() {
    for waiting in [false, true] {
        for fault in [Fault::Cancel, Fault::Notice, Fault::Eof] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let cancel = CancellationToken::new();
            let remote_cancel = cancel.clone();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                clock(&mut stream, 1).await;
                if waiting {
                    stream
                        .write_all(&response(1199, json!({"time":1793621877u32})))
                        .await
                        .unwrap();
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
                match fault {
                    Fault::Cancel => remote_cancel.cancel(),
                    Fault::Notice => {
                        stream
                            .write_all(&response(10310, json!({"is_show":1,"msg":SECRET})))
                            .await
                            .unwrap();
                    }
                    Fault::Eof => {
                        stream.shutdown().await.unwrap();
                        return;
                    }
                }
                eof(&mut stream).await;
            });
            let session = Session::connect(address, codec(), &cancel).await.unwrap();
            let observer = session.observer();
            let report = session
                .clock_control_spec(
                    ClockControlSpec {
                        mode: ClockControlMode::Spaced,
                        interval: Duration::from_millis(300),
                    },
                    &cancel,
                )
                .await
                .unwrap();
            assert!(!report.completed);
            assert_eq!(report.reads_started, 1);
            assert_eq!(report.replies, u8::from(waiting));
            let failure = report.failure.as_ref().unwrap();
            assert_eq!(
                failure.stage,
                if waiting {
                    ClockControlStage::Waiting
                } else {
                    ClockControlStage::Query
                }
            );
            assert_eq!(
                failure.read_outcome,
                if waiting {
                    None
                } else {
                    Some("unconfirmedRead")
                }
            );
            assert_eq!(
                failure.reason,
                match fault {
                    Fault::Cancel => CloseReason::RequestCancelled,
                    Fault::Notice => CloseReason::ServerClosed,
                    Fault::Eof => CloseReason::PeerEof,
                }
            );
            let first = observer
                .close_diagnostic()
                .expect("published before report");
            assert_eq!(report.close, Some(first.clone()));
            assert_eq!(
                first.outcome,
                if waiting {
                    None
                } else {
                    Some("unconfirmedRead")
                }
            );
            assert_eq!(first.writes_started, 2);
            assert_eq!(first.heartbeat_clocks_started, 0);
            safe(&report);
            session.close().await;
            assert_eq!(observer.close_diagnostic(), Some(first));
            server.await.unwrap();
        }
    }
}

#[tokio::test]
async fn clock_control_server_close_keeps_queued_mutation_unsigned_and_not_sent() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (ready, observed) = oneshot::channel();
    let (release, released) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut stream = accept(listener).await;
        clock(&mut stream, 1).await;
        ready.send(()).unwrap();
        released.await.unwrap();
        stream
            .write_all(&response(10310, json!({"is_show":1,"msg":SECRET})))
            .await
            .unwrap();
        eof(&mut stream).await;
    });
    let cancel = CancellationToken::new();
    let session = Arc::new(Session::connect(address, codec(), &cancel).await.unwrap());
    let running = {
        let session = session.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            session
                .clock_control_for_probe(ClockControlMode::Burst, &cancel)
                .await
        })
    };
    observed.await.unwrap();
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::Request {
            command: 10102,
            expected: 10102,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(2),
            body: codec()
                .encode(10102, &json!({"rid":7,"srv_id":SECRET}))
                .unwrap(),
            after_sequence: None,
            cancel: cancel.clone(),
            reply,
        })
        .await
        .unwrap();
    release.send(()).unwrap();
    let report = running.await.unwrap().unwrap();
    assert_eq!(
        report.failure.as_ref().unwrap().read_outcome,
        Some("unconfirmedRead")
    );
    assert_eq!(
        receive.await.unwrap().unwrap_err(),
        Error::before(Cause::Disconnected)
    );
    assert_eq!(report.close.as_ref().unwrap().writes_started, 2);
    safe(&report);
    session.close().await;
    server.await.unwrap();
}

#[tokio::test]
async fn clock_control_pre_cancel_is_unsigned_and_leaves_connection_usable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut stream = accept(listener).await;
        eof(&mut stream).await;
    });
    let cancel = CancellationToken::new();
    let session = Session::connect(address, codec(), &cancel).await.unwrap();
    cancel.cancel();
    assert_eq!(
        session
            .clock_control_for_probe(ClockControlMode::Burst, &cancel)
            .await
            .unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert!(session.is_connected());
    assert!(session.close_diagnostic().is_none());
    session.close().await;
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
    server.await.unwrap();
}

async fn already_ready_close(mode: ClockControlMode, notice: bool) {
    let (session, mut actor, mut peer, _, _) = super::close_diagnostic_tests::seeded_actor().await;
    actor.buffer.clear();
    let cancel = CancellationToken::new();
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::ClockControl {
            spec: ClockControlSpec {
                mode,
                interval: if mode == ClockControlMode::Burst {
                    Duration::ZERO
                } else {
                    Duration::from_millis(1)
                },
            },
            cancel: cancel.clone(),
            reply,
        })
        .await
        .unwrap();
    let (mutation_reply, mutation_receive) = oneshot::channel();
    session
        .messages
        .send(Message::Request {
            command: 10102,
            expected: 10102,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(2),
            body: codec()
                .encode(10102, &json!({"rid":7,"srv_id":SECRET}))
                .unwrap(),
            after_sequence: None,
            cancel,
            reply: mutation_reply,
        })
        .await
        .unwrap();
    let server = tokio::spawn(async move {
        clock(&mut peer, 1).await;
        // Let the start-based deadline expire before delivering the real reply.
        tokio::time::sleep(Duration::from_millis(30)).await;
        let mut frames = response(1199, json!({"time":1793621878u32}));
        if notice {
            frames.extend(response(10310, json!({"is_show":1,"msg":SECRET})));
        }
        peer.write_all(&frames).await.unwrap();
        if !notice {
            peer.shutdown().await.unwrap();
        }
        eof(&mut peer).await;
    });
    let actor_task = tokio::spawn(actor.run());
    let report = receive.await.unwrap().unwrap();
    assert_eq!(report.reads_started, 1);
    assert_eq!(report.replies, 1);
    let failure = report.failure.as_ref().unwrap();
    assert_eq!(failure.stage, ClockControlStage::Waiting);
    assert_eq!(failure.read_outcome, None);
    assert_eq!(
        failure.reason,
        if notice {
            CloseReason::ServerClosed
        } else {
            CloseReason::PeerEof
        }
    );
    let first = session.close_diagnostic().unwrap();
    assert_eq!(report.close, Some(first.clone()));
    assert_eq!(first.writes_started, 2);
    assert_eq!(first.outcome, None);
    assert_eq!(
        mutation_receive.await.unwrap().unwrap_err(),
        Error::before(Cause::Disconnected)
    );
    session.close().await;
    assert_eq!(session.close_diagnostic(), Some(first));
    safe(&report);
    actor_task.await.unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn clock_control_ready_timer_never_overtakes_buffered_notice_burst() {
    already_ready_close(ClockControlMode::Burst, true).await;
}

#[tokio::test]
async fn clock_control_ready_timer_never_overtakes_buffered_notice_spaced() {
    already_ready_close(ClockControlMode::Spaced, true).await;
}

#[tokio::test]
async fn clock_control_ready_timer_never_overtakes_ready_eof_burst() {
    already_ready_close(ClockControlMode::Burst, false).await;
}

#[tokio::test]
async fn clock_control_ready_timer_never_overtakes_ready_eof_spaced() {
    already_ready_close(ClockControlMode::Spaced, false).await;
}

#[tokio::test]
async fn clock_control_wait_preserves_partial_native_bytes_when_timer_expires() {
    let (session, mut actor, mut peer, _, _) = super::close_diagnostic_tests::seeded_actor().await;
    actor.buffer = vec![0, 0, 0];
    let before = actor.sequence;
    actor
        .clock_control_wait(
            Instant::now() - Duration::from_secs(1),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(actor.buffer, vec![0, 0, 0]);
    assert_eq!(actor.sequence, before);
    assert_eq!(actor.index, 0);
    assert!(session.close_diagnostic().is_none());
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(Duration::from_secs(1), session.close())
        .await
        .unwrap();
}

#[tokio::test]
async fn clock_control_wait_bounds_ready_pushes_without_admitting_another_query() {
    let (session, mut actor, mut peer, _, _) = super::close_diagnostic_tests::seeded_actor().await;
    let push = response(12741, json!({"msg":SECRET}));
    for _ in 0..=GUARD_FRAME_BUDGET {
        actor.buffer.extend(&push);
    }
    let before = actor.sequence;
    let failure = actor
        .clock_control_wait(
            Instant::now() - Duration::from_secs(1),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(failure.error.cause, Cause::ScopeChanged);
    assert_eq!(actor.sequence - before, GUARD_FRAME_BUDGET as u64);
    assert_eq!(actor.buffer, push);
    assert_eq!(actor.index, 0);
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(Duration::from_secs(1), session.close())
        .await
        .unwrap();
}
