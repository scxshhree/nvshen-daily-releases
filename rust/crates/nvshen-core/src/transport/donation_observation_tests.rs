use super::*;
use crate::donation::{Next, Planner, Rules};

const NOW: u32 = 1793621877;

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}

fn role(gid: u32) -> Vec<u8> {
    frame(
        10301,
        json!({
            "rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,
            "gid":gid,"gsrv_id":if gid == 0 { "" } else { "ns_300" },
        }),
    )
}

fn guild(gid: u32) -> Vec<u8> {
    frame(
        13518,
        json!({"gid":gid,"gsrv_id":if gid == 0 { "" } else { "ns_300" }}),
    )
}

fn own(count: u8, activity: u32) -> Vec<u8> {
    frame(
        13523,
        json!({
            "donate_list":[{"type":1,"num":count},{"type":2,"num":0},{"type":3,"num":0}],
            "boxes":[],"donate_exp":activity,"day_send_num":0,"day_recv_num":0,
        }),
    )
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

fn current_native(actor: &mut Actor, count: u8, activity: u32, coin: u32) {
    let mut bytes = role(9);
    bytes.extend(guild(9));
    bytes.extend(own(count, activity));
    bytes.extend(full(coin));
    remember(actor, bytes);
}

async fn seeded() -> (Session, Actor, TcpStream) {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    assert_eq!(actor.sequence, 2);
    assert_eq!(actor.donation.snapshot().cursor(), 2);
    assert_eq!(actor.coins.snapshot().cursor(), 2);
    current_native(&mut actor, 0, 0, 21056);
    (session, actor, peer)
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
    assert_eq!(
        peer.read(&mut byte).await.unwrap(),
        0,
        "unexpected extra native send"
    );
}

async fn finish(session: Session, mut actor: Actor, mut peer: TcpStream) {
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(Duration::from_secs(1), session.close())
        .await
        .unwrap();
}

async fn queue_pair(
    session: &Session,
    query: CoinQuery,
    cancel: CancellationToken,
) -> oneshot::Receiver<Result<DonationObservation, Error>> {
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::DonationObservation {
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
async fn donation_actor_initial_and_ordinary_packets_share_actual_nonce_cursor_and_raw_facts() {
    let (session, mut actor, mut peer) = seeded().await;
    let original = actor.donation.snapshot();
    let raw = original.packets().own().unwrap().packet().body.clone();
    let observed = original.packets().own().unwrap().observed_at();
    remember(&mut actor, frame(1199, json!({"time":NOW+1})));
    remember(&mut actor, frame(13575, json!({"donate_exp":1000})));
    let expected = actor.sequence;
    let task = tokio::spawn(actor.run());
    let pair = session
        .donation_observation(&CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(pair.cursor(), expected);
    assert_eq!(pair.donation().cursor(), pair.coin().cursor());
    assert_eq!(pair.coin().session_nonce(), session.scope_nonce());
    assert_eq!(pair.donation().session_nonce(), session.scope_nonce());
    assert_eq!(pair.donation().packets().own().unwrap().packet().body, raw);
    assert_eq!(
        pair.donation().packets().own().unwrap().observed_at(),
        observed
    );
    let inspection = pair
        .donation()
        .retained_inspection(&Codec::new(crate::PROTOCOL).unwrap())
        .unwrap();
    assert_eq!(inspection.state().unwrap().own_counts(), [0, 0, 0]);
    assert_eq!(inspection.state().unwrap().activity(), 1000);
    assert_eq!(session.clock_sequence.load(Ordering::SeqCst), expected - 1);
    session.close().await;
    eof(&mut peer).await;
    task.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
}

#[tokio::test]
async fn donation_actor_fresh_coin_and_coalesced_business_updates_are_captured_without_a_second_getter(
) {
    let (session, mut actor, mut peer) = seeded().await;
    let before = actor.sequence;
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(
        actor.observe_donation_observation(CoinQuery::Refresh, &cancel),
        async {
            read_coin(&mut peer).await;
            let mut bytes = guild(9);
            bytes.extend(own(0, 1000));
            bytes.extend(full(21056));
            bytes.extend(frame(13575, json!({"donate_exp":2000})));
            bytes.extend(frame(10305, json!({"assets":[{"label":1,"val":20000}]})));
            bytes.extend(frame(1199, json!({"time":NOW+1})));
            peer.write_all(&bytes).await.unwrap();
        },
    );
    let pair = result.unwrap();
    assert_eq!(pair.cursor(), before + 6);
    assert_eq!(pair.donation().cursor(), before + 6);
    assert_eq!(
        pair.coin().values().unwrap().full_baseline().sequence(),
        before + 3
    );
    assert_eq!(pair.coin().values().unwrap().coin().value(), 20000);
    let inspection = pair.donation().retained_inspection(&actor.codec).unwrap();
    assert_eq!(inspection.state().unwrap().full_sequence(), before + 2);
    assert_eq!(inspection.state().unwrap().activity(), 2000);
    assert_eq!(
        actor.index, 0,
        "the paired refresh sends only unsigned10300"
    );
    assert_eq!(session.clock_sequence.load(Ordering::SeqCst), before + 6);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_public_caches_cannot_bootstrap_private_native_facts() {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor.latest_assets = Some(crate::assets::Snapshot::full(
        u64::MAX,
        Some(json!({"coin":999999,"lev":80,"activity":120})),
    ));
    let error = actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(error, Error::before(Cause::ScopeChanged));
    assert_eq!(actor.sequence, 2);
    assert!(actor.coins.snapshot().values().is_none());
    assert!(session.close_diagnostic().is_none());
    current_native(&mut actor, 0, 0, 21056);
    actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_queued_getter_after_real_read_drains_malformed_own_before_capture() {
    let (session, actor, mut peer) = seeded().await;
    let first = queue_clock(&session, &actor.codec).await;
    let pair = queue_pair(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
    let task = tokio::spawn(actor.run());
    read_clock(&mut peer).await;
    let mut bytes = frame(1199, json!({"time":NOW+1}));
    bytes.extend(codec::frame(13523, &[0]).unwrap());
    peer.write_all(&bytes).await.unwrap();
    assert!(first.await.unwrap().is_ok());
    assert_eq!(
        pair.await.unwrap().unwrap_err(),
        Error::before(Cause::ScopeChanged)
    );
    assert!(session.is_connected());
    session.close().await;
    eof(&mut peer).await;
    task.await.unwrap();
}

#[tokio::test]
async fn donation_actor_getter_queued_behind_an_observed_heartbeat_drains_its_coalesced_tail() {
    let (session, mut actor, mut peer) = seeded().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    actor.last_io = Instant::now() - Duration::from_secs(3601);
    let task = tokio::spawn(actor.run());
    read_clock(&mut peer).await;
    let pair = queue_pair(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
    let mut bytes = frame(1199, json!({"time":NOW+1}));
    bytes.extend(codec::frame(13575, &[0]).unwrap());
    peer.write_all(&bytes).await.unwrap();
    assert_eq!(
        pair.await.unwrap().unwrap_err(),
        Error::before(Cause::ScopeChanged)
    );
    assert!(session.is_connected());
    session.close().await;
    eof(&mut peer).await;
    task.await.unwrap();
    assert!(session.close_diagnostic().unwrap().writes_started >= 2);
}

#[tokio::test]
async fn donation_actor_queued_read_tail_reports_actual_latest_own_and_shared_not_cached_values() {
    let (session, actor, mut peer) = seeded().await;
    let before = actor.sequence;
    let first = queue_clock(&session, &actor.codec).await;
    let pair = queue_pair(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
    let task = tokio::spawn(actor.run());
    read_clock(&mut peer).await;
    let mut bytes = frame(1199, json!({"time":NOW+1}));
    bytes.extend(guild(9));
    bytes.extend(own(1, 1000));
    bytes.extend(frame(13575, json!({"donate_exp":2000})));
    bytes.extend(frame(10305, json!({"assets":[{"label":1,"val":1056}]})));
    peer.write_all(&bytes).await.unwrap();
    first.await.unwrap().unwrap();
    let pair = pair.await.unwrap().unwrap();
    assert_eq!(pair.cursor(), before + 5);
    let inspection = pair
        .donation()
        .retained_inspection(&Codec::new(crate::PROTOCOL).unwrap())
        .unwrap();
    assert_eq!(inspection.state().unwrap().own_counts(), [1, 0, 0]);
    assert_eq!(inspection.state().unwrap().activity(), 2000);
    assert_eq!(pair.coin().values().unwrap().coin().value(), 1056);
    session.close().await;
    eof(&mut peer).await;
    task.await.unwrap();
}

#[tokio::test]
async fn donation_actor_latest_malformed_facts_refuse_without_reusing_old_native_values() {
    for command in [10301, 13518, 13523, 13575, 10302, 10305] {
        let (session, mut actor, peer) = seeded().await;
        remember(&mut actor, codec::frame(command, &[0]).unwrap());
        let error = actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged), "{command}");
        if [10302, 10305].contains(&command) {
            assert!(actor.coins.snapshot().values().is_none());
        } else {
            assert!(actor.donation.snapshot().last_invalidation().is_some());
        }
        assert!(session.is_connected());
        assert!(session.close_diagnostic().is_none());
        current_native(&mut actor, 0, 2000, 21056);
        let pair = actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(pair.cursor(), actor.sequence);
        assert_eq!(pair.coin().values().unwrap().coin().value(), 21056);
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn donation_actor_partial_ready_input_refuses_and_is_preserved_until_native_completion() {
    let (session, mut actor, peer) = seeded().await;
    let before = actor.sequence;
    let bytes = frame(13575, json!({"donate_exp":1000}));
    actor.buffer = bytes[..3].to_vec();
    assert_eq!(
        actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged),
    );
    assert_eq!(actor.sequence, before);
    assert_eq!(actor.buffer, bytes[..3]);
    assert!(session.close_diagnostic().is_none());
    actor.buffer.extend_from_slice(&bytes[3..]);
    let pair = actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(pair.cursor(), before + 1);
    assert_eq!(
        pair.donation()
            .retained_inspection(&actor.codec)
            .unwrap()
            .state()
            .unwrap()
            .activity(),
        1000,
    );
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_oversized_ready_frame_and_retained_native_limit_never_publish_a_pair() {
    let (session, mut actor, peer) = seeded().await;
    let oversized = codec::frame(13523, &vec![0; 256 * 1024 + 1]).unwrap();
    actor.buffer = oversized.clone();
    let before = actor.sequence;
    assert_eq!(
        actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged),
    );
    assert_eq!(actor.sequence, before);
    assert_eq!(actor.buffer, oversized);
    let buffered = std::mem::take(&mut actor.buffer);
    remember(&mut actor, buffered);
    assert!(actor.donation.snapshot().last_invalidation().is_some());
    assert_eq!(
        actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged),
    );
    current_native(&mut actor, 0, 0, 21056);
    actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_exhausted_frame_budget_keeps_unprocessed_input_and_requires_new_coherent_facts(
) {
    let (session, mut actor, peer) = seeded().await;
    let before = actor.sequence;
    for _ in 0..=GUARD_FRAME_BUDGET {
        actor.buffer.extend(frame(1199, json!({"time":NOW+1})));
    }
    let error = actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(error, Error::before(Cause::ScopeChanged));
    assert_eq!(actor.sequence, before + GUARD_FRAME_BUDGET as u64);
    assert!(!actor.buffer.is_empty());
    assert!(session.close_diagnostic().is_none());
    assert_eq!(
        actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged),
    );
    assert!(actor.buffer.is_empty());
    current_native(&mut actor, 0, 0, 21056);
    actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_evicted_native_checkpoint_is_not_rebuilt_from_latest_slots() {
    let (session, mut actor, peer) = seeded().await;
    for _ in 0..130 {
        remember(&mut actor, frame(1199, json!({"time":NOW+1})));
    }
    let snapshot = actor.donation.snapshot();
    assert!(snapshot.inspection(&actor.codec).is_ok());
    assert!(snapshot.retained_inspection(&actor.codec).is_err());
    assert_eq!(
        actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged),
    );
    current_native(&mut actor, 0, 0, 21056);
    actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_evicted_coin_full_baseline_refuses_even_with_a_new_current_business_checkpoint(
) {
    let (session, mut actor, peer) = seeded().await;
    let original_full = actor
        .coins
        .snapshot()
        .values()
        .unwrap()
        .full_baseline()
        .sequence();
    for _ in 0..130 {
        remember(
            &mut actor,
            frame(10305, json!({"assets":[{"label":1,"val":21056}]})),
        );
    }
    let mut business = role(9);
    business.extend(guild(9));
    business.extend(own(0, 0));
    remember(&mut actor, business);
    assert!(actor
        .donation
        .snapshot()
        .retained_inspection(&actor.codec)
        .is_ok());
    let coins = actor.coins.snapshot();
    assert_eq!(
        coins.values().unwrap().full_baseline().sequence(),
        original_full
    );
    assert!(coins.history_after(original_full).is_err());
    assert_eq!(
        actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged),
    );
    remember(&mut actor, full(21056));
    actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_foreign_nonce_or_stale_coin_cursor_cannot_be_captured_as_a_pair() {
    let (session, mut actor, peer) = seeded().await;
    let (other_session, other, other_peer) = seeded().await;
    let cancel = CancellationToken::new();
    let foreign = other.coins.snapshot();
    assert_eq!(foreign.cursor(), actor.sequence);
    assert_ne!(foreign.session_nonce(), actor.session_nonce);
    assert_eq!(
        actor
            .capture_donation_observation(foreign, &cancel)
            .unwrap_err(),
        Cause::InvalidPacket
    );
    let old = actor.coins.snapshot();
    remember(&mut actor, frame(1199, json!({"time":NOW+1})));
    assert_eq!(
        actor
            .capture_donation_observation(old, &cancel)
            .unwrap_err(),
        Cause::InvalidPacket
    );
    let pair = actor
        .observe_donation_observation(CoinQuery::Snapshot, &cancel)
        .await
        .unwrap();
    assert_eq!(pair.cursor(), actor.sequence);
    assert_eq!(pair.coin().session_nonce(), session.scope_nonce());
    finish(session, actor, peer).await;
    finish(other_session, other, other_peer).await;
}

#[tokio::test]
async fn donation_actor_failed_fresh_coin_read_or_postread_pair_never_falls_back_and_drains_followers(
) {
    for fault in [
        "badFull",
        "partialTail",
        "eof",
        "notice",
        "cancel",
        "badOwnAfterFull",
        "badCoinAfterFull",
    ] {
        let (session, actor, mut peer) = seeded().await;
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let active = queue_pair(&session, CoinQuery::Refresh, cancel).await;
        let follower = queue_pair(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
        let server = tokio::spawn(async move {
            read_coin(&mut peer).await;
            match fault {
                "cancel" => remote.cancel(),
                "eof" => peer.shutdown().await.unwrap(),
                _ => {
                    let bytes = match fault {
                        "badFull" => codec::frame(10302, &[0]).unwrap(),
                        "notice" => frame(10310, json!({"msg":"fixture close"})),
                        "partialTail" => {
                            let mut bytes = full(21056);
                            bytes.extend([0, 0]);
                            bytes
                        }
                        "badOwnAfterFull" => {
                            let mut bytes = full(21056);
                            bytes.extend(codec::frame(13523, &[0]).unwrap());
                            bytes
                        }
                        _ => {
                            let mut bytes = full(21056);
                            bytes.extend(codec::frame(10305, &[0]).unwrap());
                            bytes
                        }
                    };
                    peer.write_all(&bytes).await.unwrap();
                }
            }
            eof(&mut peer).await;
        });
        let task = tokio::spawn(actor.run());
        let error = active.await.unwrap().unwrap_err();
        assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
        assert_eq!(
            error.cause,
            match fault {
                "cancel" => Cause::Cancelled,
                "eof" | "notice" => Cause::Disconnected,
                "partialTail" | "badOwnAfterFull" => Cause::ScopeChanged,
                _ => Cause::InvalidPacket,
            },
            "{fault}"
        );
        assert_eq!(
            follower.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        task.await.unwrap();
        server.await.unwrap();
        let first = session.close_diagnostic().unwrap();
        assert_eq!(first.command, Some(10300));
        assert_eq!(first.expected, Some(10302));
        assert_eq!(first.outcome, Some("unconfirmedRead"));
        assert_eq!(first.writes_started, 1);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
    }
}

#[tokio::test]
async fn donation_actor_precancel_queued_cancel_and_abandoned_refresh_send_nothing() {
    let (session, actor, mut peer) = seeded().await;
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        session.donation_observation(&cancelled).await.unwrap_err(),
        Error::before(Cause::Cancelled),
    );
    assert_eq!(
        session.refresh_donation_coin(&cancelled).await.unwrap_err(),
        Error::before(Cause::Cancelled),
    );
    let queued = queue_pair(&session, CoinQuery::Refresh, cancelled).await;
    let abandoned = queue_pair(&session, CoinQuery::Refresh, CancellationToken::new()).await;
    drop(abandoned);
    let positive = queue_pair(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
    let task = tokio::spawn(actor.run());
    assert_eq!(
        queued.await.unwrap().unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert!(positive.await.unwrap().is_ok());
    assert!(session.is_connected());
    session.close().await;
    eof(&mut peer).await;
    task.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
}

#[tokio::test]
async fn donation_actor_final_session_reply_checks_cancel_after_the_actual_pair_has_completed() {
    for query in [CoinQuery::Snapshot, CoinQuery::Refresh] {
        let (session, mut actor, mut peer) = seeded().await;
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let caller = async {
            match query {
                CoinQuery::Snapshot => session.donation_observation(&cancel).await,
                CoinQuery::Refresh => session.refresh_donation_coin(&cancel).await,
            }
        };
        let boundary = async {
            let Message::DonationObservation {
                query,
                cancel,
                reply,
            } = actor.receiver.recv().await.unwrap()
            else {
                panic!("expected donation pair message")
            };
            let result = actor.observe_donation_observation(query, &cancel).await;
            assert!(
                result.is_ok(),
                "the actual paired observation must complete first"
            );
            remote.cancel();
            reply.send(result).unwrap();
        };
        let wire = async {
            if matches!(query, CoinQuery::Refresh) {
                read_coin(&mut peer).await;
                peer.write_all(&full(21056)).await.unwrap();
            }
        };
        let (result, (), ()) = tokio::join!(caller, boundary, wire);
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
async fn donation_actor_pair_drives_original_planner_and_preflight_without_a_mutation_or_retarget()
{
    let (session, mut actor, mut peer) = seeded().await;
    let cancel = CancellationToken::new();
    let original = actor
        .observe_donation_observation(CoinQuery::Snapshot, &cancel)
        .await
        .unwrap();
    let inspection = original
        .donation()
        .retained_inspection(&actor.codec)
        .unwrap();
    let planner = Planner::new(
        Rules::bundled().unwrap(),
        Some(&json!({"do_donate":true,"claim":false})),
    )
    .unwrap();
    let Next::Action(action) = planner.next(&inspection, Some(original.coin())).unwrap() else {
        panic!("one original donation plan")
    };
    let raw = original
        .donation()
        .packets()
        .own()
        .unwrap()
        .packet()
        .body
        .clone();
    let at = original.donation().packets().own().unwrap().observed_at();
    remember(&mut actor, guild(9));
    remember(&mut actor, own(0, 0));
    let (prepared, ()) = tokio::join!(
        actor.observe_donation_observation(CoinQuery::Refresh, &cancel),
        async {
            read_coin(&mut peer).await;
            peer.write_all(&full(21056)).await.unwrap();
        },
    );
    let prepared = prepared.unwrap();
    let predicate = action
        .retained_predicate(&actor.codec, prepared.donation(), prepared.coin())
        .unwrap();
    assert_eq!(
        predicate.original_packets().own().unwrap().packet().body,
        raw
    );
    assert_eq!(
        predicate.original_packets().own().unwrap().observed_at(),
        at
    );
    predicate
        .check(&actor.codec, prepared.donation(), prepared.coin())
        .unwrap();
    remember(&mut actor, own(1, 1000));
    let changed = actor
        .observe_donation_observation(CoinQuery::Snapshot, &cancel)
        .await
        .unwrap();
    assert!(predicate
        .check(&actor.codec, changed.donation(), changed.coin())
        .is_err());
    assert_eq!(actor.index, 0);
    assert!(actor
        .cache
        .iter()
        .all(|packet| ![13524, 13574, 11080, 11081].contains(&packet.command)));
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn donation_actor_explicit_no_guild_is_idle_but_missing_member_own_is_not_fabricated() {
    for member in [false, true] {
        let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        if member {
            remember(&mut actor, role(9));
            remember(&mut actor, guild(9));
        } else {
            remember(&mut actor, guild(0));
        }
        remember(&mut actor, full(21056));
        let result = actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await;
        if member {
            assert_eq!(result.unwrap_err(), Error::before(Cause::ScopeChanged));
            assert!(actor.donation.snapshot().packets().own().is_none());
            remember(&mut actor, own(0, 0));
            actor
                .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
                .await
                .unwrap();
        } else {
            let pair = result.unwrap();
            let inspection = pair.donation().retained_inspection(&actor.codec).unwrap();
            assert!(inspection.guild().is_none());
            assert!(inspection.state().is_none());
            let planner = Planner::new(Rules::bundled().unwrap(), None).unwrap();
            assert!(matches!(
                planner.next(&inspection, Some(pair.coin())).unwrap(),
                Next::Idle(_)
            ));
        }
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn donation_actor_ready_eof_close_notice_and_framing_refuse_and_retain_the_first_close() {
    for fault in ["eof", "notice", "framing"] {
        let (session, mut actor, mut peer) = seeded().await;
        let before = actor.sequence;
        match fault {
            "eof" => {
                peer.shutdown().await.unwrap();
                actor.stream.readable().await.unwrap();
            }
            "notice" => actor.buffer = frame(10310, json!({"msg":"fixture close"})),
            _ => actor.buffer = vec![0, 0, 0, 1],
        }
        let error = actor
            .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(
            error,
            Error::before(if fault == "framing" {
                Cause::InvalidPacket
            } else {
                Cause::Disconnected
            })
        );
        if fault == "notice" {
            assert_eq!(actor.sequence, before + 1);
            assert_eq!(actor.donation.snapshot().cursor(), before + 1);
            assert_eq!(actor.coins.snapshot().cursor(), before + 1);
        }
        let first = session.close_diagnostic().unwrap();
        actor.stream.shutdown().await.unwrap();
        eof(&mut peer).await;
        drop(actor);
        tokio::time::timeout(Duration::from_secs(1), session.close())
            .await
            .unwrap();
        assert_eq!(session.close_diagnostic(), Some(first.clone()));
        assert_eq!(first.writes_started, 0);
    }
}

#[tokio::test]
async fn donation_actor_pair_keeps_original_wallet_public_assets_role_clock_and_epoch_consumers() {
    let (session, mut actor, peer) = seeded().await;
    let old_role = session.role_sequence.load(Ordering::SeqCst);
    let mut bytes = frame(
        10305,
        json!({"assets":[
            {"label":1,"val":20000},{"label":3,"val":450},{"label":4,"val":20},
        ]}),
    );
    bytes.extend(frame(1199, json!({"time":NOW+1})));
    bytes.extend(frame(16607, json!({"type":0})));
    bytes.extend(frame(10510, json!({})));
    actor.buffer = bytes;
    let pair = actor
        .observe_donation_observation(CoinQuery::Snapshot, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(pair.cursor(), actor.sequence);
    assert_eq!(pair.coin().values().unwrap().coin().value(), 20000);
    assert_eq!(session.role_sequence.load(Ordering::SeqCst), old_role);
    assert_eq!(
        session.clock_sequence.load(Ordering::SeqCst),
        actor.sequence - 2
    );
    assert_eq!(session.activity_epoch.load(Ordering::SeqCst), 1);
    assert_eq!(session.inventory_epoch.load(Ordering::SeqCst), 1);
    assert!(actor.latest_assets.is_some());
    assert!(actor.latest_role.is_some());
    let wallet = actor.wallet.snapshot();
    assert_eq!(wallet.values().unwrap().gold().value(), 450);
    assert_eq!(wallet.values().unwrap().red_gold().value(), 20);
    assert!(actor.native_clock.is_some());
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}
