use super::*;
use crate::assets::{diamond_history::DiamondHistoryError, SessionNonce};
use tokio::net::TcpListener;

const WAIT: Duration = Duration::from_secs(8);
const NOW: i64 = 1_793_621_877;

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}

fn role() -> crate::login::gateway::Role {
    crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn full(gold: u32) -> Vec<u8> {
    frame(
        10302,
        json!({"lev":80,"coin":50000,"gold":gold,"red_gold":0}),
    )
}

fn update(gold: u32) -> Vec<u8> {
    frame(10305, json!({"assets":[{"label":3,"val":gold}]}))
}

fn quota() -> Vec<u8> {
    frame(
        11320,
        json!({
            "result":1,"msg":"","max_tower":77,"count":2,"buy_count":0,
            "award_list":[{"id":1,"status":0}]
        }),
    )
}

fn ordered_facts(gold: u32) -> Vec<u8> {
    let mut bytes = frame(
        10301,
        json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
    );
    bytes.extend(quota());
    bytes.extend(frame(
        10400,
        json!({"quest_list":[{
            "id":90012,"finish":0,"accept_time":1_793_600_000_u32,
            "progress":[{
                "id":1,"finish":0,"target":0,"target_val":3,"value":0,"ext_data":[]
            }]
        }]}),
    ));
    bytes.extend(frame(20030, json!({"is_in_combat":0})));
    bytes.extend(full(gold));
    bytes.extend(frame(1199, json!({"time":NOW})));
    bytes
}

async fn ready(actor: &mut Actor, peer: &mut TcpStream, bytes: &[u8]) {
    peer.write_all(bytes).await.unwrap();
    tokio::time::timeout(WAIT, actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    actor.drain_scope_input().unwrap();
}

async fn eof(peer: &mut TcpStream) {
    let mut byte = [0];
    assert_eq!(
        tokio::time::timeout(WAIT, peer.read(&mut byte))
            .await
            .unwrap()
            .unwrap(),
        0,
        "no extra query, signature or mutation",
    );
}

async fn refresh_request(peer: &mut TcpStream) {
    let mut bytes = [0; 6];
    tokio::time::timeout(WAIT, peer.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bytes, [0, 0, 0, 2, 40, 60], "one unsigned10300 only");
}

async fn seeded() -> (Session, Actor, TcpStream) {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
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
    query: TowerQuery,
    cancel: CancellationToken,
) -> oneshot::Receiver<Result<TowerObservation, Error>> {
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::TowerObservation {
            query,
            cancel,
            reply,
        })
        .await
        .unwrap();
    receive
}

fn inspect(
    observation: &TowerObservation,
    codec: &Codec,
) -> crate::tower::native::OriginalInspection {
    observation
        .inspection(codec, &role(), crate::spending::server_day(NOW).unwrap())
        .unwrap()
}

#[tokio::test]
async fn tower_actor_public_connect_observation_and_new_full_are_one_sealed_pair() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let cancel = CancellationToken::new();
    let (session, accepted) = tokio::join!(
        Session::connect(address, codec.clone(), &cancel),
        tokio::time::timeout(WAIT, listener.accept()),
    );
    let session = session.unwrap();
    let (mut peer, _) = accepted.unwrap().unwrap();
    let server = tokio::spawn(async move {
        let mut preamble = vec![0; PREAMBLE.len()];
        peer.read_exact(&mut preamble).await.unwrap();
        assert_eq!(preamble, PREAMBLE);
        refresh_request(&mut peer).await;
        peer.write_all(&full(100)).await.unwrap();
        eof(&mut peer).await;
    });
    let empty = session.observe_tower(&cancel).await.unwrap();
    assert_eq!(empty.cursor(), 0);
    assert!(empty.wallet().values().is_none());
    assert!(empty
        .inspection(&codec, &role(), crate::spending::server_day(NOW).unwrap())
        .is_err());
    let refreshed = session.refresh_tower_wallet(&cancel).await.unwrap();
    assert_eq!(refreshed.cursor(), 1);
    assert_eq!(refreshed.tower().cursor(), 1);
    assert_eq!(refreshed.diamonds().cursor(), 1);
    assert_eq!(refreshed.wallet().session_nonce(), session.scope_nonce());
    assert_eq!(refreshed.wallet().values(), refreshed.diamonds().values());
    assert_eq!(
        refreshed
            .wallet()
            .values()
            .unwrap()
            .full_baseline()
            .sequence(),
        1
    );
    assert_eq!(refreshed.wallet().values().unwrap().gold().value(), 100);
    assert!(empty.same_actor(&refreshed));
    assert_eq!(
        refreshed
            .tower()
            .history_since(empty.tower())
            .unwrap()
            .len(),
        1
    );
    let current = session.observe_tower(&cancel).await.unwrap();
    assert_eq!(current.cursor(), refreshed.cursor());
    assert_eq!(current.wallet(), refreshed.wallet());
    assert_eq!(current.diamonds(), refreshed.diamonds());
    assert!(current.same_actor(&refreshed));
    assert!(current
        .inspection(&codec, &role(), crate::spending::server_day(NOW).unwrap())
        .is_err());
    session.close().await;
    server.await.unwrap();
    let close = session.close_diagnostic().unwrap();
    assert_eq!(close.writes_started, 1);
    assert_eq!(close.foreground_clocks_started, 0);
    assert_eq!(close.heartbeat_clocks_started, 0);
}

