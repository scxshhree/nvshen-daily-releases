use super::*;
use crate::assets::{
    diamond_history::{DiamondHistoryError, DiamondProof},
    SessionNonce,
};
use tokio::net::TcpListener;

const WAIT: Duration = Duration::from_secs(8);

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}

fn full(gold: u32, red_gold: u32) -> Vec<u8> {
    frame(
        10302,
        json!({"lev":80, "coin":50000, "activity":120, "gold":gold, "red_gold":red_gold}),
    )
}

fn update(rows: Value) -> Vec<u8> {
    frame(10305, json!({"assets":rows}))
}

fn ack() -> Vec<u8> {
    frame(1199, json!({"time":1793621877_u32}))
}

fn remember(actor: &mut Actor, mut bytes: Vec<u8>) -> u64 {
    while let Some(packet) =
        take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence).unwrap()
    {
        actor.remember(packet).unwrap();
    }
    assert!(bytes.is_empty());
    actor.sequence
}

async fn preamble(peer: &mut TcpStream) {
    let mut bytes = vec![0; PREAMBLE.len()];
    tokio::time::timeout(WAIT, peer.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bytes, PREAMBLE);
}

async fn refresh_request(peer: &mut TcpStream) {
    let mut bytes = [0; 6];
    tokio::time::timeout(WAIT, peer.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bytes, [0, 0, 0, 2, 40, 60], "one unsigned10300 only");
}

async fn eof(peer: &mut TcpStream) {
    let mut byte = [0];
    assert_eq!(
        tokio::time::timeout(WAIT, peer.read(&mut byte))
            .await
            .unwrap()
            .unwrap(),
        0,
        "no second query, signature or mutation"
    );
}

async fn pair(nonce: Option<SessionNonce>) -> (Session, Actor, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (mut peer, _) = listener.accept().await.unwrap();
    stream.set_nodelay(true).unwrap();
    peer.set_nodelay(true).unwrap();
    let (messages, receiver) = mpsc::channel(16);
    let (status, connected) = watch::channel(true);
    let stop = CancellationToken::new();
    let activity_epoch = Arc::new(AtomicU64::new(0));
    let inventory_epoch = Arc::new(AtomicU64::new(0));
    let clock_sequence = Arc::new(AtomicU64::new(0));
    let role_sequence = Arc::new(AtomicU64::new(0));
    let session_nonce = nonce.unwrap_or_else(SessionNonce::generate);
    let diagnostic = Arc::new(CloseState::new());
    let session = Session {
        messages,
        stop: stop.clone(),
        connected,
        activity_epoch: activity_epoch.clone(),
        inventory_epoch: inventory_epoch.clone(),
        clock_sequence: clock_sequence.clone(),
        role_sequence: role_sequence.clone(),
        session_nonce,
        diagnostic: diagnostic.clone(),
    };
    let stonedun_reads = stonedun_native_read::ReadState::new(session_nonce, diagnostic.clone());
    let recruit_reads = recruit_native_read::ReadState::new(
        session_nonce, diagnostic.clone(), stonedun_reads.input_counter(),
    );
    let mut actor = Actor {
        stream,
        synthetic_packets: std::collections::VecDeque::new(),
        codec: Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
        receiver,
        stop,
        status,
        buffer: vec![],
        cache: VecDeque::new(),
        cache_bytes: 0,
        sequence: 0,
        index: 0,
        time_diff: 0,
        last_io: Instant::now(),
        activity_epoch,
        inventory_epoch,
        clock_sequence,
        role_sequence,
        latest_assets: None,
        latest_role: None,
        latest_role_received_at: None,
        boss_wallet_push: crate::bossrealm::push::Tracker::new(session_nonce),
        wallet: crate::assets::WalletTracker::new(session_nonce),
        coins: crate::assets::CoinTracker::new(session_nonce),
        diamonds: crate::assets::diamond_history::DiamondTracker::new(session_nonce),
        diamond_full: None,
        donation: crate::donation::native::DonationTracker::new(session_nonce),
        tower: crate::tower::native::TowerTracker::new(session_nonce),
        dispatch_bags: dispatch_bag_native::OrdinaryBagState::new(session_nonce),
        dispatch_reads: dispatch_actor_read::DispatchReadState::new(session_nonce),
        stonedun_battle: stonedun_collector::CollectorSlot::default(),
        stonedun_reads,
        recruit_reads,
        recruit_action: None,
        recruit_cleanup: None,
        helper: None,
        blackshop: None,guildsecret:None,labyrinth:None,interstellar:None,
        crossarena:None,
        crossladder:None,
        elitematch:None,
        trial_training:None,arena_team:None,stargod_draw:None,shop_purchase:None,home_progression:None,guild_modes:None,
        practise_primus:None,additional_play:None,actchain_scope:None,complete_four_scope:None,gemrealm:None,
        arena235: None,
        guildboss: None,
        usegift: None,
        element: None,
        pyramid: None,
        heaven: None,
        endless2: None,
        guildbox: None,
        bossrealm: None,
        story_sweep: None,
        stargod_send: None,
        formation_send: None,
        holy_refine_send: None,
        festivalclaim_send:None,ordinary_free_send:None,
        festivalclaim_stage:None,
        pass_read: battlepass_observation::PassReadState::new(session_nonce),
        pass_receipts: battlepass_observation::receipts::ReceiptState::new(),
        equipment: equipment_actor_observation::EquipmentActorState::new(session_nonce),
        heartbeat_interval: Duration::from_secs(60),
        server_clock: None,
        native_clock: None,
        session_nonce,
        diagnostic,
        trace: Trace::new(),
    };
    actor.stream.write_all(PREAMBLE).await.unwrap();
    preamble(&mut peer).await;
    (session, actor, peer)
}

