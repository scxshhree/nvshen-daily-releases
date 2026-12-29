    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    const SECRET: &str = "TRANSPORT_DIAGNOSTIC_SENSITIVE_SENTINEL";

    fn codec() -> Arc<Codec> {
        Arc::new(Codec::new(crate::PROTOCOL).unwrap())
    }

    async fn accept(listener: TcpListener) -> TcpStream {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        stream.read_exact(&mut preamble).await.unwrap();
        assert_eq!(preamble, PREAMBLE);
        stream
    }

    async fn wire(stream: &mut TcpStream) -> (u16, Vec<u8>) {
        let size = stream.read_u32().await.unwrap() as usize;
        let command = stream.read_u16().await.unwrap();
        let mut body = vec![0; size - 2];
        stream.read_exact(&mut body).await.unwrap();
        (command, body)
    }

    async fn signed(stream: &mut TcpStream, command: u16, index: u32) {
        let (prefix, body) = wire(stream).await;
        assert_eq!(prefix, 1197);
        assert_eq!(body.len(), 44);
        let len = u16::from_be_bytes(body[..2].try_into().unwrap()) as usize;
        assert_eq!(len, 32);
        assert_eq!(
            u32::from_be_bytes(body[2 + len..6 + len].try_into().unwrap()),
            index
        );
        assert_eq!(wire(stream).await.0, command);
    }

    fn response(command: u16, values: Value) -> Vec<u8> {
        let codec = codec();
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], &values, 0).unwrap(),
        )
        .unwrap()
    }

    fn spec(effect: Effect, timeout: Duration) -> RequestSpec {
        let command = if effect == Effect::ReadOnly {
            1199
        } else {
            10102
        };
        RequestSpec {
            command,
            expected: command,
            effect,
            timeout,
        }
    }

    fn values(effect: Effect) -> Value {
        if effect == Effect::ReadOnly {
            json!({})
        } else {
            json!({"rid":7,"srv_id":SECRET})
        }
    }

    async fn request(
        session: &Session,
        effect: Effect,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<Packet, Error> {
        session
            .request(&codec(), spec(effect, timeout), &values(effect), cancel)
            .await
    }

    async fn diagnostic(observer: &Observer) -> CloseDiagnostic {
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                if let Some(report) = observer.close_diagnostic() {
                    return report;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap()
    }

    async fn peer_closed(stream: &mut TcpStream) {
        let mut byte = [0];
        assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
    }

    fn assert_private(report: &CloseDiagnostic) {
        assert!(report.events.len() <= diagnostics::EVENT_LIMIT);
        let text = serde_json::to_string(report).unwrap();
        assert!(text.len() <= diagnostics::MAX_SERIALIZED_BYTES);
        assert!(!text.contains(SECRET));
        assert!(!text.contains("srv_id"));
        assert!(!text.contains("\"sign\":"));
    }

    fn close_notice() -> Vec<u8> {
        response(
            10310,
            json!({"is_show":1,"msg":format!("{SECRET}\u{9891}\u{7e41}")}),
        )
    }

    fn assert_server_closed(report: &CloseDiagnostic) {
        assert_eq!(report.reason, CloseReason::ServerClosed);
        assert_eq!(report.cause, "disconnected");
        assert!(report.wire_fault.is_none());
        let notice = report.first_server_close.as_ref().unwrap();
        assert_eq!(
            notice.classification,
            diagnostics::ServerCloseClass::FrequencyMentioned
        );
        assert!(notice.elapsed_millis <= report.elapsed_millis);
        assert_eq!(
            report
                .events
                .iter()
                .filter(|event| event.command == 10310)
                .count(),
            1
        );
        assert_private(report);
    }

    pub(super) async fn seeded_actor() -> (Session, Actor, TcpStream, RunScope, SendGuard) {
        seeded_actor274(7, 1793621877).await
    }

    pub(super) async fn seeded_actor274(
        rid: u32,
        now: u32,
    ) -> (Session, Actor, TcpStream, RunScope, SendGuard) {
        seeded_actor_role297(rid, "ns_300", now).await
    }

    pub(super) async fn seeded_actor_role297(
        rid: u32,
        server: &str,
        now: u32,
    ) -> (Session, Actor, TcpStream, RunScope, SendGuard) {
        seeded_actor_guild23(rid,server,now,0).await
    }

    pub(super) async fn seeded_actor_guild23(
        rid:u32, server:&str, now:u32, guild:u32,
    ) -> (Session, Actor, TcpStream, RunScope, SendGuard) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut stream = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        peer.set_nodelay(true).unwrap();
        stream.write_all(PREAMBLE).await.unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        peer.read_exact(&mut preamble).await.unwrap();
        assert_eq!(preamble, PREAMBLE);
        let (messages, receiver) = mpsc::channel(16);
        let (status, connected) = watch::channel(true);
        let stop = CancellationToken::new();
        let activity_epoch = Arc::new(AtomicU64::new(0));
        let inventory_epoch = Arc::new(AtomicU64::new(0));
        let clock_sequence = Arc::new(AtomicU64::new(0));
        let session_nonce = crate::assets::SessionNonce::generate();
        let diagnostic = Arc::new(CloseState::new());
        let session = Session {
            messages,
            stop: stop.clone(),
            connected,
            activity_epoch: activity_epoch.clone(),
            inventory_epoch: inventory_epoch.clone(),
            clock_sequence: clock_sequence.clone(),
            role_sequence: Arc::new(AtomicU64::new(0)),
            session_nonce,
            diagnostic: diagnostic.clone(),
        };
        let codec = codec();
        let stonedun_reads = stonedun_native_read::ReadState::new(session_nonce, diagnostic.clone());
        let recruit_reads = recruit_native_read::ReadState::new(
            session_nonce, diagnostic.clone(), stonedun_reads.input_counter(),
        );
        let mut actor = Actor {
            stream,
            synthetic_packets: std::collections::VecDeque::new(),
            codec: codec.clone(),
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
            role_sequence: session.role_sequence.clone(),
            latest_assets: None,
            latest_role: None,
            latest_role_received_at: None,
            boss_wallet_push: crate::bossrealm::push::Tracker::new(session_nonce),
            wallet: crate::assets::WalletTracker::new(session_nonce),
            coins: crate::assets::CoinTracker::new(session_nonce),
            diamonds: crate::assets::diamond_history::DiamondTracker::new(session_nonce),
            diamond_full: None,
            donation: crate::donation::native::DonationTracker::new(session_nonce),
            #[cfg(test)]
            equipment: equipment_actor_observation::EquipmentActorState::new(session_nonce),
            tower: crate::tower::native::TowerTracker::new(session_nonce),
            #[cfg(test)]
            dispatch_bags: dispatch_bag_native::OrdinaryBagState::new(session_nonce),
            #[cfg(test)]
            dispatch_reads: dispatch_actor_read::DispatchReadState::new(session_nonce),
            stonedun_battle: stonedun_collector::CollectorSlot::default(),
            stonedun_reads,
            recruit_reads,
            recruit_action: None,
            recruit_cleanup: None,
            pass_read: battlepass_observation::PassReadState::new(session_nonce),
            pass_receipts: battlepass_observation::receipts::ReceiptState::new(),
            heartbeat_interval: Duration::from_secs(10),
            arena235:None,
            guildboss:None,
            usegift:None,
            helper:None,
            heaven:None,
            endless2:None,
            guildbox:None,
            element:None,
            bossrealm:None,
            guildsecret:None,labyrinth:None,
            story_sweep:None,
            pyramid:None,
            blackshop:None,
            shop_purchase:None,
            guild_modes:None,
            home_progression:None,
            interstellar:None,
            crossarena:None,
            crossladder:None,
            elitematch:None,
            stargod_draw:None,
            trial_training:None,arena_team:None,
            practise_primus:None,additional_play:None,actchain_scope:None,complete_four_scope:None,gemrealm:None,
            stargod_send:None,
            holy_refine_send:None,
            formation_send:None,
            festivalclaim_send:None,ordinary_free_send:None,
            festivalclaim_stage:None,
            server_clock: None,
            native_clock: None,
            session_nonce,
            diagnostic,
            trace: Trace::new(),
        };
        let role = crate::login::gateway::Role {
            rid,
            server_id: server.into(),
            name: "Fixture".into(),
            level: 80,
        };
        let mut role_data: Value = codec.schema.recv["10301"]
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
            .collect();
        role_data["rid"] = json!(role.rid);
        role_data["srv_id"] = json!(role.server_id);
        role_data["name"] = json!(role.name);
        role_data["lev"] = json!(role.level);
        if guild != 0 { role_data["gid"]=json!(guild); role_data["gsrv_id"]=json!(server); }
        let mut native = response(10301, role_data);
        native.extend(response(1199, json!({"time":now})));
        while let Some(packet) =
            take_buffered_packet(&mut native, &codec, &mut actor.sequence).unwrap()
        {
            actor.remember(packet).unwrap();
        }
        assert!(native.is_empty());
        let scope = RunScope::new(&session, &role, i64::from(now)).unwrap();
        let guard = scope
            .check(
                &codec,
                session_nonce,
                actor.latest_role.as_ref(),
                actor.native_clock.as_ref(),
                0,
                &Constraints::role_day(),
            )
            .unwrap();
        (session, actor, peer, scope, guard)
    }

    #[tokio::test]
    async fn close_diag_10310_idle_stops_at_first_notice_without_waiting_for_eof_or_caching_text() {
        for invalid in [0, 1, 2] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                let mut notice = match invalid {
                    0 => close_notice(),
                    1 => codec::frame(10310, &[0]).unwrap(),
                    _ => {
                        let mut body = codec::encode_fields(
                            &codec().schema.recv["10310"],
                            &json!({"is_show":1,"msg":SECRET}),
                            0,
                        )
                        .unwrap();
                        body.push(9);
                        codec::frame(10310, &body).unwrap()
                    }
                };
                notice.extend(response(10310, json!({"is_show":1,"msg":"other"})));
                notice.extend(response(1199, json!({"time":1793621877u32})));
                stream.write_all(&notice).await.unwrap();
                tokio::time::timeout(Duration::from_secs(2), peer_closed(&mut stream))
                    .await
                    .unwrap();
            });
            let session = Session::connect(address, codec(), &CancellationToken::new())
                .await
                .unwrap();
            let observer = session.observer();
            let first = diagnostic(&observer).await;
            assert_eq!(first.phase, ClosePhase::IdleRead);
            assert_eq!(first.reason, CloseReason::ServerClosed);
            assert_eq!(first.outcome, None);
            assert!(first.wire_fault.is_none());
            assert_eq!(first.packets_received, 1);
            assert_eq!(first.writes_started, 0);
            assert_eq!(
                first.first_server_close.as_ref().unwrap().classification,
                if invalid == 0 {
                    diagnostics::ServerCloseClass::FrequencyMentioned
                } else {
                    diagnostics::ServerCloseClass::InvalidNotice
                }
            );
            session.close().await;
            session.disconnect();
            drop(session);
            assert_eq!(observer.close_diagnostic(), Some(first.clone()));
            assert_private(&first);
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_10310_active_read_and_mutation_keep_possible_wire_outcomes_before_reply() {
        for effect in [Effect::ReadOnly, Effect::Mutation] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let command = spec(effect, Duration::ZERO).command;
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                signed(&mut stream, command, 1).await;
                let mut frames = close_notice();
                frames.extend(response(
                    command,
                    if effect == Effect::ReadOnly {
                        json!({"time":1793621877u32})
                    } else {
                        json!({"code":1,"timestamp":1793621877u32})
                    },
                ));
                stream.write_all(&frames).await.unwrap();
                peer_closed(&mut stream).await;
            });
            let cancel = CancellationToken::new();
            let session = Session::connect(address, codec(), &cancel).await.unwrap();
            let error = request(&session, effect, Duration::from_secs(2), &cancel)
                .await
                .unwrap_err();
            assert_eq!(error, Error::after(Cause::Disconnected, effect));
            let first = session
                .close_diagnostic()
                .expect("notice published before active reply");
            assert_server_closed(&first);
            assert_eq!(first.phase, ClosePhase::Request);
            assert_eq!(first.command, Some(command));
            assert_eq!(
                first.outcome,
                Some(if effect == Effect::Mutation {
                    "unknownWrite"
                } else {
                    "unconfirmedRead"
                })
            );
            assert_eq!(first.writes_started, 2);
            assert_eq!(first.packets_received, 1);
            session.close().await;
            assert_eq!(session.close_diagnostic(), Some(first));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_10310_heartbeat_and_bag_keep_their_original_active_boundaries() {
        for mode in 0..3 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                signed(&mut stream, if mode == 0 { 1199 } else { 10500 }, 1).await;
                let mut frames = vec![];
                if mode == 2 {
                    frames.extend(response(
                        10500,
                        json!({"volume":999,"open_times":0,"item_list":[]}),
                    ));
                }
                frames.extend(close_notice());
                stream.write_all(&frames).await.unwrap();
                peer_closed(&mut stream).await;
            });
            let cancel = CancellationToken::new();
            let session = Session::connect_with_heartbeat(
                address,
                codec(),
                &cancel,
                if mode == 0 {
                    Duration::from_millis(20)
                } else {
                    Duration::from_secs(10)
                },
            )
            .await
            .unwrap();
            if mode != 0 {
                assert_eq!(
                    session.bag_page(10500, &cancel).await.unwrap_err(),
                    Error::after(Cause::Disconnected, Effect::ReadOnly)
                );
            }
            let first = diagnostic(&session.observer()).await;
            assert_server_closed(&first);
            assert_eq!(
                first.phase,
                if mode == 0 {
                    ClosePhase::Heartbeat
                } else {
                    ClosePhase::BagCollection
                }
            );
            assert_eq!(
                first.stage,
                if mode == 2 {
                    CloseStage::BagQuietWindow
                } else {
                    CloseStage::AwaitingReply
                }
            );
            assert_eq!(
                first.outcome,
                if mode == 0 {
                    None
                } else {
                    Some("unconfirmedRead")
                }
            );
            assert_eq!(first.heartbeat_clocks_started, u64::from(mode == 0));
            session.close().await;
            assert_eq!(session.close_diagnostic(), Some(first));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_10310_active_notice_drains_queued_mutation_as_not_sent_without_signature() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (ready, observed) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            signed(&mut stream, 1199, 1).await;
            ready.send(()).unwrap();
            released.await.unwrap();
            stream.write_all(&close_notice()).await.unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Arc::new(Session::connect(address, codec(), &cancel).await.unwrap());
        let running = {
            let session = session.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel).await
            })
        };
        observed.await.unwrap();
        let (reply, queued) = oneshot::channel();
        session
            .messages
            .send(Message::Request {
                command: 10102,
                expected: 10102,
                effect: Effect::Mutation,
                timeout: Duration::from_secs(2),
                body: codec().encode(10102, &values(Effect::Mutation)).unwrap(),
                after_sequence: None,
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        assert_eq!(
            running.await.unwrap().unwrap_err(),
            Error::after(Cause::Disconnected, Effect::ReadOnly)
        );
        assert_eq!(
            queued.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        let first = session.close_diagnostic().unwrap();
        assert_server_closed(&first);
        assert_eq!(first.command, Some(1199));
        assert_eq!(first.writes_started, 2);
        assert!(!first.events.iter().any(|event| event.command == 10102));
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_10310_buffered_notice_blocks_both_actual_actor_guard_sites_before_wire() {
        for prepared in [false, true] {
            let (session, mut actor, mut peer, scope, guard) = seeded_actor().await;
            actor.buffer.extend(close_notice());
            actor
                .buffer
                .extend(response(10310, json!({"is_show":1,"msg":"other"})));
            let cancel = CancellationToken::new();
            let (reply, receive) = oneshot::channel::<Result<(), Error>>();
            if prepared {
                let (guard_reply, guard_receive) = oneshot::channel();
                session
                    .messages
                    .send(Message::GuardedRequest {
                        spec: spec(Effect::Mutation, Duration::from_secs(2)),
                        body: codec().encode(10102, &values(Effect::Mutation)).unwrap(),
                        guard,
                        cancel: cancel.clone(),
                        reply: guard_reply,
                    })
                    .await
                    .unwrap();
                tokio::spawn(async move {
                    let _ = reply.send(guard_receive.await.unwrap().map(|_| ()));
                });
            } else {
                let (guard_reply, guard_receive) = oneshot::channel();
                session
                    .messages
                    .send(Message::PrepareGuard {
                        scope,
                        constraints: Constraints::role_day(),
                        cancel: cancel.clone(),
                        reply: guard_reply,
                    })
                    .await
                    .unwrap();
                tokio::spawn(async move {
                    let _ = reply.send(guard_receive.await.unwrap().map(|_| ()));
                });
            }
            let actor_task = tokio::spawn(actor.run());
            assert_eq!(
                receive.await.unwrap().unwrap_err(),
                Error::before(Cause::Disconnected)
            );
            let first = session.close_diagnostic().unwrap();
            assert_server_closed(&first);
            assert_eq!(
                first.phase,
                if prepared {
                    ClosePhase::GuardedRequest
                } else {
                    ClosePhase::GuardPreparation
                }
            );
            assert_eq!(first.stage, CloseStage::Draining);
            assert_eq!(first.outcome, Some("notSent"));
            assert_eq!(first.writes_started, 0);
            assert_eq!(first.command, if prepared { Some(10102) } else { None });
            session.close().await;
            tokio::time::timeout(Duration::from_secs(2), peer_closed(&mut peer))
                .await
                .unwrap();
            actor_task.await.unwrap();
            assert_eq!(session.close_diagnostic(), Some(first));
        }
    }

    #[tokio::test]
    async fn close_diag_10310_transmitted_guarded_mutation_remains_unknown_not_unsent() {
        let (session, actor, mut peer, _scope, guard) = seeded_actor().await;
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::GuardedRequest {
                spec: spec(Effect::Mutation, Duration::from_secs(2)),
                body: codec().encode(10102, &values(Effect::Mutation)).unwrap(),
                guard,
                cancel: CancellationToken::new(),
                reply,
            })
            .await
            .unwrap();
        let server = tokio::spawn(async move {
            signed(&mut peer, 10102, 1).await;
            peer.write_all(&close_notice()).await.unwrap();
            peer_closed(&mut peer).await;
        });
        let actor_task = tokio::spawn(actor.run());
        assert_eq!(
            receive.await.unwrap().unwrap_err(),
            Error::after(Cause::Disconnected, Effect::Mutation)
        );
        let first = session.close_diagnostic().unwrap();
        assert_server_closed(&first);
        assert_eq!(first.phase, ClosePhase::GuardedRequest);
        assert_eq!(first.stage, CloseStage::AwaitingReply);
        assert_eq!(first.outcome, Some("unknownWrite"));
        assert_eq!(first.writes_started, 2);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
        actor_task.await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_idle_and_partial_eof_survive_close_and_owner_drop() {
        let frame = response(1199, json!({"time":1793621877u32}));
        for prefix in [0, 1, 3, 4, 5, 8] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let bytes = frame[..prefix].to_vec();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                stream.write_all(&bytes).await.unwrap();
            });
            let session = Session::connect(address, codec(), &CancellationToken::new())
                .await
                .unwrap();
            let observer = session.observer();
            let first = diagnostic(&observer).await;
            assert_eq!(first.phase, ClosePhase::IdleRead);
            assert_eq!(first.reason, CloseReason::PeerEof);
            assert_eq!(first.command, None);
            assert_eq!(first.outcome, None);
            assert_eq!(first.buffered_bytes, prefix as u32);
            assert_eq!(
                first.wire_fault.as_ref().unwrap().buffered_bytes,
                prefix as u32
            );
            assert!(first.wire_fault.as_ref().unwrap().eof);
            session.close().await;
            session.disconnect();
            session.close().await;
            assert_eq!(session.close_diagnostic(), Some(first.clone()));
            drop(session);
            assert_eq!(observer.close_diagnostic(), Some(first.clone()));
            assert_private(&first);
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_active_eof_is_published_before_original_read_or_write_error() {
        for effect in [Effect::ReadOnly, Effect::Mutation] {
            for prefix in [0, 2, 8] {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let command = spec(effect, Duration::from_secs(2)).command;
                let server = tokio::spawn(async move {
                    let mut stream = accept(listener).await;
                    signed(&mut stream, command, 1).await;
                    let frame = response(
                        command,
                        if effect == Effect::ReadOnly {
                            json!({"time":1793621877u32})
                        } else {
                            json!({"code":1,"timestamp":1793621877u32})
                        },
                    );
                    stream.write_all(&frame[..prefix]).await.unwrap();
                });
                let cancel = CancellationToken::new();
                let session = Session::connect(address, codec(), &cancel).await.unwrap();
                let observer = session.observer();
                let error = request(&session, effect, Duration::from_secs(2), &cancel)
                    .await
                    .unwrap_err();
                assert_eq!(error, Error::after(Cause::Disconnected, effect));
                let first = observer
                    .close_diagnostic()
                    .expect("published before terminal reply");
                assert_eq!(first.phase, ClosePhase::Request);
                assert_eq!(first.stage, CloseStage::AwaitingReply);
                assert_eq!(first.reason, CloseReason::PeerEof);
                assert_eq!(first.command, Some(command));
                assert_eq!(first.expected, Some(command));
                assert_eq!(first.buffered_bytes, prefix as u32);
                assert_eq!(
                    first.wire_fault.as_ref().unwrap().buffered_bytes,
                    prefix as u32
                );
                assert_eq!(
                    first.outcome,
                    Some(if effect == Effect::ReadOnly {
                        "unconfirmedRead"
                    } else {
                        "unknownWrite"
                    })
                );
                session.close().await;
                assert_eq!(observer.close_diagnostic(), Some(first.clone()));
                assert_private(&first);
                server.await.unwrap();
            }
        }
    }

    #[test]
    fn close_diag_low_level_io_mapping_preserves_public_outcomes_without_error_text() {
        let error = std::io::Error::new(std::io::ErrorKind::ConnectionReset, SECRET);
        for operation in [WireOperation::Read, WireOperation::Write] {
            for effect in [Effect::ReadOnly, Effect::Mutation] {
                let low = Failure::io(operation, &error, 7);
                assert_eq!(low.cause, Cause::Disconnected);
                let terminal = TerminalFailure::after(low, effect);
                assert_eq!(terminal.error, Error::after(Cause::Disconnected, effect));
                assert_eq!(terminal.reason, CloseReason::IoError);
                assert_eq!(terminal.wire_fault.as_ref().unwrap().operation, operation);
                assert!(
                    !serde_json::to_string(terminal.wire_fault.as_ref().unwrap())
                        .unwrap()
                        .contains(SECRET)
                );
                let eof = TerminalFailure::after(Failure::eof(7), effect);
                assert_eq!(eof.error, terminal.error);
                assert_eq!(eof.reason, CloseReason::PeerEof);
                assert_eq!(eof.wire_fault.as_ref().unwrap().os_error, None);
            }
        }
    }

    #[tokio::test]
    async fn close_diag_framing_and_expected_decode_keep_distinct_low_level_metadata() {
        for bad_decode in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                signed(&mut stream, 1199, 1).await;
                let bytes = if bad_decode {
                    codec::frame(1199, &[0]).unwrap()
                } else {
                    1u32.to_be_bytes().to_vec()
                };
                stream.write_all(&bytes).await.unwrap();
                peer_closed(&mut stream).await;
            });
            let cancel = CancellationToken::new();
            let session = Session::connect(address, codec(), &cancel).await.unwrap();
            let error = request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
                .await
                .unwrap_err();
            assert_eq!(error, Error::after(Cause::InvalidPacket, Effect::ReadOnly));
            let report = session.close_diagnostic().unwrap();
            assert_eq!(report.reason, CloseReason::InvalidPacket);
            assert_eq!(
                report.wire_fault.as_ref().unwrap().kind,
                if bad_decode {
                    FaultKind::ExpectedDecode
                } else {
                    FaultKind::InvalidLength
                }
            );
            if bad_decode {
                assert!(report
                    .events
                    .iter()
                    .any(|event| event.command == 1199 && event.decoded == Some(false)));
            }
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_idle_decode_and_12741_notices_do_not_add_a_new_fatal_rule() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            stream
                .write_all(&codec::frame(1199, &[0]).unwrap())
                .await
                .unwrap();
            signed(&mut stream, 1199, 1).await;
            let mut frames = codec::frame(12741, &[0]).unwrap();
            frames.extend(response(12741, json!({"msg":SECRET})));
            frames.extend(response(1199, json!({"time":1793621877u32})));
            stream.write_all(&frames).await.unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec(), &cancel).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if session
                    .cached()
                    .await
                    .iter()
                    .any(|packet| packet.command == 1199 && packet.data.is_none())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(session.close_diagnostic().is_none());
        request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
            .await
            .unwrap();
        assert!(session.is_connected());
        assert!(session.close_diagnostic().is_none());
        session.close().await;
        let report = session.close_diagnostic().unwrap();
        assert_eq!(report.reason, CloseReason::ExplicitClose);
        assert!(report.first_server_close.is_none());
        assert!(report
            .events
            .iter()
            .any(|event| event.command == 12741 && event.decoded == Some(false)));
        assert_private(&report);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_timeout_and_active_cancel_preserve_possible_wire_outcomes() {
        for cancel_active in [false, true] {
            for effect in [Effect::ReadOnly, Effect::Mutation] {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let cancel = CancellationToken::new();
                let remote_cancel = cancel.clone();
                let command = spec(effect, Duration::ZERO).command;
                let server = tokio::spawn(async move {
                    let mut stream = accept(listener).await;
                    signed(&mut stream, command, 1).await;
                    if cancel_active {
                        remote_cancel.cancel();
                    }
                    peer_closed(&mut stream).await;
                });
                let session = Session::connect(address, codec(), &cancel).await.unwrap();
                let timeout = if cancel_active {
                    Duration::from_secs(2)
                } else {
                    Duration::from_millis(80)
                };
                let error = request(&session, effect, timeout, &cancel)
                    .await
                    .unwrap_err();
                assert_eq!(
                    error,
                    Error::after(
                        if cancel_active {
                            Cause::Cancelled
                        } else {
                            Cause::Timeout
                        },
                        effect
                    )
                );
                let first = session.close_diagnostic().unwrap();
                assert_eq!(
                    first.reason,
                    if cancel_active {
                        CloseReason::RequestCancelled
                    } else {
                        CloseReason::Timeout
                    }
                );
                assert_eq!(first.stage, CloseStage::AwaitingReply);
                assert!(first.wire_fault.is_none());
                session.close().await;
                assert_eq!(session.close_diagnostic(), Some(first));
                server.await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn close_diag_explicit_close_drop_and_channel_end_have_separate_reasons() {
        for mode in 0..3 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                peer_closed(&mut stream).await;
            });
            let mut session = Session::connect(address, codec(), &CancellationToken::new())
                .await
                .unwrap();
            let observer = session.observer();
            let expected = match mode {
                0 => {
                    session.close().await;
                    CloseReason::ExplicitClose
                }
                1 => {
                    drop(session);
                    let report = diagnostic(&observer).await;
                    assert_eq!(report.reason, CloseReason::OwnerDropped);
                    server.await.unwrap();
                    continue;
                }
                _ => {
                    let (replacement, _receive) = mpsc::channel(1);
                    drop(std::mem::replace(&mut session.messages, replacement));
                    CloseReason::MessageChannelClosed
                }
            };
            let first = diagnostic(&observer).await;
            assert_eq!(first.reason, expected);
            assert_eq!(first.outcome, None);
            session.close().await;
            assert_eq!(observer.close_diagnostic(), Some(first));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_explicit_close_during_active_mutation_keeps_unknown_write() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (ready, observed) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            signed(&mut stream, 10102, 1).await;
            ready.send(()).unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Arc::new(Session::connect(address, codec(), &cancel).await.unwrap());
        let running = {
            let session = session.clone();
            tokio::spawn(async move {
                request(&session, Effect::Mutation, Duration::from_secs(2), &cancel).await
            })
        };
        observed.await.unwrap();
        session.close().await;
        assert_eq!(
            running.await.unwrap().unwrap_err(),
            Error::after(Cause::Cancelled, Effect::Mutation)
        );
        let report = session.close_diagnostic().unwrap();
        assert_eq!(report.reason, CloseReason::ExplicitClose);
        assert_eq!(report.phase, ClosePhase::Request);
        assert_eq!(report.outcome, Some("unknownWrite"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_queued_mutation_remains_not_sent_after_active_read_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (ready, observed) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            signed(&mut stream, 1199, 1).await;
            ready.send(()).unwrap();
            released.await.unwrap();
            stream.shutdown().await.unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Arc::new(Session::connect(address, codec(), &cancel).await.unwrap());
        let running = {
            let session = session.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel).await
            })
        };
        observed.await.unwrap();
        let (reply, queued) = oneshot::channel();
        session
            .messages
            .send(Message::Request {
                command: 10102,
                body: codec().encode(10102, &values(Effect::Mutation)).unwrap(),
                expected: 10102,
                effect: Effect::Mutation,
                timeout: Duration::from_secs(2),
                after_sequence: None,
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        assert_eq!(
            running.await.unwrap().unwrap_err(),
            Error::after(Cause::Disconnected, Effect::ReadOnly)
        );
        assert_eq!(
            queued.await.unwrap().unwrap_err(),
            Error::before(Cause::Disconnected)
        );
        let first = session.close_diagnostic().unwrap();
        assert_eq!(first.command, Some(1199));
        assert_eq!(first.outcome, Some("unconfirmedRead"));
        assert!(!first.events.iter().any(|event| event.command == 10102));
        assert_eq!(first.writes_started, 2);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_pre_send_and_queued_cancel_are_nonterminal_and_unsigned() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (ready, observed) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            signed(&mut stream, 1199, 1).await;
            ready.send(()).unwrap();
            released.await.unwrap();
            stream
                .write_all(&response(1199, json!({"time":1793621877u32})))
                .await
                .unwrap();
            signed(&mut stream, 1199, 2).await;
            stream
                .write_all(&response(1199, json!({"time":1793621878u32})))
                .await
                .unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Arc::new(Session::connect(address, codec(), &cancel).await.unwrap());
        let already = CancellationToken::new();
        already.cancel();
        assert_eq!(
            request(&session, Effect::ReadOnly, Duration::from_secs(2), &already)
                .await
                .unwrap_err(),
            Error::before(Cause::Cancelled)
        );
        assert!(session.close_diagnostic().is_none());
        let running = {
            let session = session.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel).await
            })
        };
        observed.await.unwrap();
        let queued_cancel = CancellationToken::new();
        let (reply, queued) = oneshot::channel();
        session
            .messages
            .send(Message::Request {
                command: 1199,
                body: vec![],
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(2),
                after_sequence: None,
                cancel: queued_cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        queued_cancel.cancel();
        release.send(()).unwrap();
        running.await.unwrap().unwrap();
        assert_eq!(
            queued.await.unwrap().unwrap_err(),
            Error::before(Cause::Cancelled)
        );
        assert!(session.close_diagnostic().is_none());
        request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
            .await
            .unwrap();
        assert!(session.close_diagnostic().is_none());
        session.close().await;
        assert_eq!(
            session
                .close_diagnostic()
                .unwrap()
                .foreground_clocks_started,
            2
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_scope_refusal_is_nonterminal_without_consuming_a_signature() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            signed(&mut stream, 1199, 1).await;
            let mut frames = response(
                10301,
                json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
            );
            frames.extend(response(1199, json!({"time":1793621877u32})));
            stream.write_all(&frames).await.unwrap();
            signed(&mut stream, 1199, 2).await;
            stream
                .write_all(&response(1199, json!({"time":1793621878u32})))
                .await
                .unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec(), &cancel).await.unwrap();
        request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
            .await
            .unwrap();
        let scope = RunScope::new(
            &session,
            &crate::login::gateway::Role {
                rid: 8,
                server_id: "ns_300".into(),
                name: "Fixture".into(),
                level: 80,
            },
            1793621877,
        )
        .unwrap();
        let error = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .err()
            .unwrap();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        assert!(session.close_diagnostic().is_none());
        request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
            .await
            .unwrap();
        assert!(session.close_diagnostic().is_none());
        session.close().await;
        assert_eq!(
            session.close_diagnostic().unwrap().reason,
            CloseReason::ExplicitClose
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_queued_guard_fatal_framing_is_not_sent_and_keeps_drain_phase() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (ready, observed) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            signed(&mut stream, 1199, 1).await;
            let mut frames = response(
                10301,
                json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
            );
            frames.extend(response(1199, json!({"time":1793621877u32})));
            stream.write_all(&frames).await.unwrap();
            signed(&mut stream, 10905, 2).await;
            ready.send(()).unwrap();
            released.await.unwrap();
            let mut frames = response(10905, json!({}));
            frames.extend(1u32.to_be_bytes());
            stream.write_all(&frames).await.unwrap();
            peer_closed(&mut stream).await;
        });
        let cancel = CancellationToken::new();
        let session = Arc::new(Session::connect(address, codec(), &cancel).await.unwrap());
        request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
            .await
            .unwrap();
        let scope = RunScope::new(
            &session,
            &crate::login::gateway::Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Fixture".into(),
                level: 80,
            },
            1793621877,
        )
        .unwrap();
        let reading = {
            let session = session.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                session
                    .request(
                        &codec(),
                        RequestSpec {
                            command: 10905,
                            expected: 10905,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(2),
                        },
                        &json!({}),
                        &cancel,
                    )
                    .await
            })
        };
        observed.await.unwrap();
        let (reply, prepared) = oneshot::channel();
        session
            .messages
            .send(Message::PrepareGuard {
                scope,
                constraints: Constraints::role_day(),
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        reading.await.unwrap().unwrap();
        assert_eq!(
            prepared.await.unwrap().err().unwrap(),
            Error::before(Cause::InvalidPacket)
        );
        let report = session.close_diagnostic().unwrap();
        assert_eq!(report.phase, ClosePhase::GuardPreparation);
        assert_eq!(report.stage, CloseStage::Draining);
        assert_eq!(report.outcome, Some("notSent"));
        assert_eq!(report.wire_fault.unwrap().kind, FaultKind::InvalidLength);
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_heartbeat_failures_have_separate_clock_counters() {
        for fault in ["eof", "framing", "decode", "timeout"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                signed(&mut stream, 1199, 1).await;
                match fault {
                    "eof" => stream.shutdown().await.unwrap(),
                    "framing" => stream.write_all(&1u32.to_be_bytes()).await.unwrap(),
                    "decode" => stream
                        .write_all(&codec::frame(1199, &[0]).unwrap())
                        .await
                        .unwrap(),
                    "timeout" => {}
                    _ => unreachable!(),
                }
                peer_closed(&mut stream).await;
            });
            let session = Session::connect_with_heartbeat(
                address,
                codec(),
                &CancellationToken::new(),
                Duration::from_millis(20),
            )
            .await
            .unwrap();
            let report = diagnostic(&session.observer()).await;
            assert_eq!(report.phase, ClosePhase::Heartbeat);
            assert_eq!(report.command, Some(1199));
            assert_eq!(report.outcome, None);
            assert_eq!(report.foreground_clocks_started, 0);
            assert_eq!(report.heartbeat_clocks_started, 1);
            assert_eq!(report.heartbeat_clocks_completed, 1);
            assert_eq!(
                report.reason,
                match fault {
                    "eof" => CloseReason::PeerEof,
                    "timeout" => CloseReason::Timeout,
                    _ => CloseReason::InvalidPacket,
                }
            );
            assert_eq!(
                request(
                    &session,
                    Effect::ReadOnly,
                    Duration::from_secs(2),
                    &CancellationToken::new()
                )
                .await
                .unwrap_err(),
                Error::before(Cause::Disconnected)
            );
            session.close().await;
            assert_eq!(session.close_diagnostic(), Some(report));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn close_diag_clock_density_counts_the_seventh_foreground_attempt() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            for index in 1..=7 {
                signed(&mut stream, 1199, index).await;
                if index < 7 {
                    stream
                        .write_all(&response(1199, json!({"time":1793621877u32 + index})))
                        .await
                        .unwrap();
                }
            }
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec(), &cancel).await.unwrap();
        for _ in 0..6 {
            request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
                .await
                .unwrap();
        }
        assert_eq!(
            request(&session, Effect::ReadOnly, Duration::from_secs(2), &cancel)
                .await
                .unwrap_err(),
            Error::after(Cause::Disconnected, Effect::ReadOnly)
        );
        let report = session.close_diagnostic().unwrap();
        assert_eq!(report.foreground_clocks_started, 7);
        assert_eq!(report.foreground_clocks_completed, 7);
        assert_eq!(report.heartbeat_clocks_started, 0);
        assert_eq!(report.packets_received, 6);
        assert_eq!(
            report
                .events
                .iter()
                .rev()
                .find(|event| event.command == 1199
                    && event.kind == diagnostics::EventKind::WriteStarted)
                .unwrap()
                .signature_index,
            Some(7)
        );
        assert_private(&report);
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn close_diag_bag_success_and_failures_keep_original_quiet_window_semantics() {
        for fault in ["success", "eof", "supplement", "partial", "cancel"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let cancel = CancellationToken::new();
            let remote_cancel = cancel.clone();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                signed(&mut stream, 10500, 1).await;
                match fault {
                    "eof" => stream.shutdown().await.unwrap(),
                    "cancel" => remote_cancel.cancel(),
                    _ => {
                        let mut frame = if fault == "supplement" {
                            response(10504, json!({"item_list":[]}))
                        } else {
                            response(10500, json!({"volume":999,"open_times":0,"item_list":[]}))
                        };
                        if fault == "partial" {
                            frame.push(0);
                        }
                        stream.write_all(&frame).await.unwrap();
                    }
                }
                peer_closed(&mut stream).await;
            });
            let session = Session::connect(address, codec(), &cancel).await.unwrap();
            let result = session.bag_page(10500, &cancel).await;
            if fault == "success" {
                assert_eq!(result.unwrap().len(), 1);
                assert!(session.close_diagnostic().is_none());
                session.close().await;
                assert_eq!(
                    session.close_diagnostic().unwrap().reason,
                    CloseReason::ExplicitClose
                );
            } else {
                let cause = match fault {
                    "eof" => Cause::Disconnected,
                    "cancel" => Cause::Cancelled,
                    _ => Cause::InvalidPacket,
                };
                assert_eq!(result.unwrap_err(), Error::after(cause, Effect::ReadOnly));
                let first = session.close_diagnostic().unwrap();
                assert_eq!(first.phase, ClosePhase::BagCollection);
                assert_eq!(first.command, Some(10500));
                assert_eq!(first.outcome, Some("unconfirmedRead"));
                if fault == "partial" {
                    assert_eq!(first.stage, CloseStage::BagQuietWindow);
                    assert_eq!(first.buffered_bytes, 1);
                }
                session.close().await;
                assert_eq!(session.close_diagnostic(), Some(first));
            }
            server.await.unwrap();
        }
    }