#[tokio::test]
async fn tower_actor_seeded_ordered_inspection_tracks_every_packet_without_extra_requests() {
    let (session, mut actor, mut peer) = seeded().await;
    let cancel = CancellationToken::new();
    let before = actor
        .observe_tower_observation(TowerQuery::Current, &cancel)
        .await
        .unwrap();
    assert_eq!(before.cursor(), 2);
    assert!(before
        .inspection(
            &actor.codec,
            &role(),
            crate::spending::server_day(NOW).unwrap()
        )
        .is_err());
    ready(&mut actor, &mut peer, &ordered_facts(100)).await;
    let original = actor
        .observe_tower_observation(TowerQuery::Current, &cancel)
        .await
        .unwrap();
    let inspection = inspect(&original, &actor.codec);
    assert_eq!(original.cursor(), 8);
    assert_eq!(original.wallet().values(), original.diamonds().values());
    let point = original.wallet().values().unwrap().full_baseline();
    assert_eq!(point.sequence(), 7);
    assert_eq!(
        point,
        actor.coins.snapshot().values().unwrap().full_baseline()
    );
    let mut unrelated = frame(12741, json!({"msg":"tower-observation"}));
    unrelated.extend(frame(10305, json!({"assets":[{"label":1,"val":49999}]})));
    ready(&mut actor, &mut peer, &unrelated).await;
    let expected_cursor = actor.sequence;
    let task = tokio::spawn(actor.run());
    let current = session.observe_tower(&cancel).await.unwrap();
    assert_eq!(current.cursor(), expected_cursor);
    assert_eq!(current.cursor(), 10);
    assert_eq!(current.tower().cursor(), current.cursor());
    assert_eq!(current.diamonds().cursor(), current.cursor());
    assert_eq!(current.wallet().values().unwrap().full_baseline(), point);
    current
        .tower()
        .check_coherence(&Codec::new(crate::PROTOCOL).unwrap(), &inspection)
        .unwrap();
    assert_eq!(
        current
            .tower()
            .history_since(original.tower())
            .unwrap()
            .iter()
            .map(crate::tower::native::TowerEvent::sequence)
            .collect::<Vec<_>>(),
        vec![9, 10],
    );
    assert!(current.same_actor(&original));
    session.close().await;
    task.await.unwrap();
    eof(&mut peer).await;
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
}