async fn finish(session: Session, mut actor: Actor, mut peer: TcpStream) {
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(WAIT, session.close()).await.unwrap();
}

async fn queue(
    session: &Session,
    query: CoinQuery,
    cancel: CancellationToken,
) -> oneshot::Receiver<Result<crate::assets::diamond_history::DiamondSnapshot, Error>> {
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::DiamondObservation {
            query,
            cancel,
            reply,
        })
        .await
        .unwrap();
    receive
}

#[tokio::test]
async fn diamond_public_connect_refreshes_one_native_full_and_snapshot_never_writes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let cancel = CancellationToken::new();
    let (session, accepted) = tokio::join!(
        Session::connect(address, codec, &cancel),
        tokio::time::timeout(WAIT, listener.accept()),
    );
    let session = session.unwrap();
    let (mut peer, _) = accepted.unwrap().unwrap();
    let server = tokio::spawn(async move {
        preamble(&mut peer).await;
        refresh_request(&mut peer).await;
        peer.write_all(&full(100, 0)).await.unwrap();
        eof(&mut peer).await;
    });
    let before = session.refresh_diamonds(&cancel).await.unwrap();
    let after = session.diamond_snapshot(&cancel).await.unwrap();
    assert_eq!(before, after);
    assert_eq!(after.session_nonce(), session.scope_nonce());
    assert_eq!(after.cursor(), 1);
    assert_eq!(after.values().unwrap().full_baseline().sequence(), 1);
    assert_eq!(after.values().unwrap().gold().value(), 100);
    assert_eq!(after.values().unwrap().red_gold().value(), 0);
    assert_eq!(after.history().len(), 1);
    assert!(after.history_since(&before).unwrap().is_empty());
    session.close().await;
    server.await.unwrap();
    let close = session.close_diagnostic().unwrap();
    assert_eq!(close.writes_started, 1);
    assert_eq!(close.foreground_clocks_started, 0);
    assert_eq!(close.heartbeat_clocks_started, 0);
}

