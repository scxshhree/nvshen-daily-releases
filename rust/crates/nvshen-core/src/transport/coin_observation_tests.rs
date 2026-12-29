use super::*;
use crate::assets::CoinInvalidationKind;

const NOW: u32 = 1793621877;

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}

fn full(coin: u32) -> Vec<u8> {
    frame(10302, json!({"coin":coin,"gold":500,"red_gold":30}))
}

fn remember(actor: &mut Actor, mut bytes: Vec<u8>) {
    while let Some(packet) =
        take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence).unwrap()
    {
        actor.remember(packet).unwrap();
    }
    assert!(bytes.is_empty());
}

async fn read_coin(peer: &mut TcpStream) {
    assert_eq!(peer.read_u32().await.unwrap(), 2);
    assert_eq!(peer.read_u16().await.unwrap(), 10300);
}

async fn read_clock(peer: &mut TcpStream) {
    let size = peer.read_u32().await.unwrap();
    assert_eq!(peer.read_u16().await.unwrap(), 1197);
    let mut body = vec![0; size as usize - 2];
    peer.read_exact(&mut body).await.unwrap();
    assert_eq!(body.len(), 44);
    assert_eq!(peer.read_u32().await.unwrap(), 2);
    assert_eq!(peer.read_u16().await.unwrap(), 1199);
}

async fn eof(peer: &mut TcpStream) {
    let mut byte = [0];
    assert_eq!(peer.read(&mut byte).await.unwrap(), 0, "unexpected replay");
}

async fn finish(session: Session, mut actor: Actor, mut peer: TcpStream) {
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(Duration::from_secs(1), session.close())
        .await
        .unwrap();
}

async fn queue_coin(
    session: &Session,
    query: CoinQuery,
    cancel: CancellationToken,
) -> oneshot::Receiver<Result<crate::assets::CoinSnapshot, Error>> {
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::CoinQuery {
            query,
            cancel,
            reply,
        })
        .await
        .unwrap();
    receive
}

async fn queue_clock(session: &Session, codec: &Codec) -> oneshot::Receiver<Result<Packet, Error>> {
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::Request {
            command: 1199,
            body: codec.encode(1199, &json!({})).unwrap(),
            expected: 1199,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(1),
            after_sequence: None,
            cancel: CancellationToken::new(),
            reply,
        })
        .await
        .unwrap();
    receive
}

#[tokio::test]
async fn coin_actor_initial_cache_and_ordinary_frames_share_one_cursor_before_publication() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    assert_eq!(actor.coins.snapshot().cursor(), 2);
    assert!(actor.coins.snapshot().values().is_none());
    let mut initial = full(21056);
    initial.extend(frame(1199, json!({"time":NOW})));
    initial.extend(frame(10305, json!({"assets":[{"label":1,"val":20000}]})));
    remember(&mut actor, initial);
    assert_eq!(actor.sequence, 5);
    assert_eq!(actor.cache.back().unwrap().sequence, 5);
    let actor_task = tokio::spawn(actor.run());
    let snapshot = session
        .coin_snapshot(&CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(snapshot.session_nonce(), session.scope_nonce());
    assert_eq!(snapshot.cursor(), 5);
    assert_eq!(snapshot.values().unwrap().full_baseline().sequence(), 3);
    assert_eq!(snapshot.values().unwrap().coin().value(), 20000);
    assert_eq!(
        snapshot.values().unwrap().coin().observation().sequence(),
        5
    );
    assert!(snapshot.last_invalidation().is_none());
    assert_eq!(snapshot.history().len(), 2);
    session.close().await;
    eof(&mut peer).await;
    actor_task.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
}