#[tokio::test]
async fn tower_actor_incomplete_or_malformed_facts_heal_current_but_keep_invalid_history() {
    for fault in ["quota", "daily", "wallet_tail"] {
        let (session, mut actor, mut peer) = seeded().await;
        let cancel = CancellationToken::new();
        ready(&mut actor, &mut peer, &ordered_facts(100)).await;
        let before = actor
            .observe_tower_observation(TowerQuery::Current, &cancel)
            .await
            .unwrap();
        inspect(&before, &actor.codec);
        let broken = match fault {
            "quota" => codec::frame(11320, &[0]).unwrap(),
            "daily" => frame(10400, json!({"quest_list":[]})),
            _ => {
                let mut bytes = full(100);
                let length = u32::from_be_bytes(bytes[..4].try_into().unwrap());
                bytes[..4].copy_from_slice(&(length + 1).to_be_bytes());
                bytes.push(9);
                bytes
            }
        };
        ready(&mut actor, &mut peer, &broken).await;
        let broken = actor
            .observe_tower_observation(TowerQuery::Current, &cancel)
            .await
            .unwrap();
        assert!(
            broken
                .inspection(
                    &actor.codec,
                    &role(),
                    crate::spending::server_day(NOW).unwrap()
                )
                .is_err(),
            "{fault}"
        );
        assert!(broken.tower().last_invalidation().is_some(), "{fault}");
        ready(&mut actor, &mut peer, &ordered_facts(100)).await;
        let healed = actor
            .observe_tower_observation(TowerQuery::Current, &cancel)
            .await
            .unwrap();
        inspect(&healed, &actor.codec);
        assert!(
            healed
                .tower()
                .history_since(before.tower())
                .unwrap()
                .iter()
                .any(|event| event.invalidation().is_some()),
            "{fault}"
        );
        assert!(healed.same_actor(&before));
        assert!(session.close_diagnostic().is_none());
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn tower_actor_full_refresh_includes_ready_updates_and_requires_the_new_full() {
    let (session, mut actor, mut peer) = seeded().await;
    let cancel = CancellationToken::new();
    ready(&mut actor, &mut peer, &ordered_facts(100)).await;
    let before = actor
        .observe_tower_observation(TowerQuery::Current, &cancel)
        .await
        .unwrap();
    let (result, ()) = tokio::join!(
        actor.observe_tower_observation(TowerQuery::RefreshWallet, &cancel),
        async {
            refresh_request(&mut peer).await;
            let mut bytes = update(80);
            bytes.extend(full(80));
            bytes.extend(frame(1199, json!({"time":NOW})));
            peer.write_all(&bytes).await.unwrap();
        },
    );
    let after = result.unwrap();
    assert_eq!(after.cursor(), 11);
    assert_eq!(after.wallet().values(), after.diamonds().values());
    let full = after.wallet().values().unwrap().full_baseline();
    assert_eq!(full.sequence(), 10);
    assert!(full.sequence() > before.cursor());
    assert_eq!(after.wallet().values().unwrap().gold().value(), 80);
    assert_eq!(
        after.tower().history_since(before.tower()).unwrap().len(),
        3
    );
    assert!(after.same_actor(&before));
    inspect(&after, &actor.codec);
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn tower_actor_refresh_failure_never_uses_stale_full_or_retries() {
    for fault in ["eof", "delta_only", "malformed", "tail", "cancel"] {
        let (session, mut actor, mut peer) = seeded().await;
        ready(&mut actor, &mut peer, &ordered_facts(100)).await;
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let first = queue(&session, TowerQuery::RefreshWallet, cancel).await;
        let follower = queue(&session, TowerQuery::Current, CancellationToken::new()).await;
        let server = tokio::spawn(async move {
            refresh_request(&mut peer).await;
            match fault {
                "eof" => peer.shutdown().await.unwrap(),
                "delta_only" => {
                    peer.write_all(&update(80)).await.unwrap();
                    peer.shutdown().await.unwrap();
                }
                "malformed" => peer
                    .write_all(&codec::frame(10302, &[0]).unwrap())
                    .await
                    .unwrap(),
                "tail" => {
                    let mut bytes = full(80);
                    let length = u32::from_be_bytes(bytes[..4].try_into().unwrap());
                    bytes[..4].copy_from_slice(&(length + 1).to_be_bytes());
                    bytes.push(9);
                    peer.write_all(&bytes).await.unwrap();
                }
                "cancel" => remote.cancel(),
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
                "eof" | "delta_only" => Cause::Disconnected,
                "cancel" => Cause::Cancelled,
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
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.command, Some(10300));
        assert_eq!(diagnostic.expected, Some(10302));
        assert_eq!(diagnostic.outcome, Some("unconfirmedRead"));
        assert_eq!(diagnostic.writes_started, 1);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(diagnostic));
    }
}

#[tokio::test]
async fn tower_actor_cancel_before_queue_and_queued_cancel_send_no_followup() {
    let (session, mut actor, mut peer) = seeded().await;
    ready(&mut actor, &mut peer, &ordered_facts(100)).await;
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        session.observe_tower(&cancelled).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert_eq!(
        session.refresh_tower_wallet(&cancelled).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    let first = queue(
        &session,
        TowerQuery::RefreshWallet,
        CancellationToken::new(),
    )
    .await;
    let queued = CancellationToken::new();
    let current = queue(&session, TowerQuery::Current, queued.clone()).await;
    let refresh = queue(&session, TowerQuery::RefreshWallet, queued.clone()).await;
    let server = tokio::spawn(async move {
        refresh_request(&mut peer).await;
        queued.cancel();
        peer.write_all(&full(100)).await.unwrap();
        eof(&mut peer).await;
    });
    let task = tokio::spawn(actor.run());
    assert!(first.await.unwrap().is_ok());
    assert_eq!(
        current.await.unwrap().unwrap_err(),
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
async fn tower_actor_session_rechecks_cancellation_after_capture() {
    for query in [TowerQuery::Current, TowerQuery::RefreshWallet] {
        let (session, mut actor, mut peer) = seeded().await;
        ready(&mut actor, &mut peer, &ordered_facts(100)).await;
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let caller = async {
            match query {
                TowerQuery::Current => session.observe_tower(&cancel).await,
                TowerQuery::RefreshWallet => session.refresh_tower_wallet(&cancel).await,
            }
        };
        let turn = async {
            let Message::TowerObservation {
                query,
                cancel,
                reply,
            } = actor.receiver.recv().await.unwrap()
            else {
                panic!("expected closed Tower observation");
            };
            let result = actor.observe_tower_observation(query, &cancel).await;
            assert!(result.is_ok());
            remote.cancel();
            reply.send(result).unwrap();
        };
        let server = async {
            if matches!(query, TowerQuery::RefreshWallet) {
                refresh_request(&mut peer).await;
                peer.write_all(&full(100)).await.unwrap();
            }
        };
        let (result, (), ()) = tokio::join!(caller, turn, server);
        assert_eq!(result.unwrap_err(), query.reply_error(Cause::Cancelled));
        assert!(session.is_connected());
        assert!(session.close_diagnostic().is_none());
        finish(session, actor, peer).await;
    }
}

async fn equal_nonce_pair(nonce: SessionNonce) -> (Session, Actor, TcpStream) {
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
    let diagnostic = Arc::new(CloseState::new());
    let session = Session {
        messages,
        stop: stop.clone(),
        connected,
        activity_epoch: activity_epoch.clone(),
        inventory_epoch: inventory_epoch.clone(),
        clock_sequence: clock_sequence.clone(),
        role_sequence: role_sequence.clone(),
        session_nonce: nonce,
        diagnostic: diagnostic.clone(),
    };
    let stonedun_reads = stonedun_native_read::ReadState::new(nonce, diagnostic.clone());
    let recruit_reads = recruit_native_read::ReadState::new(
        nonce, diagnostic.clone(), stonedun_reads.input_counter(),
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
        boss_wallet_push: crate::bossrealm::push::Tracker::new(nonce),
        wallet: crate::assets::WalletTracker::new(nonce),
        coins: crate::assets::CoinTracker::new(nonce),
        diamonds: crate::assets::diamond_history::DiamondTracker::new(nonce),
        diamond_full: None,
        donation: crate::donation::native::DonationTracker::new(nonce),
        tower: crate::tower::native::TowerTracker::new(nonce),
        dispatch_bags: dispatch_bag_native::OrdinaryBagState::new(nonce),
        dispatch_reads: dispatch_actor_read::DispatchReadState::new(nonce),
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
        endless2: None,
        guildbox: None,
        element: None,
        pyramid: None,
        heaven: None,
        bossrealm: None,
        story_sweep: None,
        stargod_send: None,
        formation_send: None,
        holy_refine_send: None,
        festivalclaim_send:None,ordinary_free_send:None,
        festivalclaim_stage:None,
        pass_read: battlepass_observation::PassReadState::new(nonce),
        pass_receipts: battlepass_observation::receipts::ReceiptState::new(),
        equipment: equipment_actor_observation::EquipmentActorState::new(nonce),
        heartbeat_interval: Duration::from_secs(3600),
        server_clock: None,
        native_clock: None,
        session_nonce: nonce,
        diagnostic,
        trace: Trace::new(),
    };
    actor.stream.write_all(PREAMBLE).await.unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    peer.read_exact(&mut preamble).await.unwrap();
    assert_eq!(preamble, PREAMBLE);
    (session, actor, peer)
}

#[tokio::test]
async fn tower_actor_equal_nonce_foreign_pairing_cannot_replace_a_current_reply() {
    let nonce = SessionNonce::generate();
    let (session, mut actor, mut peer) = equal_nonce_pair(nonce).await;
    let (other_session, mut other, mut other_peer) = equal_nonce_pair(nonce).await;
    ready(&mut actor, &mut peer, &ordered_facts(100)).await;
    ready(&mut other, &mut other_peer, &ordered_facts(100)).await;
    let cancel = CancellationToken::new();
    let original = actor
        .observe_tower_observation(TowerQuery::Current, &cancel)
        .await
        .unwrap();
    let foreign = other
        .observe_tower_observation(TowerQuery::Current, &cancel)
        .await
        .unwrap();
    assert_eq!(original.cursor(), foreign.cursor());
    assert_eq!(
        original.tower().session_nonce(),
        foreign.tower().session_nonce()
    );
    assert_eq!(
        inspect(&original, &actor.codec).inspection().evidence(),
        inspect(&foreign, &other.codec).inspection().evidence(),
    );
    assert!(!original.same_actor(&foreign));
    assert!(foreign.coherent_for(nonce, foreign.cursor(), &other.diagnostic));
    assert!(!foreign.coherent_for(nonce, foreign.cursor(), &actor.diagnostic));
    assert!(matches!(
        foreign.tower().history_since(original.tower()),
        Err(crate::tower::native::NativeError::Foreign),
    ));
    assert_eq!(
        foreign.diamonds().history_since(original.diamonds()),
        Err(DiamondHistoryError::Foreign),
    );
    let caller = session.observe_tower(&cancel);
    let turn = async {
        let Message::TowerObservation {
            query: TowerQuery::Current,
            reply,
            ..
        } = actor.receiver.recv().await.unwrap()
        else {
            panic!("expected current Tower observation");
        };
        reply.send(Ok(foreign)).unwrap();
    };
    let (result, ()) = tokio::join!(caller, turn);
    assert_eq!(result.unwrap_err(), Error::before(Cause::InvalidPacket));
    assert!(session.is_connected());
    finish(session, actor, peer).await;
    finish(other_session, other, other_peer).await;
}

#[tokio::test]
async fn tower_actor_ready_close_preserves_diagnostic_and_rejects_queued_observers() {
    for fault in ["eof", "server_close"] {
        let (session, mut actor, mut peer) = seeded().await;
        ready(&mut actor, &mut peer, &ordered_facts(100)).await;
        if fault == "eof" {
            peer.shutdown().await.unwrap();
        } else {
            peer.write_all(&frame(10310, json!({"is_show":1,"msg":"tower-fixture"})))
                .await
                .unwrap();
        }
        actor.stream.readable().await.unwrap();
        let first = queue(&session, TowerQuery::Current, CancellationToken::new()).await;
        let second = queue(
            &session,
            TowerQuery::RefreshWallet,
            CancellationToken::new(),
        )
        .await;
        let task = tokio::spawn(actor.run());
        assert_eq!(
            first.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected),
            "{fault}"
        );
        assert_eq!(
            second.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected),
            "{fault}"
        );
        task.await.unwrap();
        eof(&mut peer).await;
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(
            diagnostic.reason,
            if fault == "eof" {
                CloseReason::PeerEof
            } else {
                CloseReason::ServerClosed
            }
        );
        assert_eq!(diagnostic.outcome, Some("notSent"));
        assert_eq!(diagnostic.writes_started, 0);
        assert_eq!(
            session
                .observe_tower(&CancellationToken::new())
                .await
                .unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(diagnostic));
    }
}

#[tokio::test]
async fn tower_actor_partial_ready_frame_refuses_capture_and_refresh() {
    for query in [TowerQuery::Current, TowerQuery::RefreshWallet] {
        let (session, mut actor, mut peer) = seeded().await;
        ready(&mut actor, &mut peer, &ordered_facts(100)).await;
        let bytes = quota();
        peer.write_all(&bytes[..3]).await.unwrap();
        actor.stream.readable().await.unwrap();
        assert_eq!(
            actor
                .observe_tower_observation(query, &CancellationToken::new())
                .await
                .unwrap_err(),
            Error::before(Cause::ScopeChanged),
        );
        assert_eq!(actor.sequence, 8);
        assert_eq!(actor.index, 0);
        assert!(session.close_diagnostic().is_none());
        let mut rest = bytes[3..].to_vec();
        rest.extend(ordered_facts(100));
        ready(&mut actor, &mut peer, &rest).await;
        let current = actor
            .observe_tower_observation(TowerQuery::Current, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(current.cursor(), 15);
        inspect(&current, &actor.codec);
        finish(session, actor, peer).await;
    }
}