#[tokio::test]
async fn diamond_public_refresh_retains_tcp_updates_before_the_new_full_in_one_actor_turn() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let cancel = CancellationToken::new();
    let (session, accepted) = tokio::join!(
        Session::connect(address, codec, &cancel),
        tokio::time::timeout(WAIT, listener.accept()),
    );
    let session = session.unwrap();
    let (mut peer, _) = accepted.unwrap().unwrap();
    let server = tokio::spawn(async move {
        preamble(&mut peer).await;
        refresh_request(&mut peer).await;
        peer.write_all(&full(100, 0)).await.unwrap();
        refresh_request(&mut peer).await;
        let mut bytes = ack();
        bytes.extend(update(json!([{"label":3, "val":80}])));
        bytes.extend(update(json!([{"label":15, "val":999}])));
        bytes.extend(full(80, 0));
        peer.write_all(&bytes).await.unwrap();
        eof(&mut peer).await;
    });
    let before = session.refresh_diamonds(&cancel).await.unwrap();
    let after = session.refresh_diamonds(&cancel).await.unwrap();
    assert_eq!(before.cursor(), 1);
    assert_eq!(after.cursor(), 5);
    assert_eq!(after.values().unwrap().full_baseline().sequence(), 5);
    assert_eq!(after.history_since(&before).unwrap().len(), 3);
    let observed = DiamondProof::first_tower_buy(&before, 2, &after).unwrap();
    assert_eq!(observed.changes().gold_decrease(), 20);
    assert_eq!(observed.changes().gold_increase(), 0);
    assert_eq!(observed.before().gold(), 100);
    assert_eq!(observed.after().gold(), 80);
    assert_eq!(session.diamond_snapshot(&cancel).await.unwrap(), after);
    session.close().await;
    server.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 2);
}