#[tokio::test]
async fn coin_actor_never_bootstraps_typed_provenance_from_latest_assets() {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor.latest_assets = Some(crate::assets::Snapshot::full(
        u64::MAX,
        Some(json!({"lev":80,"coin":999999,"activity":120})),
    ));
    let missing = actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(missing.cursor(), 2);
    assert!(missing.values().is_none());
    assert!(missing.last_invalidation().is_none());
    assert!(missing.history().is_empty());
    remember(&mut actor, full(21056));
    let native = actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(native.values().unwrap().coin().value(), 21056);
    assert_eq!(native.values().unwrap().full_baseline().sequence(), 3);
    assert_eq!(native.session_nonce(), session.scope_nonce());
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn coin_actor_refresh_is_real_10300_with_new_full_then_absolute_update_and_ordinary_cursor() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    let before = actor.sequence;
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(actor.observe_coin(CoinQuery::Refresh, &cancel), async {
        read_coin(&mut peer).await;
        let mut bytes = full(20000);
        bytes.extend(frame(1199, json!({"time":NOW+1})));
        bytes.extend(frame(
            10305,
            json!({"assets":[{"label":1,"val":19000},{"label":15,"val":999}]}),
        ));
        peer.write_all(&bytes).await.unwrap();
    });
    let snapshot = result.unwrap();
    assert_eq!(snapshot.session_nonce(), session.scope_nonce());
    assert_eq!(snapshot.cursor(), before + 3);
    assert_eq!(
        snapshot.values().unwrap().full_baseline().sequence(),
        before + 1
    );
    assert_eq!(
        snapshot.values().unwrap().coin().observation().sequence(),
        before + 3
    );
    assert_eq!(snapshot.values().unwrap().coin().value(), 19000);
    assert_eq!(actor.index, 0, "10300 must not acquire a signing request");
    assert_eq!(session.clock_sequence.load(Ordering::SeqCst), before + 2);
    assert!(snapshot.last_invalidation().is_none());
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn coin_actor_public_refresh_cannot_return_a_cached_full_as_a_new_read() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    let before = actor.sequence;
    let cancel = CancellationToken::new();
    let remote = cancel.clone();
    let server = tokio::spawn(async move {
        read_coin(&mut peer).await;
        remote.cancel();
        eof(&mut peer).await;
    });
    let actor_task = tokio::spawn(actor.run());
    let error = session.refresh_coin(&cancel).await.unwrap_err();
    assert_eq!(error, Error::after(Cause::Cancelled, Effect::ReadOnly));
    actor_task.await.unwrap();
    server.await.unwrap();
    assert!(!session.is_connected());
    let first = session.close_diagnostic().unwrap();
    assert_eq!(first.reason, CloseReason::RequestCancelled);
    assert_eq!(first.writes_started, 1);
    assert_eq!(first.packets_received, before);
    session.close().await;
    assert_eq!(session.close_diagnostic(), Some(first));
}