#[tokio::test]
async fn diamond_snapshot_never_bootstraps_from_the_untyped_latest_assets_cache() {
    let (session, mut actor, peer) = pair(None).await;
    actor.latest_assets = Some(crate::assets::Snapshot::full(
        999,
        Some(json!({"lev":80, "coin":50000, "activity":120, "gold":100, "red_gold":0})),
    ));
    assert_eq!(
        actor
            .observe_diamonds(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged)
    );
    assert_eq!(actor.sequence, 0);
    assert_eq!(actor.index, 0);
    assert!(actor.diamonds.snapshot().values().is_none());
    assert!(actor.diamond_full.is_none());
    assert!(session.close_diagnostic().is_none());
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn diamond_actor_tracks_real_absolute_updates_nonwallet_frames_and_original_full() {
    let (session, mut actor, mut peer) = pair(None).await;
    remember(&mut actor, full(100, 0));
    let before = actor
        .capture_diamond_observation(&CancellationToken::new())
        .unwrap();
    let ack_cursor = remember(&mut actor, ack());
    remember(&mut actor, update(json!([{"label":3, "val":80}])));
    remember(
        &mut actor,
        update(json!([{"label":15, "val":999}, {"label":255, "val":999}])),
    );
    remember(&mut actor, full(80, 0));
    let native_point = actor.coins.snapshot().values().unwrap().full_baseline();
    assert_eq!(
        actor.wallet.snapshot().values().unwrap().full_baseline(),
        native_point
    );
    let task = tokio::spawn(actor.run());
    let after = session
        .diamond_snapshot(&CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after.cursor(), 5);
    assert_eq!(after.values().unwrap().full_baseline(), native_point);
    assert_eq!(after.values().unwrap().gold().value(), 80);
    assert_eq!(after.values().unwrap().red_gold().value(), 0);
    assert_eq!(after.history_since(&before).unwrap().len(), 3);
    let proof = DiamondProof::first_tower_buy(&before, ack_cursor, &after).unwrap();
    assert_eq!(proof.changes().gold_decrease(), 20);
    assert_eq!(proof.changes().gold_increase(), 0);
    assert_eq!(proof.changes().red_gold_decrease(), 0);
    assert_eq!(proof.changes().red_gold_increase(), 0);
    assert_eq!(before.values().unwrap().gold().value(), 100);
    session.close().await;
    eof(&mut peer).await;
    task.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
}

#[tokio::test]
async fn diamond_actor_refuses_gross_hundred_debit_and_eighty_income_even_with_net_twenty() {
    let (session, mut actor, mut peer) = pair(None).await;
    remember(&mut actor, full(200, 0));
    let before = actor
        .capture_diamond_observation(&CancellationToken::new())
        .unwrap();
    let cancel = CancellationToken::new();
    let (observed, ()) = tokio::join!(actor.observe_diamonds(CoinQuery::Refresh, &cancel), async {
        refresh_request(&mut peer).await;
        let mut bytes = ack();
        bytes.extend(update(json!([{"label":3, "val":100}])));
        bytes.extend(update(json!([{"label":3, "val":180}])));
        bytes.extend(full(180, 0));
        peer.write_all(&bytes).await.unwrap();
    },);
    let after = observed.unwrap();
    assert_eq!(after.values().unwrap().gold().value(), 180);
    assert_eq!(after.history_since(&before).unwrap().len(), 3);
    assert_eq!(
        DiamondProof::first_tower_buy(&before, 2, &after),
        Err(DiamondHistoryError::Amounts)
    );
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn diamond_actor_invalid_then_full_healed_history_remains_unusable_for_old_proofs() {
    for bad in [
        codec::frame(10305, &[0]).unwrap(),
        update(json!([{"label":255, "val":1}, {"label":255, "val":2}])),
        {
            let mut bytes = full(80, 0);
            let length = u32::from_be_bytes(bytes[..4].try_into().unwrap());
            bytes[..4].copy_from_slice(&(length + 1).to_be_bytes());
            bytes.push(9);
            bytes
        },
    ] {
        let (session, mut actor, peer) = pair(None).await;
        remember(&mut actor, full(100, 0));
        let before = actor
            .capture_diamond_observation(&CancellationToken::new())
            .unwrap();
        let ack_cursor = remember(&mut actor, ack());
        let bad_command = u16::from_be_bytes(bad[4..6].try_into().unwrap());
        remember(&mut actor, bad);
        assert_eq!(
            actor
                .capture_diamond_observation(&CancellationToken::new())
                .unwrap_err(),
            Cause::ScopeChanged
        );
        for _ in 0..130 {
            remember(&mut actor, frame(12741, json!({"msg":"ordinary"})));
        }
        assert!(!actor
            .cache
            .iter()
            .any(|packet| { packet.command == bad_command && packet.sequence == 3 }));
        assert!(actor.diamonds.snapshot().last_invalidation().is_some());
        remember(&mut actor, full(80, 0));
        let after = actor
            .observe_diamonds(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(after.history().len(), 3);
        assert_eq!(after.history_since(&before).unwrap().len(), 2);
        assert_eq!(
            DiamondProof::first_tower_buy(&before, ack_cursor, &after),
            Err(DiamondHistoryError::Invalidated)
        );
        assert!(after.last_invalidation().is_some());
        assert!(session.close_diagnostic().is_none());
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn diamond_actor_history_eviction_refuses_stale_capture_until_a_real_new_full() {
    let (session, mut actor, mut peer) = pair(None).await;
    remember(&mut actor, full(100, 0));
    let before = actor
        .capture_diamond_observation(&CancellationToken::new())
        .unwrap();
    for value in 0..129 {
        remember(&mut actor, update(json!([{"label":1, "val":value}])));
    }
    assert_eq!(actor.diamonds.snapshot().history().len(), 128);
    assert_eq!(
        actor
            .capture_diamond_observation(&CancellationToken::new())
            .unwrap_err(),
        Cause::ScopeChanged
    );
    let task = tokio::spawn(actor.run());
    assert_eq!(
        session
            .diamond_snapshot(&CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged)
    );
    assert!(session.is_connected());
    let server = tokio::spawn(async move {
        refresh_request(&mut peer).await;
        peer.write_all(&full(100, 0)).await.unwrap();
        eof(&mut peer).await;
    });
    let after = session
        .refresh_diamonds(&CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after.cursor(), 131);
    assert_eq!(after.values().unwrap().full_baseline().sequence(), 131);
    assert_eq!(
        after.history_since(&before),
        Err(DiamondHistoryError::History)
    );
    session.close().await;
    task.await.unwrap();
    server.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 1);
}

#[tokio::test]
async fn diamond_actor_pre_cancel_and_queued_cancel_never_send_a_second_refresh() {
    let (session, mut actor, mut peer) = pair(None).await;
    remember(&mut actor, full(100, 0));
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        session.diamond_snapshot(&cancel).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert_eq!(
        session.refresh_diamonds(&cancel).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    let first = queue(&session, CoinQuery::Refresh, CancellationToken::new()).await;
    let queued_cancel = CancellationToken::new();
    let snapshot = queue(&session, CoinQuery::Snapshot, queued_cancel.clone()).await;
    let refresh = queue(&session, CoinQuery::Refresh, queued_cancel.clone()).await;
    let server = tokio::spawn(async move {
        refresh_request(&mut peer).await;
        queued_cancel.cancel();
        peer.write_all(&full(100, 0)).await.unwrap();
        eof(&mut peer).await;
    });
    let task = tokio::spawn(actor.run());
    assert!(first.await.unwrap().is_ok());
    assert_eq!(
        snapshot.await.unwrap().unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert_eq!(
        refresh.await.unwrap().unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert!(session.is_connected());
    assert!(session.close_diagnostic().is_none());
    session.close().await;
    task.await.unwrap();
    server.await.unwrap();
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 1);
}

#[tokio::test]
async fn diamond_session_rechecks_cancel_after_actor_capture_before_returning() {
    for query in [CoinQuery::Snapshot, CoinQuery::Refresh] {
        let (session, mut actor, mut peer) = pair(None).await;
        remember(&mut actor, full(100, 0));
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let caller = async {
            match query {
                CoinQuery::Snapshot => session.diamond_snapshot(&cancel).await,
                CoinQuery::Refresh => session.refresh_diamonds(&cancel).await,
            }
        };
        let turn = async {
            let Message::DiamondObservation {
                query,
                cancel,
                reply,
            } = actor.receiver.recv().await.unwrap()
            else {
                panic!("expected typed diamond observation");
            };
            let result = actor.observe_diamonds(query, &cancel).await;
            assert!(result.is_ok());
            remote.cancel();
            reply.send(result).unwrap();
        };
        let server = async {
            if matches!(query, CoinQuery::Refresh) {
                refresh_request(&mut peer).await;
                peer.write_all(&full(100, 0)).await.unwrap();
            }
        };
        let (result, (), ()) = tokio::join!(caller, turn, server);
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
async fn diamond_two_actual_actors_refuse_foreign_session_and_same_nonce_origin_splices() {
    for shared in [false, true] {
        let nonce = SessionNonce::generate();
        let (first, mut actor, peer) = pair(Some(nonce)).await;
        let (second, mut other, other_peer) = pair(if shared { Some(nonce) } else { None }).await;
        remember(&mut actor, full(100, 0));
        remember(&mut other, full(100, 0));
        let before = actor
            .capture_diamond_observation(&CancellationToken::new())
            .unwrap();
        let ack_cursor = remember(&mut other, ack());
        remember(&mut other, full(80, 0));
        let after = other
            .capture_diamond_observation(&CancellationToken::new())
            .unwrap();
        assert_eq!(before.session_nonce() == after.session_nonce(), shared);
        assert_eq!(
            after.history_since(&before),
            Err(DiamondHistoryError::Foreign)
        );
        assert_eq!(
            DiamondProof::first_tower_buy(&before, ack_cursor, &after),
            Err(DiamondHistoryError::Foreign)
        );
        finish(first, actor, peer).await;
        finish(second, other, other_peer).await;
    }
}

#[tokio::test]
async fn diamond_session_refuses_a_foreign_actual_actor_snapshot_in_its_reply() {
    let (session, mut actor, peer) = pair(None).await;
    let (foreign, mut other, other_peer) = pair(None).await;
    remember(&mut actor, full(100, 0));
    remember(&mut other, full(100, 0));
    let foreign_snapshot = other
        .capture_diamond_observation(&CancellationToken::new())
        .unwrap();
    let cancel = CancellationToken::new();
    let caller = session.diamond_snapshot(&cancel);
    let turn = async {
        let Message::DiamondObservation { reply, .. } = actor.receiver.recv().await.unwrap() else {
            panic!("expected diamond observation reply");
        };
        reply.send(Ok(foreign_snapshot)).unwrap();
    };
    let (result, ()) = tokio::join!(caller, turn);
    assert_eq!(result.unwrap_err(), Error::before(Cause::InvalidPacket));
    finish(session, actor, peer).await;
    finish(foreign, other, other_peer).await;
}

#[tokio::test]
async fn diamond_actor_ready_disconnect_fails_queued_observers_without_a_query() {
    let (session, mut actor, mut peer) = pair(None).await;
    remember(&mut actor, full(100, 0));
    peer.shutdown().await.unwrap();
    actor.stream.readable().await.unwrap();
    let snapshot = queue(&session, CoinQuery::Snapshot, CancellationToken::new()).await;
    let refresh = queue(&session, CoinQuery::Refresh, CancellationToken::new()).await;
    let task = tokio::spawn(actor.run());
    assert_eq!(
        snapshot.await.unwrap().unwrap_err(),
        Error::before(Cause::Disconnected)
    );
    assert_eq!(
        refresh.await.unwrap().unwrap_err(),
        Error::before(Cause::Disconnected)
    );
    task.await.unwrap();
    eof(&mut peer).await;
    let original = session.close_diagnostic().unwrap();
    assert_eq!(original.reason, CloseReason::PeerEof);
    assert_eq!(original.outcome, Some("notSent"));
    assert_eq!(original.writes_started, 0);
    assert_eq!(
        session
            .diamond_snapshot(&CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::Disconnected)
    );
    session.close().await;
    assert_eq!(session.close_diagnostic(), Some(original));
}

#[tokio::test]
async fn diamond_actor_initial_full_read_failure_never_retries_or_runs_a_queued_refresh() {
    for fault in ["eof", "malformed", "tail", "cancel", "timeout"] {
        let (session, mut actor, mut peer) = pair(None).await;
        remember(&mut actor, full(100, 0));
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let first = queue(&session, CoinQuery::Refresh, cancel).await;
        let follower = queue(&session, CoinQuery::Refresh, CancellationToken::new()).await;
        let server = tokio::spawn(async move {
            refresh_request(&mut peer).await;
            match fault {
                "eof" => peer.shutdown().await.unwrap(),
                "malformed" => {
                    peer.write_all(&codec::frame(10302, &[0]).unwrap())
                        .await
                        .unwrap();
                }
                "tail" => {
                    let mut bytes = full(80, 0);
                    let length = u32::from_be_bytes(bytes[..4].try_into().unwrap());
                    bytes[..4].copy_from_slice(&(length + 1).to_be_bytes());
                    bytes.push(9);
                    peer.write_all(&bytes).await.unwrap();
                }
                "cancel" => remote.cancel(),
                "timeout" => {}
                _ => unreachable!(),
            }
            eof(&mut peer).await;
        });
        let task = tokio::spawn(actor.run());
        let error = first.await.unwrap().unwrap_err();
        assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
        assert_eq!(
            error.cause,
            match fault {
                "eof" => Cause::Disconnected,
                "cancel" => Cause::Cancelled,
                "timeout" => Cause::Timeout,
                _ => Cause::InvalidPacket,
            },
            "{fault}"
        );
        assert_eq!(
            follower.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected),
            "{fault}"
        );
        task.await.unwrap();
        server.await.unwrap();
        let original = session.close_diagnostic().unwrap();
        assert_eq!(original.command, Some(10300));
        assert_eq!(original.expected, Some(10302));
        assert_eq!(original.outcome, Some("unconfirmedRead"));
        assert_eq!(original.writes_started, 1);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(original));
    }
}

#[tokio::test]
async fn diamond_actor_partial_ready_input_cannot_publish_a_stale_snapshot_or_start_refresh() {
    for query in [CoinQuery::Snapshot, CoinQuery::Refresh] {
        let (session, mut actor, peer) = pair(None).await;
        remember(&mut actor, full(100, 0));
        let bytes = update(json!([{"label":3, "val":80}]));
        actor.buffer.extend_from_slice(&bytes[..3]);
        assert_eq!(
            actor
                .observe_diamonds(query, &CancellationToken::new())
                .await
                .unwrap_err(),
            Error::before(Cause::ScopeChanged)
        );
        assert_eq!(actor.sequence, 1);
        assert_eq!(actor.index, 0);
        assert!(session.close_diagnostic().is_none());
        actor.buffer.extend_from_slice(&bytes[3..]);
        let snapshot = actor
            .observe_diamonds(CoinQuery::Snapshot, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(snapshot.cursor(), 2);
        assert_eq!(snapshot.values().unwrap().gold().value(), 80);
        assert_eq!(snapshot.values().unwrap().full_baseline().sequence(), 1);
        assert!(snapshot.last_invalidation().is_none());
        finish(session, actor, peer).await;
    }
}