#[tokio::test]
async fn coin_actor_first_refresh_full_must_itself_be_complete_and_native() {
    for trailing in [false, true] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        remember(&mut actor, full(21056));
        let queued = queue_coin(&session, CoinQuery::Refresh, CancellationToken::new()).await;
        let follower = queue_coin(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
        let server = tokio::spawn(async move {
            read_coin(&mut peer).await;
            let bytes = if trailing {
                let mut bytes = full(20000);
                let size = u32::from_be_bytes(bytes[..4].try_into().unwrap());
                bytes[..4].copy_from_slice(&(size + 1).to_be_bytes());
                bytes.push(7);
                bytes
            } else {
                codec::frame(10302, &[0]).unwrap()
            };
            peer.write_all(&bytes).await.unwrap();
            eof(&mut peer).await;
        });
        let actor_task = tokio::spawn(actor.run());
        assert_eq!(
            queued.await.unwrap().unwrap_err(),
            Error::after(Cause::InvalidPacket, Effect::ReadOnly)
        );
        assert_eq!(
            follower.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        actor_task.await.unwrap();
        server.await.unwrap();
        let first = session.close_diagnostic().unwrap();
        assert_eq!(first.reason, CloseReason::InvalidPacket);
        assert_eq!(first.command, Some(10300));
        assert_eq!(first.expected, Some(10302));
        assert_eq!(first.outcome, Some("unconfirmedRead"));
        assert_eq!(first.writes_started, 1);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
    }
}

#[tokio::test]
async fn coin_actor_queued_getters_drain_bad_relevant_input_after_an_ordinary_request() {
    for fault in ["badFull", "badUpdate", "trailingFull", "duplicateLabels"] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        remember(&mut actor, full(21056));
        let before = actor.sequence;
        actor.buffer = frame(1199, json!({"time":NOW}));
        actor.buffer.extend(match fault {
            "badFull" => codec::frame(10302, &[0]).unwrap(),
            "badUpdate" => codec::frame(10305, &[0]).unwrap(),
            "trailingFull" => {
                let mut bytes = full(20000);
                let size = u32::from_be_bytes(bytes[..4].try_into().unwrap());
                bytes[..4].copy_from_slice(&(size + 1).to_be_bytes());
                bytes.push(7);
                bytes
            }
            "duplicateLabels" => frame(
                10305,
                json!({"assets":[{"label":1,"val":20000},{"label":1,"val":19000}]}),
            ),
            _ => unreachable!(),
        });
        let previous = queue_clock(&session, &actor.codec).await;
        let queued = queue_coin(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
        let actor_task = tokio::spawn(actor.run());
        read_clock(&mut peer).await;
        previous.await.unwrap().unwrap();
        let snapshot = queued.await.unwrap().unwrap();
        assert!(snapshot.values().is_none(), "{fault}");
        assert_eq!(snapshot.cursor(), before + 2, "{fault}");
        assert_eq!(
            snapshot.last_invalidation().unwrap().kind(),
            if matches!(fault, "badFull" | "trailingFull") {
                CoinInvalidationKind::InvalidFull
            } else {
                CoinInvalidationKind::InvalidUpdate
            },
            "{fault}"
        );
        assert_eq!(
            snapshot
                .last_invalidation()
                .unwrap()
                .observation()
                .sequence(),
            before + 2,
            "{fault}"
        );
        assert!(session.is_connected(), "{fault}");
        assert!(session.close_diagnostic().is_none(), "{fault}");
        session.close().await;
        eof(&mut peer).await;
        actor_task.await.unwrap();
        assert_eq!(session.close_diagnostic().unwrap().writes_started, 2);
    }
}

#[tokio::test]
async fn coin_actor_partial_input_is_refused_without_stale_publication_and_can_finish_later() {
    for query in [CoinQuery::Snapshot, CoinQuery::Refresh] {
        let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        remember(&mut actor, full(21056));
        let before = actor.sequence;
        let update = frame(10305, json!({"assets":[{"label":1,"val":20000}]}));
        actor.buffer = update[..3].to_vec();
        assert_eq!(
            actor
                .observe_coin(query, &CancellationToken::new())
                .await
                .unwrap_err(),
            Error::before(Cause::ScopeChanged)
        );
        assert_eq!(actor.buffer, update[..3]);
        assert_eq!(actor.sequence, before);
        assert!(session.close_diagnostic().is_none());
        actor.buffer.extend_from_slice(&update[3..]);
        let snapshot = actor
            .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(snapshot.cursor(), before + 1);
        assert_eq!(snapshot.values().unwrap().coin().value(), 20000);
        assert_eq!(actor.index, 0);
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn coin_actor_guard_drain_budget_never_publishes_before_remaining_bad_input_is_observed() {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    let before = actor.sequence;
    for _ in 0..GUARD_FRAME_BUDGET {
        actor.buffer.extend(frame(1199, json!({"time":NOW})));
    }
    actor.buffer.extend(codec::frame(10305, &[0]).unwrap());
    assert_eq!(
        actor
            .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged)
    );
    assert_eq!(actor.sequence, before + GUARD_FRAME_BUDGET as u64);
    assert!(!actor.buffer.is_empty());
    assert!(session.close_diagnostic().is_none());
    let snapshot = actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert!(actor.buffer.is_empty());
    assert!(snapshot.values().is_none());
    assert_eq!(snapshot.cursor(), before + GUARD_FRAME_BUDGET as u64 + 1);
    assert_eq!(
        snapshot.last_invalidation().unwrap().kind(),
        CoinInvalidationKind::InvalidUpdate
    );
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn coin_actor_ready_eof_notice_and_invalid_frame_refuse_prewire_and_keep_first_close() {
    for query in [CoinQuery::Snapshot, CoinQuery::Refresh] {
        for fault in ["eof", "notice", "framing"] {
            let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
            remember(&mut actor, full(21056));
            match fault {
                "eof" => {
                    peer.shutdown().await.unwrap();
                    actor.stream.readable().await.unwrap();
                }
                "notice" => {
                    actor.buffer = frame(10310, json!({"is_show":1,"msg":"fixture-close"}));
                }
                "framing" => actor.buffer = vec![0, 0, 0, 1, 0],
                _ => unreachable!(),
            }
            let error = actor
                .observe_coin(query, &CancellationToken::new())
                .await
                .unwrap_err();
            assert_eq!(
                error,
                Error::before(if fault == "framing" {
                    Cause::InvalidPacket
                } else {
                    Cause::Disconnected
                }),
                "{fault}"
            );
            assert_eq!(actor.index, 0);
            let first = session.close_diagnostic().unwrap();
            assert_eq!(first.outcome, Some("notSent"));
            assert_eq!(first.writes_started, 0);
            assert_eq!(
                first.reason,
                match fault {
                    "eof" => CloseReason::PeerEof,
                    "notice" => CloseReason::ServerClosed,
                    _ => CloseReason::InvalidPacket,
                }
            );
            finish(session, actor, peer).await;
        }
    }
}

#[tokio::test]
async fn coin_actor_queued_getters_cannot_hide_ready_eof_or_server_close_behind_a_request() {
    for notice in [false, true] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        remember(&mut actor, full(21056));
        actor.buffer = frame(1199, json!({"time":NOW}));
        if notice {
            actor
                .buffer
                .extend(frame(10310, json!({"is_show":1,"msg":"fixture-close"})));
        } else {
            peer.shutdown().await.unwrap();
            actor.stream.readable().await.unwrap();
        }
        let previous = queue_clock(&session, &actor.codec).await;
        let queued = queue_coin(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
        let follower = queue_coin(&session, CoinQuery::Refresh, CancellationToken::new()).await;
        let actor_task = tokio::spawn(actor.run());
        read_clock(&mut peer).await;
        previous.await.unwrap().unwrap();
        assert_eq!(
            queued.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        assert_eq!(
            follower.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        actor_task.await.unwrap();
        eof(&mut peer).await;
        let first = session.close_diagnostic().unwrap();
        assert_eq!(
            first.reason,
            if notice {
                CloseReason::ServerClosed
            } else {
                CloseReason::PeerEof
            }
        );
        assert_eq!(first.outcome, Some("notSent"));
        assert_eq!(first.writes_started, 2);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
    }
}

#[tokio::test]
async fn coin_actor_refresh_rechecks_the_complete_ready_tail_before_returning_a_full_balance() {
    for fault in ["badUpdate", "badFull", "partial", "notice", "eof"] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        remember(&mut actor, full(21056));
        let queued = queue_coin(&session, CoinQuery::Refresh, CancellationToken::new()).await;
        let follower = queue_coin(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
        let server = tokio::spawn(async move {
            read_coin(&mut peer).await;
            let mut bytes = full(20000);
            bytes.extend(match fault {
                "badUpdate" => codec::frame(10305, &[0]).unwrap(),
                "badFull" => codec::frame(10302, &[0]).unwrap(),
                "partial" => {
                    frame(10305, json!({"assets":[{"label":1,"val":19000}]}))[..3].to_vec()
                }
                "notice" => frame(10310, json!({"is_show":1,"msg":"fixture-close"})),
                "eof" => vec![],
                _ => unreachable!(),
            });
            peer.write_all(&bytes).await.unwrap();
            if fault == "eof" {
                peer.shutdown().await.unwrap();
            }
            eof(&mut peer).await;
        });
        let actor_task = tokio::spawn(actor.run());
        let error = queued.await.unwrap().unwrap_err();
        assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
        assert_eq!(
            follower.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected),
            "{fault}"
        );
        actor_task.await.unwrap();
        server.await.unwrap();
        let first = session.close_diagnostic().unwrap();
        assert_eq!(first.outcome, Some("unconfirmedRead"), "{fault}");
        assert_eq!(first.writes_started, 1, "{fault}");
        if fault == "notice" {
            assert_eq!(first.reason, CloseReason::ServerClosed);
        }
        if fault == "eof" {
            assert_eq!(first.reason, CloseReason::PeerEof);
        }
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
    }
}

#[tokio::test]
async fn coin_actor_fresh_full_heals_old_invalidity_but_keeps_its_observed_history() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    remember(&mut actor, codec::frame(10305, &[0]).unwrap());
    let invalid = actor.coins.snapshot().last_invalidation().cloned().unwrap();
    let before = actor.sequence;
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(actor.observe_coin(CoinQuery::Refresh, &cancel), async {
        read_coin(&mut peer).await;
        peer.write_all(&full(20000)).await.unwrap();
    });
    let snapshot = result.unwrap();
    assert_eq!(snapshot.values().unwrap().coin().value(), 20000);
    assert_eq!(
        snapshot.values().unwrap().full_baseline().sequence(),
        before + 1
    );
    assert_eq!(snapshot.last_invalidation(), Some(&invalid));
    assert_eq!(snapshot.history_after(before).unwrap().len(), 1);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn coin_actor_later_full_can_heal_a_ready_bad_update_without_erasing_that_event() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    let before = actor.sequence;
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(actor.observe_coin(CoinQuery::Refresh, &cancel), async {
        read_coin(&mut peer).await;
        let mut bytes = full(20000);
        bytes.extend(codec::frame(10305, &[0]).unwrap());
        bytes.extend(full(19000));
        peer.write_all(&bytes).await.unwrap();
    });
    let snapshot = result.unwrap();
    assert_eq!(snapshot.cursor(), before + 3);
    assert_eq!(snapshot.values().unwrap().coin().value(), 19000);
    assert_eq!(
        snapshot.values().unwrap().full_baseline().sequence(),
        before + 3
    );
    let invalid = snapshot.last_invalidation().unwrap();
    assert_eq!(invalid.kind(), CoinInvalidationKind::InvalidUpdate);
    assert_eq!(invalid.observation().sequence(), before + 2);
    let events = snapshot.history_after(before).unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].value(), Some(20000));
    assert_eq!(
        events[1].invalidation(),
        Some(CoinInvalidationKind::InvalidUpdate)
    );
    assert_eq!(events[2].value(), Some(19000));
    assert!(events[2].is_full());
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn coin_actor_pre_cancel_and_queued_cancel_do_not_refresh_or_close_the_session() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        session.coin_snapshot(&cancel).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert_eq!(
        session.refresh_coin(&cancel).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    actor.buffer = frame(1199, json!({"time":NOW}));
    let previous = queue_clock(&session, &actor.codec).await;
    let queued = queue_coin(&session, CoinQuery::Snapshot, cancel.clone()).await;
    let refresh = queue_coin(&session, CoinQuery::Refresh, cancel).await;
    let actor_task = tokio::spawn(actor.run());
    read_clock(&mut peer).await;
    previous.await.unwrap().unwrap();
    assert_eq!(
        queued.await.unwrap().unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert_eq!(
        refresh.await.unwrap().unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert!(session.is_connected());
    assert!(session.close_diagnostic().is_none());
    session.close().await;
    eof(&mut peer).await;
    actor_task.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 2);
}

#[tokio::test]
async fn coin_actor_final_session_response_rechecks_cancellation_after_actor_observation() {
    for query in [CoinQuery::Snapshot, CoinQuery::Refresh] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        remember(&mut actor, full(21056));
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let caller = async {
            match query {
                CoinQuery::Snapshot => session.coin_snapshot(&cancel).await,
                CoinQuery::Refresh => session.refresh_coin(&cancel).await,
            }
        };
        let actor_boundary = async {
            let Message::CoinQuery {
                query,
                cancel,
                reply,
            } = actor.receiver.recv().await.unwrap()
            else {
                panic!("expected coin observation")
            };
            let result = actor.observe_coin(query, &cancel).await;
            assert!(
                result.is_ok(),
                "the last actor observation must have completed"
            );
            remote.cancel();
            reply.send(result).unwrap();
        };
        let peer_boundary = async {
            if matches!(query, CoinQuery::Refresh) {
                read_coin(&mut peer).await;
                peer.write_all(&full(20000)).await.unwrap();
            }
        };
        let (result, (), ()) = tokio::join!(caller, actor_boundary, peer_boundary);
        assert_eq!(
            result.unwrap_err(),
            match query {
                CoinQuery::Snapshot => Error::before(Cause::Cancelled),
                CoinQuery::Refresh => Error::after(Cause::Cancelled, Effect::ReadOnly),
            }
        );
        assert!(session.is_connected());
        assert!(session.close_diagnostic().is_none());
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn coin_actor_same_balance_and_cursor_still_keep_different_native_session_nonces() {
    let (first, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let (second, mut other, other_peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    remember(&mut actor, full(21056));
    remember(&mut other, full(21056));
    let first_snapshot = actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    let second_snapshot = other
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(first_snapshot.cursor(), second_snapshot.cursor());
    assert_eq!(
        first_snapshot.values().unwrap().coin().value(),
        second_snapshot.values().unwrap().coin().value()
    );
    assert_eq!(first_snapshot.session_nonce(), first.scope_nonce());
    assert_eq!(second_snapshot.session_nonce(), second.scope_nonce());
    assert_ne!(
        first_snapshot.session_nonce(),
        second_snapshot.session_nonce()
    );
    finish(first, actor, peer).await;
    finish(second, other, other_peer).await;
}

#[tokio::test]
async fn coin_actor_history_eviction_tracks_actual_global_receive_sequences() {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let before = actor.sequence;
    for coin in 1..=130 {
        remember(&mut actor, full(coin));
    }
    let snapshot = actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(snapshot.cursor(), before + 130);
    assert_eq!(snapshot.history().len(), 128);
    assert!(snapshot.history_after(before).is_err());
    assert!(snapshot.history_after(before + 1).is_err());
    assert_eq!(snapshot.history_after(before + 2).unwrap().len(), 128);
    assert!(snapshot.history_after(before + 130).unwrap().is_empty());
    assert!(snapshot.history_after(before + 131).is_err());
    assert_eq!(snapshot.values().unwrap().coin().value(), 130);
    assert_eq!(actor.cache.len(), 128);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn coin_actor_reads_keep_native_clock_and_role_generation_rules_without_new_clock_reads() {
    let (session, mut actor, peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    let original = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    remember(&mut actor, full(21056));
    actor.buffer = frame(10305, json!({"assets":[{"label":1,"val":20000}]}));
    let coin = actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(coin.cursor(), 4);
    assert_eq!(original.server_time(&session).unwrap(), i64::from(NOW));
    assert_eq!(session.clock_sequence.load(Ordering::SeqCst), 2);
    assert_eq!(session.role_sequence.load(Ordering::SeqCst), 1);
    assert_eq!(actor.activity_epoch.load(Ordering::SeqCst), 0);
    assert_eq!(actor.inventory_epoch.load(Ordering::SeqCst), 0);
    scope
        .check(
            &actor.codec,
            actor.session_nonce,
            actor.latest_role.as_ref(),
            actor.native_clock.as_ref(),
            0,
            &Constraints::role_day(),
        )
        .unwrap();
    actor.buffer = frame(1199, json!({"time":NOW+1}));
    actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(original.server_time(&session), Err(Cause::ScopeChanged));
    assert_eq!(session.clock_sequence.load(Ordering::SeqCst), 5);
    let mut role = actor.latest_role.as_ref().unwrap().data.clone().unwrap();
    role["rid"] = json!(8);
    actor.buffer = frame(10301, role);
    actor
        .observe_coin(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(session.role_sequence.load(Ordering::SeqCst), 6);
    assert_eq!(
        scope
            .check(
                &actor.codec,
                actor.session_nonce,
                actor.latest_role.as_ref(),
                actor.native_clock.as_ref(),
                0,
                &Constraints::role_day(),
            )
            .err(),
        Some(Cause::ScopeChanged)
    );
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}
