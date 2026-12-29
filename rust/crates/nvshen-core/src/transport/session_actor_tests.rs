    use super::*;
    use tokio::net::TcpListener;

    fn codec() -> Arc<Codec> {
        Arc::new(Codec::new(crate::PROTOCOL).unwrap())
    }
    async fn read_wire(stream: &mut TcpStream) -> (u16, Vec<u8>) {
        let size = stream.read_u32().await.unwrap() as usize;
        let command = stream.read_u16().await.unwrap();
        let mut body = vec![0; size - 2];
        stream.read_exact(&mut body).await.unwrap();
        (command, body)
    }
    async fn accept(listener: TcpListener) -> TcpStream {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        stream.read_exact(&mut preamble).await.unwrap();
        assert_eq!(preamble, PREAMBLE);
        stream
    }

    fn server_frame(codec: &Codec, command: u16, values: Value) -> Vec<u8> {
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], &values, 0).unwrap();
        codec::frame(command, &body).unwrap()
    }

    async fn read_clock(stream: &mut TcpStream) {
        assert_eq!(read_wire(stream).await.0, 1197);
        assert_eq!(read_wire(stream).await.0, 1199);
    }

    async fn foreground_clock(session: &Session, codec: &Codec, cancel: &CancellationToken) {
        let reply = session
            .request(
                codec,
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(2),
                },
                &json!({}),
                cancel,
            )
            .await
            .unwrap();
        assert_eq!(reply.data.unwrap()["time"], 1793621877u32);
    }

    fn role_values(rid: u32, gid: u32) -> Value {
        json!({"rid":rid,"srv_id":"ns_300","name":format!("Fixture{rid}"),"lev":80,
            "gid":gid,"gsrv_id":"fixture-guild","guild_lev":5})
    }

    fn expected_scope_role() -> crate::login::gateway::Role {
        crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture7".into(),
            level: 80,
        }
    }

    fn guarded_spec() -> RequestSpec {
        RequestSpec {
            command: 28704,
            expected: 28704,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(2),
        }
    }

    async fn read_signed(stream: &mut TcpStream, command: u16, index: u32) -> Vec<u8> {
        let (signature, body) = read_wire(stream).await;
        assert_eq!(signature, 1197);
        let codec = codec();
        let sign_size = u16::from_be_bytes(body[..2].try_into().unwrap()) as usize;
        let time = u32::from_be_bytes(body[8 + sign_size..12 + sign_size].try_into().unwrap());
        assert_eq!(
            body,
            codec
                .encode(1197, &signing_fields(command, index, time))
                .unwrap()
        );
        let (actual, body) = read_wire(stream).await;
        assert_eq!(actual, command);
        body
    }

    #[tokio::test]
    async fn guarded_queued_coalesced_role_change_is_not_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (waiting, wait) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            let codec = codec();
            read_clock(&mut stream).await;
            let mut initial = server_frame(&codec, 10301, role_values(7, 12));
            initial.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&initial).await.unwrap();
            read_clock(&mut stream).await;
            waiting.send(()).unwrap();
            released.await.unwrap();
            let mut changed = server_frame(&codec, 1199, json!({"time":1793621877u32}));
            changed.extend(server_frame(&codec, 10301, role_values(8, 12)));
            stream.write_all(&changed).await.unwrap();
            let wire = tokio::time::timeout(Duration::from_millis(250), stream.read_u8()).await;
            matches!(wire, Ok(Ok(_)))
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Arc::new(
            Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap(),
        );
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let reading = {
            let session = session.clone();
            let codec = codec.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move { foreground_clock(&session, &codec, &cancel).await })
        };
        wait.await.unwrap();
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::GuardedRequest {
                spec: RequestSpec {
                    command: 10102,
                    expected: 10102,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(2),
                },
                body: codec
                    .encode(10102, &json!({"rid":7,"srv_id":"ns_300"}))
                    .unwrap(),
                guard,
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        let result = receive.await.unwrap();
        reading.await.unwrap();
        session.close().await;
        let mutation_seen = server.await.unwrap();
        assert!(
            !mutation_seen,
            "queued mutation passed an already-buffered changed role"
        );
        assert_eq!(result.unwrap_err().outcome, Outcome::NotSent);
    }

    async fn queued_scope_case(fault: &'static str) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (waiting, wait) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let allowed = matches!(fault, "stable" | "sameRole" | "clockForward");
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            let codec = codec();
            read_signed(&mut stream, 1199, 1).await;
            let mut initial = server_frame(&codec, 10301, role_values(7, 12));
            initial.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&initial).await.unwrap();
            read_signed(&mut stream, 1199, 2).await;
            waiting.send(()).unwrap();
            released.await.unwrap();
            if fault == "deadline" {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            let mut bytes = server_frame(&codec, 1199, json!({"time":1793621877u32}));
            let extra = match fault {
                "rid" => server_frame(&codec, 10301, role_values(8, 12)),
                "server" | "name" | "sameRole" => {
                    let mut role = role_values(7, 99);
                    if fault == "server" {
                        role["srv_id"] = json!("other");
                    }
                    if fault == "name" {
                        role["name"] = json!("Other");
                    }
                    server_frame(&codec, 10301, role)
                }
                "badRole" => codec::frame(10301, &[1]).unwrap(),
                "tailRole" => {
                    let mut body =
                        codec::encode_fields(&codec.schema.recv["10301"], &role_values(7, 12), 0)
                            .unwrap();
                    body.push(99);
                    codec::frame(10301, &body).unwrap()
                }
                "bad1199" => codec::frame(1199, &[1]).unwrap(),
                "tail1199" => codec::frame(1199, &[106, 233, 95, 245, 99]).unwrap(),
                "zero1199" => server_frame(&codec, 1199, json!({"time":0})),
                "bad10102" => codec::frame(10102, &[1]).unwrap(),
                "rejected10102" => server_frame(
                    &codec,
                    10102,
                    json!({"code":0,"msg":"no","timestamp":1793621877u32}),
                ),
                "tail10102" => {
                    let mut body = codec::encode_fields(
                        &codec.schema.recv["10102"],
                        &json!({"code":1,"msg":"","timestamp":1793621877u32}),
                        0,
                    )
                    .unwrap();
                    body.push(99);
                    codec::frame(10102, &body).unwrap()
                }
                "rollback" => server_frame(&codec, 1199, json!({"time":1793621876u32})),
                "day" => server_frame(&codec, 1199, json!({"time":1793708277u32})),
                "absolute" => server_frame(&codec, 1199, json!({"time":1793621887u32})),
                "clockForward" => server_frame(&codec, 1199, json!({"time":1793621878u32})),
                "epoch" => server_frame(&codec, 16607, json!({"type":0})),
                "ack" => server_frame(&codec, 10945, json!({"code":1,"msg":"old"})),
                "evictedAckWindow" | "flood" => {
                    let mut pushes = vec![];
                    for _ in 0..if fault == "flood" { 400 } else { 140 } {
                        pushes.extend(server_frame(&codec, 12741, json!({"msg":"push"})));
                    }
                    pushes
                }
                "stable" | "deadline" | "cancelQueued" => vec![],
                _ => panic!("unhandled {fault}"),
            };
            bytes.extend(extra);
            stream.write_all(&bytes).await.unwrap();
            if allowed {
                assert_eq!(read_signed(&mut stream, 28704, 3).await, 3u16.to_be_bytes());
                stream
                    .write_all(&server_frame(&codec, 28704, json!({"flag":1,"msg":""})))
                    .await
                    .unwrap();
                read_signed(&mut stream, 1199, 4).await;
            } else {
                // First wire after refusal is a normal read with the unconsumed next signature index.
                read_signed(&mut stream, 1199, 3).await;
            }
            stream
                .write_all(&server_frame(&codec, 1199, json!({"time":1793621877u32})))
                .await
                .unwrap();
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Arc::new(
            Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap(),
        );
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let mut constraints = Constraints::role_day();
        if fault == "epoch" {
            constraints.pin_catalog(0).unwrap();
        }
        if fault == "absolute" {
            constraints.bound_absolute_expiry(1793621887).unwrap();
        }
        if fault == "deadline" {
            constraints.bound_deadline(Instant::now() + Duration::from_millis(40));
        }
        if fault == "ack" || fault == "evictedAckWindow" {
            constraints.pin_ack_window(10945, 1).unwrap();
        }
        let guard = scope
            .prepare(&session, &constraints, &cancel)
            .await
            .unwrap();
        let reading = {
            let session = session.clone();
            let codec = codec.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move { foreground_clock(&session, &codec, &cancel).await })
        };
        wait.await.unwrap();
        let (reply, receive) = oneshot::channel();
        let mutation_cancel = CancellationToken::new();
        session
            .messages
            .send(Message::GuardedRequest {
                spec: guarded_spec(),
                body: codec.encode(28704, &json!({"id":3})).unwrap(),
                guard,
                cancel: mutation_cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        if fault == "cancelQueued" {
            mutation_cancel.cancel();
        }
        release.send(()).unwrap();
        let result = receive.await.unwrap();
        reading.await.unwrap();
        if allowed {
            assert_eq!(result.unwrap().data.unwrap()["flag"], 1, "{fault}");
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.outcome, Outcome::NotSent, "{fault}: {error}");
            assert_eq!(
                error.cause,
                if fault == "cancelQueued" {
                    Cause::Cancelled
                } else {
                    Cause::ScopeChanged
                },
                "{fault}: {error}"
            );
            assert!(session.is_connected(), "{fault}");
        }
        foreground_clock(&session, &codec, &cancel).await;
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_actual_queue_uses_newest_native_context_and_preserves_read_usability() {
        for fault in [
            "stable",
            "sameRole",
            "clockForward",
            "rid",
            "server",
            "name",
            "badRole",
            "tailRole",
            "bad1199",
            "tail1199",
            "zero1199",
            "bad10102",
            "rejected10102",
            "tail10102",
            "rollback",
            "day",
            "epoch",
            "absolute",
            "deadline",
            "ack",
            "evictedAckWindow",
            "flood",
            "cancelQueued",
        ] {
            queued_scope_case(fault).await;
        }
    }

    #[tokio::test]
    async fn guarded_fragmented_context_refuses_at_every_boundary_and_preserves_partial_bytes() {
        let client_codec = codec();
        let changed = server_frame(&client_codec, 10301, role_values(8, 12));
        for split in 1..changed.len() {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (waiting, wait) = oneshot::channel();
            let (release, released) = oneshot::channel();
            let (finish, finished) = oneshot::channel();
            let changed = changed.clone();
            let server = tokio::spawn(async move {
                let codec = codec();
                let mut stream = accept(listener).await;
                read_signed(&mut stream, 1199, 1).await;
                let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                stream.write_all(&bytes).await.unwrap();
                read_signed(&mut stream, 1199, 2).await;
                waiting.send(()).unwrap();
                released.await.unwrap();
                let mut bytes = server_frame(&codec, 1199, json!({"time":1793621877u32}));
                bytes.extend(&changed[..split]);
                stream.write_all(&bytes).await.unwrap();
                finished.await.unwrap();
                stream.write_all(&changed[split..]).await.unwrap();
                read_signed(&mut stream, 1199, 3).await;
                stream
                    .write_all(&server_frame(&codec, 1199, json!({"time":1793621877u32})))
                    .await
                    .unwrap();
                assert!(stream.read_u8().await.is_err());
            });
            let cancel = CancellationToken::new();
            let codec = client_codec.clone();
            let session = Arc::new(
                Session::connect(address, codec.clone(), &cancel)
                    .await
                    .unwrap(),
            );
            foreground_clock(&session, &codec, &cancel).await;
            let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
            let guard = scope
                .prepare(&session, &Constraints::role_day(), &cancel)
                .await
                .unwrap();
            let reading = {
                let session = session.clone();
                let codec = codec.clone();
                let cancel = cancel.clone();
                tokio::spawn(async move { foreground_clock(&session, &codec, &cancel).await })
            };
            wait.await.unwrap();
            let (reply, receive) = oneshot::channel();
            session
                .messages
                .send(Message::GuardedRequest {
                    spec: guarded_spec(),
                    body: codec.encode(28704, &json!({"id":3})).unwrap(),
                    guard,
                    cancel: cancel.clone(),
                    reply,
                })
                .await
                .unwrap();
            release.send(()).unwrap();
            let error = receive.await.unwrap().unwrap_err();
            assert_eq!(error.outcome, Outcome::NotSent, "split {split}");
            assert_eq!(error.cause, Cause::ScopeChanged, "split {split}");
            reading.await.unwrap();
            finish.send(()).unwrap();
            foreground_clock(&session, &codec, &cancel).await;
            let role = session.latest_role().await.unwrap();
            assert_eq!(
                role.data.unwrap()["rid"],
                8,
                "split {split}: partial frame lost"
            );
            assert!(scope
                .prepare(&session, &Constraints::role_day(), &cancel)
                .await
                .is_err());
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn guarded_preparation_requires_retained_full_role_and_clock_even_after_cache_eviction() {
        for fault in [
            "missingRole",
            "badRole",
            "tailRole",
            "badClock",
            "tailClock",
            "badLoginClock",
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let codec = codec();
                let mut stream = accept(listener).await;
                read_signed(&mut stream, 1199, 1).await;
                let mut bytes = vec![];
                if fault != "missingRole" {
                    bytes.extend(server_frame(&codec, 10301, role_values(7, 12)));
                }
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                match fault {
                    "badRole" => bytes.extend(codec::frame(10301, &[1]).unwrap()),
                    "tailRole" => {
                        let mut body = codec::encode_fields(
                            &codec.schema.recv["10301"],
                            &role_values(7, 12),
                            0,
                        )
                        .unwrap();
                        body.push(9);
                        bytes.extend(codec::frame(10301, &body).unwrap());
                    }
                    "badClock" => bytes.extend(codec::frame(1199, &[1]).unwrap()),
                    "tailClock" => {
                        bytes.extend(codec::frame(1199, &[106, 233, 95, 245, 99]).unwrap())
                    }
                    "badLoginClock" => bytes.extend(codec::frame(10102, &[1]).unwrap()),
                    _ => {}
                }
                for _ in 0..140 {
                    bytes.extend(server_frame(&codec, 12741, json!({"msg":"evict"})));
                }
                stream.write_all(&bytes).await.unwrap();
                read_signed(&mut stream, 1199, 2).await;
                let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                stream.write_all(&bytes).await.unwrap();
                assert!(stream.read_u8().await.is_err());
            });
            let codec = codec();
            let cancel = CancellationToken::new();
            let session = Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap();
            foreground_clock(&session, &codec, &cancel).await;
            let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
            let error = scope
                .prepare(&session, &Constraints::role_day(), &cancel)
                .await
                .err()
                .unwrap();
            assert_eq!(error.outcome, Outcome::NotSent, "{fault}");
            assert_eq!(error.cause, Cause::ScopeChanged, "{fault}");
            assert!(session
                .cached()
                .await
                .iter()
                .all(|packet| ![10301, 1199, 10102].contains(&packet.command)));
            foreground_clock(&session, &codec, &cancel).await;
            assert!(
                scope
                    .prepare(&session, &Constraints::role_day(), &cancel)
                    .await
                    .is_ok(),
                "{fault}: no heal"
            );
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn guarded_send_checks_nonce_and_effect_without_consuming_a_signature() {
        let mut servers = vec![];
        let mut sessions = vec![];
        let codec = codec();
        let cancel = CancellationToken::new();
        for id in 0..2 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            servers.push(tokio::spawn(async move {
                let codec = Codec::new(crate::PROTOCOL).unwrap();
                let mut stream = accept(listener).await;
                read_signed(&mut stream, 1199, 1).await;
                let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                stream.write_all(&bytes).await.unwrap();
                if id == 1 {
                    read_signed(&mut stream, 1199, 2).await;
                    stream
                        .write_all(&server_frame(&codec, 1199, json!({"time":1793621877u32})))
                        .await
                        .unwrap();
                }
                assert!(stream.read_u8().await.is_err());
            }));
            let session = Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap();
            foreground_clock(&session, &codec, &cancel).await;
            sessions.push(session);
        }
        let scope = RunScope::new(&sessions[0], &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&sessions[0], &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let error = sessions[1]
            .request_guarded(&codec, guarded_spec(), &json!({"id":3}), &guard, &cancel)
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        let mut read_spec = guarded_spec();
        read_spec.effect = Effect::ReadOnly;
        assert_eq!(
            sessions[0]
                .request_guarded(&codec, read_spec, &json!({"id":3}), &guard, &cancel)
                .await
                .unwrap_err(),
            Error::before(Cause::InvalidPacket),
        );
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert_eq!(
            sessions[0]
                .request_guarded(&codec, guarded_spec(), &json!({"id":3}), &guard, &cancelled)
                .await
                .unwrap_err(),
            Error::before(Cause::Cancelled),
        );
        foreground_clock(&sessions[1], &codec, &cancel).await;
        for session in sessions {
            session.close().await;
        }
        for server in servers {
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn guarded_wire_assets_are_recorded_once_only_after_actual_actor_admission() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            stream.set_nodelay(true).unwrap();
            read_signed(&mut stream, 1199, 1).await;
            let mut initial = server_frame(&codec, 10301, role_values(7, 12));
            initial.extend(server_frame(
                &codec,
                10302,
                json!({"lev":80,"coin":123,"activity":0,"energy":1000,"energy_max":27000}),
            ));
            initial.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&initial).await.unwrap();
            for (index, id) in [(2, 3), (3, 4)] {
                let body = read_signed(&mut stream, 28704, index).await;
                assert_eq!(body, codec.encode(28704, &json!({"id":id})).unwrap());
                let mut reply = if index == 2 {
                    server_frame(&codec, 10305, json!({"assets":[{"label":7,"val":1100}]}))
                } else {
                    vec![]
                };
                reply.extend(server_frame(&codec, 28704, json!({"flag":1,"msg":""})));
                stream.write_all(&reply).await.unwrap();
            }
            read_signed(&mut stream, 1199, 4).await;
            stream
                .write_all(&server_frame(&codec, 1199, json!({"time":1793621877u32})))
                .await
                .unwrap();
            assert!(
                stream.read_u8().await.is_err(),
                "no signature or request from a reused guard"
            );
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let alias = guard.clone();
        let mut read_spec = guarded_spec();
        read_spec.effect = Effect::ReadOnly;
        for (spec, values, token, expected) in [
            (
                read_spec,
                json!({"id":3}),
                cancel.clone(),
                Cause::InvalidPacket,
            ),
            (
                guarded_spec(),
                json!({"id":true}),
                cancel.clone(),
                Cause::InvalidPacket,
            ),
            (
                guarded_spec(),
                json!({"id":3}),
                {
                    let token = CancellationToken::new();
                    token.cancel();
                    token
                },
                Cause::Cancelled,
            ),
        ] {
            let error = session
                .request_guarded(&codec, spec, &values, &alias, &token)
                .await
                .unwrap_err();
            assert_eq!(error, Error::before(expected));
            assert!(guard.wire_assets().is_none());
        }
        session
            .request_guarded(&codec, guarded_spec(), &json!({"id":3}), &guard, &cancel)
            .await
            .unwrap();
        let wire = alias.wire_assets().unwrap();
        assert_eq!(wire.sequence(), 3);
        assert_eq!(
            wire.snapshot().unwrap().data.as_ref().unwrap()["energy"],
            1000
        );
        let error = session
            .request_guarded(&codec, guarded_spec(), &json!({"id":3}), &alias, &cancel)
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        assert!(session.is_connected());
        let next = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        assert!(next.wire_assets().is_none());
        session
            .request_guarded(&codec, guarded_spec(), &json!({"id":4}), &next, &cancel)
            .await
            .unwrap();
        assert_eq!(
            next.wire_assets()
                .unwrap()
                .snapshot()
                .unwrap()
                .data
                .as_ref()
                .unwrap()["energy"],
            1100
        );
        assert_eq!(
            wire.snapshot().unwrap().data.as_ref().unwrap()["energy"],
            1000
        );
        foreground_clock(&session, &codec, &cancel).await;
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_scope_keeps_advanced_native_high_water_across_preparations() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            for (index, time) in [(1, 1793621877u32), (2, 1793621977), (3, 1793621900)] {
                read_signed(&mut stream, 1199, index).await;
                let mut bytes = if index == 1 {
                    server_frame(&codec, 10301, role_values(7, 12))
                } else {
                    vec![]
                };
                bytes.extend(server_frame(&codec, 1199, json!({"time":time})));
                stream.write_all(&bytes).await.unwrap();
            }
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let constraints = Constraints::role_day();
        scope
            .prepare(&session, &constraints, &cancel)
            .await
            .unwrap();
        for (time, valid) in [(1793621977u32, true), (1793621900, false)] {
            let packet = session
                .request(
                    &codec,
                    RequestSpec {
                        command: 1199,
                        expected: 1199,
                        effect: Effect::ReadOnly,
                        timeout: Duration::from_secs(2),
                    },
                    &json!({}),
                    &cancel,
                )
                .await
                .unwrap();
            assert_eq!(packet.data.unwrap()["time"], time);
            let result = scope.prepare(&session, &constraints, &cancel).await;
            assert_eq!(result.is_ok(), valid);
        }
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_repeated_clock_preparation_does_not_reset_monotonic_high_water() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            for index in 1..=3 {
                read_signed(&mut stream, 1199, index).await;
                let mut bytes = if index == 1 {
                    server_frame(&codec, 10301, role_values(7, 12))
                } else {
                    vec![]
                };
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                stream.write_all(&bytes).await.unwrap();
            }
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(650)).await;
        foreground_clock(&session, &codec, &cancel).await;
        scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(650)).await;
        foreground_clock(&session, &codec, &cancel).await;
        let error = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .err()
            .unwrap();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn guarded_absolute_deadline_does_not_extend_when_native_clock_repeats() {
        // Keep real TCP waits from auto-advancing the paused deadline clock.
        let (release_clock, clock_held) = std::sync::mpsc::channel::<()>();
        let clock_keeper = tokio::task::spawn_blocking(move || {
            clock_held.recv_timeout(Duration::from_secs(60))
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            for index in 1..=3 {
                read_signed(&mut stream, 1199, index).await;
                let mut bytes = if index == 1 {
                    server_frame(&codec, 10301, role_values(7, 12))
                } else {
                    vec![]
                };
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                stream.write_all(&bytes).await.unwrap();
            }
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let mut constraints = Constraints::role_day();
        constraints.bound_absolute_expiry(1793621878).unwrap();
        let first = scope
            .prepare(&session, &constraints, &cancel)
            .await
            .unwrap();
        let first_remaining = first.evidence()["remainingMillis"].as_u64().unwrap();
        assert!(first_remaining <= 1000);
        assert_eq!(first_remaining, 1000);
        tokio::time::advance(Duration::from_millis(650)).await;
        foreground_clock(&session, &codec, &cancel).await;
        let second = scope
            .prepare(&session, &constraints, &cancel)
            .await
            .unwrap();
        assert!(second.evidence()["remainingMillis"].as_u64().unwrap() < 450);
        assert_eq!(second.evidence()["remainingMillis"], 350);
        tokio::time::advance(Duration::from_millis(400)).await;
        let error = session
            .request_guarded(&codec, guarded_spec(), &json!({"id":3}), &second, &cancel)
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        foreground_clock(&session, &codec, &cancel).await;
        let error = scope
            .prepare(&session, &constraints, &cancel)
            .await
            .err()
            .unwrap();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        session.close().await;
        server.await.unwrap();
        tokio::time::resume();
        drop(release_clock);
        assert_eq!(
            clock_keeper.await.unwrap(),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[tokio::test]
    async fn guarded_cancellation_eof_and_timeout_after_single_wire_stay_unknown() {
        for fault in ["cancel", "eof", "timeout"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let cancel = CancellationToken::new();
            let remote_cancel = cancel.clone();
            let server = tokio::spawn(async move {
                let codec = codec();
                let mut stream = accept(listener).await;
                read_signed(&mut stream, 1199, 1).await;
                let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
                bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
                stream.write_all(&bytes).await.unwrap();
                assert_eq!(read_signed(&mut stream, 28704, 2).await, 3u16.to_be_bytes());
                if fault == "eof" {
                    return;
                }
                if fault == "cancel" {
                    remote_cancel.cancel();
                }
                assert!(stream.read_u8().await.is_err());
            });
            let codec = codec();
            let session = Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap();
            foreground_clock(&session, &codec, &cancel).await;
            let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
            let guard = scope
                .prepare(&session, &Constraints::role_day(), &cancel)
                .await
                .unwrap();
            let mut spec = guarded_spec();
            spec.timeout = Duration::from_millis(80);
            let error = session
                .request_guarded(&codec, spec, &json!({"id":3}), &guard, &cancel)
                .await
                .unwrap_err();
            assert_eq!(error.outcome, Outcome::UnknownWrite, "{fault}");
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn guarded_mutation_waiting_behind_heartbeat_observes_its_coalesced_role_push() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (waiting, wait) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            read_signed(&mut stream, 1199, 1).await;
            let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
            bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&bytes).await.unwrap();
            read_signed(&mut stream, 1199, 2).await;
            waiting.send(()).unwrap();
            released.await.unwrap();
            let mut bytes = server_frame(&codec, 1199, json!({"time":1793621877u32}));
            bytes.extend(server_frame(&codec, 10301, role_values(8, 12)));
            stream.write_all(&bytes).await.unwrap();
            read_signed(&mut stream, 1199, 3).await;
            stream
                .write_all(&server_frame(&codec, 1199, json!({"time":1793621877u32})))
                .await
                .unwrap();
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect_with_heartbeat(
            address,
            codec.clone(),
            &cancel,
            Duration::from_millis(50),
        )
        .await
        .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        wait.await.unwrap();
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::GuardedRequest {
                spec: guarded_spec(),
                body: codec.encode(28704, &json!({"id":3})).unwrap(),
                guard,
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        assert_eq!(
            receive.await.unwrap().unwrap_err(),
            Error::before(Cause::ScopeChanged)
        );
        foreground_clock(&session, &codec, &cancel).await;
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_lost_actor_reply_after_queue_acceptance_is_unknown() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            read_signed(&mut stream, 1199, 1).await;
            let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
            bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&bytes).await.unwrap();
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        assert_eq!(guard.server_time(), 1793621877);
        let (messages, mut receiver) = mpsc::channel(1);
        let (_status, connected) = watch::channel(true);
        let lost = Session {
            messages,
            stop: CancellationToken::new(),
            connected,
            activity_epoch: Arc::new(AtomicU64::new(0)),
            inventory_epoch: Arc::new(AtomicU64::new(0)),
            clock_sequence: session.clock_sequence.clone(),
            role_sequence: session.role_sequence.clone(),
            session_nonce: session.scope_nonce(),
            diagnostic: Arc::new(CloseState::new()),
        };
        // Only the queue-loss branch is simulated; the guard came from an actual native socket.
        let actor = tokio::spawn(async move {
            let Message::GuardedRequest { reply, .. } = receiver.recv().await.unwrap() else {
                panic!("wrong message")
            };
            drop(reply);
        });
        let error = lost
            .request_guarded(&codec, guarded_spec(), &json!({"id":3}), &guard, &cancel)
            .await
            .unwrap_err();
        assert_eq!(error, Error::after(Cause::Disconnected, Effect::Mutation));
        actor.await.unwrap();
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_missing_native_clock_never_uses_wall_time_and_heals_only_from_wire() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            stream
                .write_all(&server_frame(&codec, 10301, role_values(7, 12)))
                .await
                .unwrap();
            read_signed(&mut stream, 1199, 1).await;
            stream
                .write_all(&server_frame(&codec, 1199, json!({"time":1793621877u32})))
                .await
                .unwrap();
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        assert_eq!(
            scope
                .prepare(&session, &Constraints::role_day(), &cancel)
                .await
                .err()
                .unwrap(),
            Error::before(Cause::ScopeChanged),
        );
        foreground_clock(&session, &codec, &cancel).await;
        scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_bad_buffered_size_refuses_pre_wire_and_closes_invalid_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (waiting, wait) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            read_signed(&mut stream, 1199, 1).await;
            let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
            bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&bytes).await.unwrap();
            read_signed(&mut stream, 1199, 2).await;
            waiting.send(()).unwrap();
            released.await.unwrap();
            let mut bytes = server_frame(&codec, 1199, json!({"time":1793621877u32}));
            bytes.extend((MAX_BODY as u32 + 3).to_be_bytes());
            stream.write_all(&bytes).await.unwrap();
            assert!(stream.read_u8().await.is_err());
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Arc::new(
            Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap(),
        );
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let reading = {
            let session = session.clone();
            let codec = codec.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move { foreground_clock(&session, &codec, &cancel).await })
        };
        wait.await.unwrap();
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::GuardedRequest {
                spec: guarded_spec(),
                body: codec.encode(28704, &json!({"id":3})).unwrap(),
                guard,
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        assert_eq!(
            receive.await.unwrap().unwrap_err(),
            Error::before(Cause::InvalidPacket)
        );
        reading.await.unwrap();
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_cancel_after_native_mutation_prefix_is_unknown_without_replay() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let codec = codec();
            let mut stream = accept(listener).await;
            read_signed(&mut stream, 1199, 1).await;
            let mut bytes = server_frame(&codec, 10301, role_values(7, 12));
            bytes.extend(server_frame(&codec, 1199, json!({"time":1793621877u32})));
            stream.write_all(&bytes).await.unwrap();
            let (signature, _) = read_wire(&mut stream).await;
            assert_eq!(signature, 1197);
            let advertised = stream.read_u32().await.unwrap() as usize;
            assert_eq!(stream.read_u16().await.unwrap(), 13317);
            stream.read_u8().await.unwrap();
            remote_cancel.cancel();
            let mut remaining = vec![];
            stream.read_to_end(&mut remaining).await.unwrap();
            let observed = remaining.len() + 3;
            assert!(observed <= advertised);
            eprintln!(
                "native mutation prefix cancellation: observed={observed} advertised={advertised}"
            );
            observed < advertised
        });
        let codec = codec();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(&session, &expected_scope_role(), 1793621877).unwrap();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let values = json!({"code":1,"list":(0..64).map(|index|json!({"rid":index+1,"srv_id":"x".repeat(60000)})).collect::<Vec<_>>()});
        let error = session
            .request_guarded(
                &codec,
                RequestSpec {
                    command: 13317,
                    expected: 13317,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(2),
                },
                &values,
                &guard,
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(error.outcome, Outcome::UnknownWrite);
        session.close().await;
        let partial_frame_observed = server.await.unwrap();
        eprintln!("peer observed actual partial mutation frame: {partial_frame_observed}");
    }

    #[tokio::test]
    async fn latest_role_survives_diagnostic_cache_eviction_and_asset_updates() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            let codec = codec();
            read_clock(&mut stream).await;
            let mut frames = server_frame(&codec, 10301, role_values(7, 12));
            for _ in 0..140 {
                frames.extend(codec::frame(12741, &[]).unwrap());
            }
            frames.extend(server_frame(
                &codec,
                10302,
                json!({"lev":1,"coin":100,"activity":1,"gold":500,"red_gold":30}),
            ));
            frames.extend(server_frame(
                &codec,
                10305,
                json!({"assets":[{"label":3,"val":450}]}),
            ));
            frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
            stream.write_all(&frames).await.unwrap();
            let mut closed = [0];
            assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        assert!(session.latest_role().await.is_none());
        foreground_clock(&session, &codec, &cancel).await;
        assert!(session
            .cached()
            .await
            .iter()
            .all(|packet| packet.command != 10301));
        let role = session.latest_role().await.unwrap();
        assert_eq!(role.command, 10301);
        assert_eq!(role.sequence, 1);
        assert!(role.tail.is_empty());
        let value = role.data.as_ref().unwrap();
        assert_eq!(value["rid"], 7);
        assert_eq!(value["name"], "Fixture7");
        assert_eq!(value["gid"], 12);
        assert_eq!(value["gsrv_id"], "fixture-guild");
        assert_eq!(value["guild_lev"], 5);
        let mut detached = session.latest_role().await.unwrap();
        detached.data.as_mut().unwrap()["gid"] = json!(99);
        assert_eq!(
            session.latest_role().await.unwrap().data.unwrap()["gid"],
            12
        );
        session.close().await;
        assert!(session.latest_role().await.is_none());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn latest_role_retains_bad_or_trailing_frames_until_a_new_full_role_arrives() {
        for trailing in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                let codec = codec();
                for stage in 0..3 {
                    read_clock(&mut stream).await;
                    let mut frames = if stage == 1 {
                        let body = if trailing {
                            let mut body = codec::encode_fields(
                                &codec.schema.recv["10301"],
                                &role_values(7, 99),
                                0,
                            )
                            .unwrap();
                            body.push(99);
                            body
                        } else {
                            vec![1]
                        };
                        let mut frames = codec::frame(10301, &body).unwrap();
                        for _ in 0..140 {
                            frames.extend(codec::frame(12741, &[]).unwrap());
                        }
                        frames.extend(server_frame(
                            &codec,
                            10302,
                            json!({"lev":1,"coin":100,"activity":1,"gold":500,"red_gold":30}),
                        ));
                        frames.extend(server_frame(
                            &codec,
                            10305,
                            json!({"assets":[{"label":3,"val":450}]}),
                        ));
                        frames
                    } else {
                        server_frame(
                            &codec,
                            10301,
                            role_values(7, if stage == 0 { 12 } else { 88 }),
                        )
                    };
                    frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
                    stream.write_all(&frames).await.unwrap();
                }
                let mut closed = [0];
                assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
            });
            let codec = codec();
            let cancel = CancellationToken::new();
            let session = Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap();
            foreground_clock(&session, &codec, &cancel).await;
            let first = session.latest_role().await.unwrap();
            assert_eq!(first.data.unwrap()["gid"], 12);
            foreground_clock(&session, &codec, &cancel).await;
            assert!(session
                .cached()
                .await
                .iter()
                .all(|packet| packet.command != 10301));
            let invalid = session.latest_role().await.unwrap();
            assert_eq!(invalid.command, 10301);
            assert_eq!(invalid.sequence, 3);
            if trailing {
                assert_eq!(&*invalid.tail, &[99]);
                assert_eq!(invalid.data.as_ref().unwrap()["gid"], 99);
            } else {
                assert!(invalid.data.is_none());
                assert_eq!(&*invalid.body, &[1]);
            }
            let retained = session.latest_role().await.unwrap();
            assert_eq!(retained.sequence, invalid.sequence);
            assert_eq!(retained.body, invalid.body);
            assert_eq!(retained.tail, invalid.tail);
            foreground_clock(&session, &codec, &cancel).await;
            let healed = session.latest_role().await.unwrap();
            assert!(healed.sequence > invalid.sequence);
            assert!(healed.tail.is_empty());
            assert_eq!(healed.data.unwrap()["gid"], 88);
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn latest_role_isolated_between_sessions_and_unavailable_after_remote_disconnect() {
        let first_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let first_address = first_listener.local_addr().unwrap();
        let second_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let second_address = second_listener.local_addr().unwrap();
        let (release, released) = oneshot::channel();
        let first_server = tokio::spawn(async move {
            let mut stream = accept(first_listener).await;
            let codec = codec();
            read_clock(&mut stream).await;
            let mut frames = server_frame(&codec, 10301, role_values(7, 12));
            frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
            stream.write_all(&frames).await.unwrap();
            released.await.unwrap();
        });
        let second_server = tokio::spawn(async move {
            let mut stream = accept(second_listener).await;
            let codec = codec();
            read_clock(&mut stream).await;
            let mut frames = server_frame(&codec, 10301, role_values(8, 0));
            frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
            stream.write_all(&frames).await.unwrap();
            let mut closed = [0];
            assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let first = Session::connect(first_address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&first, &codec, &cancel).await;
        assert_eq!(first.latest_role().await.unwrap().data.unwrap()["rid"], 7);
        let second = Session::connect(second_address, codec.clone(), &cancel)
            .await
            .unwrap();
        assert!(second.latest_role().await.is_none());
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while first.is_connected() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(first.latest_role().await.is_none());
        assert!(second.latest_role().await.is_none());
        foreground_clock(&second, &codec, &cancel).await;
        let role = second.latest_role().await.unwrap().data.unwrap();
        assert_eq!(role["rid"], 8);
        assert_eq!(role["gid"], 0);
        second.disconnect();
        assert!(second.latest_role().await.is_none());
        first.close().await;
        second.close().await;
        first_server.await.unwrap();
        second_server.await.unwrap();
    }

    #[tokio::test]
    async fn wallet_observations_keep_full_and_individual_currency_sequences_over_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            let codec = codec();
            let stages = [
                (
                    10302,
                    json!({"lev":1,"coin":100,"activity":1,"gold":500,"red_gold":30}),
                ),
                (10305, json!({"assets":[{"label":3,"val":450}]})),
                (
                    10305,
                    json!({"assets":[{"label":1,"val":900},{"label":15,"val":999},{"label":255,"val":100}]}),
                ),
                (
                    10305,
                    json!({"assets":[{"label":3,"val":450},{"label":4,"val":0}]}),
                ),
            ];
            for (command, values) in stages {
                read_clock(&mut stream).await;
                let mut frames = server_frame(&codec, command, values);
                frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
                for chunk in frames.chunks(17) {
                    stream.write_all(chunk).await.unwrap();
                    tokio::task::yield_now().await;
                }
            }
            let mut closed = [0];
            assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        let empty = session.wallet_snapshot().await.unwrap();
        assert!(empty.values().is_none());
        assert!(empty.last_invalidation().is_none());
        let started = std::time::Instant::now();
        foreground_clock(&session, &codec, &cancel).await;
        let full = session.wallet_snapshot().await.unwrap();
        let baseline = full.values().unwrap();
        assert_eq!(full.session_nonce(), empty.session_nonce());
        assert_eq!(baseline.full_baseline().sequence(), 1);
        assert!(baseline.full_baseline().observed_at() >= started);
        assert!(baseline.full_baseline().observed_at() <= std::time::Instant::now());
        assert_eq!(baseline.gold().value(), 500);
        assert_eq!(baseline.red_gold().value(), 30);
        assert_eq!(baseline.gold().observation(), baseline.full_baseline());
        assert_eq!(baseline.red_gold().observation(), baseline.full_baseline());
        foreground_clock(&session, &codec, &cancel).await;
        let partial = session.wallet_snapshot().await.unwrap();
        let values = partial.values().unwrap();
        assert_eq!(values.full_baseline(), baseline.full_baseline());
        assert_eq!(values.gold().value(), 450);
        assert_eq!(values.gold().observation().sequence(), 3);
        assert!(
            values.gold().observation().observed_at() >= baseline.full_baseline().observed_at()
        );
        assert_eq!(values.red_gold(), baseline.red_gold());
        foreground_clock(&session, &codec, &cancel).await;
        assert_eq!(session.wallet_snapshot().await.unwrap(), partial);
        let assets = session.latest_assets().await.unwrap();
        assert_eq!(assets.data.as_ref().unwrap()["coin"], 900);
        assert_eq!(assets.data.as_ref().unwrap()["gold"], 450);
        foreground_clock(&session, &codec, &cancel).await;
        let both = session.wallet_snapshot().await.unwrap();
        let values = both.values().unwrap();
        assert_eq!(values.full_baseline(), baseline.full_baseline());
        assert_eq!(values.gold().value(), 450);
        assert_eq!(values.red_gold().value(), 0);
        assert_eq!(values.gold().observation().sequence(), 7);
        assert_eq!(values.gold().observation(), values.red_gold().observation());
        assert_eq!(both.session_nonce(), empty.session_nonce());
        session.close().await;
        assert!(session.wallet_snapshot().await.is_none());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn wallet_partials_cannot_create_or_restore_baselines_over_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            let codec = codec();
            for (command, values) in [
                (
                    10305,
                    json!({"assets":[{"label":3,"val":500},{"label":4,"val":30}]}),
                ),
                (
                    10302,
                    json!({"lev":1,"coin":100,"activity":1,"gold":500,"red_gold":30}),
                ),
                (
                    10305,
                    json!({"assets":[{"label":3,"val":450},{"label":3,"val":400}]}),
                ),
                (
                    10305,
                    json!({"assets":[{"label":3,"val":450},{"label":4,"val":0}]}),
                ),
                (
                    10302,
                    json!({"lev":1,"coin":100,"activity":1,"gold":400,"red_gold":0}),
                ),
            ] {
                read_clock(&mut stream).await;
                let mut frames = server_frame(&codec, command, values);
                frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
                stream.write_all(&frames).await.unwrap();
            }
            let mut closed = [0];
            assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec.clone(), &cancel)
            .await
            .unwrap();
        foreground_clock(&session, &codec, &cancel).await;
        let missing = session.wallet_snapshot().await.unwrap();
        assert!(missing.values().is_none());
        assert_eq!(
            missing.last_invalidation().unwrap().kind(),
            crate::assets::WalletInvalidationKind::MissingBaseline
        );
        assert!(session.latest_assets().await.is_none());
        foreground_clock(&session, &codec, &cancel).await;
        let baseline = session.wallet_snapshot().await.unwrap();
        assert_eq!(baseline.values().unwrap().full_baseline().sequence(), 3);
        foreground_clock(&session, &codec, &cancel).await;
        let invalid = session.wallet_snapshot().await.unwrap();
        assert!(invalid.values().is_none());
        assert_eq!(
            invalid.last_invalidation().unwrap().kind(),
            crate::assets::WalletInvalidationKind::InvalidUpdate
        );
        assert_eq!(
            invalid
                .last_invalidation()
                .unwrap()
                .observation()
                .sequence(),
            5
        );
        assert!(session.latest_assets().await.unwrap().data.is_none());
        foreground_clock(&session, &codec, &cancel).await;
        assert_eq!(session.wallet_snapshot().await.unwrap(), invalid);
        assert!(session.latest_assets().await.unwrap().data.is_none());
        foreground_clock(&session, &codec, &cancel).await;
        let healed = session.wallet_snapshot().await.unwrap();
        assert_eq!(healed.values().unwrap().full_baseline().sequence(), 9);
        assert_eq!(healed.values().unwrap().gold().value(), 400);
        assert_eq!(healed.values().unwrap().red_gold().value(), 0);
        assert_eq!(healed.last_invalidation(), invalid.last_invalidation());
        assert_eq!(healed.session_nonce(), missing.session_nonce());
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn wallet_snapshots_with_identical_values_are_bound_to_distinct_sessions() {
        let client_codec = codec();
        let cancel = CancellationToken::new();
        let mut sessions = vec![];
        let mut servers = vec![];
        for _ in 0..2 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            servers.push(tokio::spawn(async move {
                let mut stream = accept(listener).await;
                let codec = codec();
                read_clock(&mut stream).await;
                let mut frames = server_frame(
                    &codec,
                    10302,
                    json!({"lev":1,"coin":100,"activity":1,"gold":500,"red_gold":30}),
                );
                frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
                stream.write_all(&frames).await.unwrap();
                let mut closed = [0];
                assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
            }));
            let session = Session::connect(address, client_codec.clone(), &cancel)
                .await
                .unwrap();
            foreground_clock(&session, &client_codec, &cancel).await;
            sessions.push(session);
        }
        let first = sessions[0].wallet_snapshot().await.unwrap();
        let second = sessions[1].wallet_snapshot().await.unwrap();
        assert_ne!(first.session_nonce(), second.session_nonce());
        assert_eq!(
            first.values().unwrap().gold().value(),
            second.values().unwrap().gold().value()
        );
        assert_eq!(
            first.values().unwrap().gold().observation().sequence(),
            second.values().unwrap().gold().observation().sequence()
        );
        sessions[0].close().await;
        assert!(sessions[0].wallet_snapshot().await.is_none());
        assert_eq!(sessions[1].wallet_snapshot().await.unwrap(), second);
        sessions[1].close().await;
        for server in servers {
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn wallet_snapshot_is_local_and_stopped_or_disconnected_sessions_return_none() {
        for remote_disconnect in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (quiet, received_quiet) = oneshot::channel();
            let (release, released) = oneshot::channel();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                let mut byte = [0];
                assert!(
                    tokio::time::timeout(Duration::from_millis(30), stream.read(&mut byte))
                        .await
                        .is_err()
                );
                quiet.send(()).unwrap();
                released.await.unwrap();
                if !remote_disconnect {
                    assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
                }
            });
            let cancel = CancellationToken::new();
            let session = Session::connect(address, codec(), &cancel).await.unwrap();
            let initial = session.wallet_snapshot().await.unwrap();
            assert!(initial.values().is_none());
            assert!(session.latest_role().await.is_none());
            for _ in 0..3 {
                assert_eq!(session.wallet_snapshot().await.unwrap(), initial);
                assert!(session.latest_role().await.is_none());
            }
            received_quiet.await.unwrap();
            release.send(()).unwrap();
            if remote_disconnect {
                tokio::time::timeout(Duration::from_secs(1), async {
                    while session.is_connected() {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
            } else {
                session.disconnect();
            }
            assert!(session.wallet_snapshot().await.is_none());
            assert!(session.latest_role().await.is_none());
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn invalid_asset_frames_fence_balances_even_after_cache_eviction() {
        for (bad_command, trailing) in
            [(10302, true), (10305, true), (10302, false), (10305, false)]
        {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                let codec = codec();
                let encode = |command: u16, value: Value| {
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap()
                };
                for stage in 0..2 {
                    loop {
                        let command = read_wire(&mut stream).await.0;
                        if command == 1199 {
                            break;
                        }
                        assert_eq!(command, 1197);
                    }
                    let mut frames = codec::frame(
                        10302,
                        &encode(
                            10302,
                            json!({"lev":1,"coin":if stage==0 {100}else{900},"activity":1}),
                        ),
                    )
                    .unwrap();
                    if stage == 0 {
                        let body = if trailing {
                            let mut body = if bad_command == 10302 {
                                encode(10302, json!({"lev":1,"coin":200,"activity":1}))
                            } else {
                                encode(10305, json!({"assets":[{"label":1,"val":200}]}))
                            };
                            body.push(99);
                            body
                        } else {
                            vec![1]
                        };
                        frames.extend(codec::frame(bad_command, &body).unwrap());
                        for _ in 0..140 {
                            frames.extend(codec::frame(12741, &[]).unwrap());
                        }
                        frames.extend(
                            codec::frame(
                                10305,
                                &encode(10305, json!({"assets":[{"label":1,"val":400}]})),
                            )
                            .unwrap(),
                        );
                    }
                    frames.extend(codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
                    stream.write_all(&frames).await.unwrap();
                }
                let mut closed = [0];
                assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
            });
            let codec = codec();
            let cancel = CancellationToken::new();
            let session = Session::connect(addr, codec.clone(), &cancel)
                .await
                .unwrap();
            let spec = RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(2),
            };
            session
                .request(&codec, spec, &json!({}), &cancel)
                .await
                .unwrap();
            let invalid = session.latest_assets().await.unwrap();
            assert!(invalid.data.is_none());
            assert!(invalid.sequence > 140);
            assert!(session.cached().await.iter().all(|row| row.tail.is_empty()));
            let wallet_invalid = session.wallet_snapshot().await.unwrap();
            assert!(wallet_invalid.values().is_none());
            assert_eq!(
                wallet_invalid
                    .last_invalidation()
                    .unwrap()
                    .observation()
                    .sequence(),
                2
            );
            session
                .request(&codec, spec, &json!({}), &cancel)
                .await
                .unwrap();
            let restored = session.latest_assets().await.unwrap();
            assert_eq!(restored.data.unwrap()["coin"], 900);
            assert!(restored.sequence > invalid.sequence);
            let wallet_healed = session.wallet_snapshot().await.unwrap();
            assert_eq!(
                wallet_healed.session_nonce(),
                wallet_invalid.session_nonce()
            );
            assert_eq!(
                wallet_healed.values().unwrap().full_baseline().sequence(),
                restored.sequence
            );
            assert_eq!(
                wallet_healed.last_invalidation(),
                wallet_invalid.last_invalidation()
            );
            session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn fragmented_and_coalesced_frames_preserve_pushes_and_tails() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            assert_eq!(read_wire(&mut stream).await.0, 10300);
            let mut bytes = codec::frame(12741, &[]).unwrap();
            bytes.extend(codec::frame(1199, &[0, 0, 0, 42, 99]).unwrap());
            for chunk in bytes.chunks(3) {
                stream.write_all(chunk).await.unwrap();
                tokio::task::yield_now().await;
            }
            let _ = stream.read_u8().await;
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(addr, codec.clone(), &cancel)
            .await
            .unwrap();
        let reply = session
            .request(
                &codec,
                RequestSpec {
                    command: 10300,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(2),
                },
                &json!({}),
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(reply.data.as_ref().unwrap()["time"], 42);
        assert_eq!(&*reply.tail, &[99]);
        let cache = session.cached().await;
        assert_eq!(
            cache.iter().map(|p| p.command).collect::<Vec<_>>(),
            vec![12741, 1199]
        );
        session.disconnect();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn heartbeat_reply_cannot_satisfy_a_later_foreground_clock_request() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (seen, receive) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            assert_eq!(read_wire(&mut stream).await.0, 1197);
            assert_eq!(read_wire(&mut stream).await.0, 1199);
            seen.send(()).unwrap();
            assert!(
                tokio::time::timeout(Duration::from_millis(30), stream.read_u8())
                    .await
                    .is_err()
            );
            stream
                .write_all(&codec::frame(1199, &111u32.to_be_bytes()).unwrap())
                .await
                .unwrap();
            assert_eq!(read_wire(&mut stream).await.0, 1197);
            assert_eq!(read_wire(&mut stream).await.0, 1199);
            stream
                .write_all(&codec::frame(1199, &222u32.to_be_bytes()).unwrap())
                .await
                .unwrap();
            let mut closed = [0];
            assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect_with_heartbeat(
            address,
            codec.clone(),
            &cancel,
            Duration::from_millis(20),
        )
        .await
        .unwrap();
        receive.await.unwrap();
        let result = session
            .request(
                &codec,
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(2),
                },
                &json!({}),
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(result.data.unwrap()["time"], 222);
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn eof_after_mutation_is_unknown_and_never_replayed() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            assert_eq!(read_wire(&mut stream).await.0, 1197);
            assert_eq!(read_wire(&mut stream).await.0, 10102);
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(addr, codec.clone(), &cancel)
            .await
            .unwrap();
        let error = session
            .request(
                &codec,
                RequestSpec {
                    command: 10102,
                    expected: 10102,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(2),
                },
                &json!({"rid":1,"srv_id":"ns_300"}),
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::after(Cause::Disconnected, Effect::Mutation));
        assert!(!session.is_connected());
        assert_eq!(
            session
                .request(
                    &codec,
                    RequestSpec {
                        command: 10300,
                        expected: 10302,
                        effect: Effect::ReadOnly,
                        timeout: Duration::from_secs(1)
                    },
                    &json!({}),
                    &cancel
                )
                .await
                .unwrap_err()
                .outcome,
            Outcome::NotSent
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn timeout_closes_connection_so_late_reply_cannot_satisfy_next_request() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            read_wire(&mut stream).await;
            assert_eq!(
                stream.read_u8().await.unwrap_err().kind(),
                std::io::ErrorKind::UnexpectedEof
            );
        });
        let codec = codec();
        let cancel = CancellationToken::new();
        let session = Session::connect(addr, codec.clone(), &cancel)
            .await
            .unwrap();
        let error = session
            .request(
                &codec,
                RequestSpec {
                    command: 10300,
                    expected: 10302,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_millis(80),
                },
                &json!({}),
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::after(Cause::Timeout, Effect::ReadOnly));
        assert!(!session.is_connected());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn malformed_known_response_and_oversized_header_disconnect() {
        for body in [
            codec::frame(1199, &[0]).unwrap(),
            (MAX_BODY as u32 + 3).to_be_bytes().to_vec(),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                read_wire(&mut stream).await;
                stream.write_all(&body).await.unwrap();
                let _ = stream.read_u8().await;
            });
            let codec = codec();
            let cancel = CancellationToken::new();
            let session = Session::connect(addr, codec.clone(), &cancel)
                .await
                .unwrap();
            assert_eq!(
                session
                    .request(
                        &codec,
                        RequestSpec {
                            command: 10300,
                            expected: 1199,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(2)
                        },
                        &json!({}),
                        &cancel
                    )
                    .await
                    .unwrap_err()
                    .cause,
                Cause::InvalidPacket
            );
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn cancelling_active_request_invalidates_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            read_wire(&mut stream).await;
            remote_cancel.cancel();
            let _ = stream.read_u8().await;
        });
        let codec = codec();
        let session = Session::connect(addr, codec.clone(), &cancel)
            .await
            .unwrap();
        let error = session
            .request(
                &codec,
                RequestSpec {
                    command: 10300,
                    expected: 10302,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(2),
                },
                &json!({}),
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(error.cause, Cause::Cancelled);
        assert!(!session.is_connected());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn explicit_close_waits_for_peer_write_shutdown_before_next_owner() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            assert!(stream.read_u8().await.is_err());
        });
        let session = Session::connect(address, codec(), &CancellationToken::new())
            .await
            .unwrap();
        session.close().await;
        assert!(!session.is_connected());
        server.await.unwrap();
    }
    fn bag_reply(command: u16, items: Value) -> Vec<u8> {
        let value = if command <= 10503 {
            json!({"volume":999,"open_times":0,"item_list":items})
        } else {
            json!({"item_list":items})
        };
        let codec = codec();
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
        )
        .unwrap()
    }
    #[tokio::test]
    async fn bag_collection_waits_for_delayed_fragments_and_survives_diagnostic_cache_eviction() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            for (command, supplement, first) in [(10500, 10504, 1), (10501, 10505, 3)] {
                assert_eq!(read_wire(&mut stream).await.0, 1197);
                assert_eq!(read_wire(&mut stream).await.0, command);
                let mut bytes = bag_reply(
                    command,
                    json!([{"id":first,"base_id":72005,"quantity":910}]),
                );
                for _ in 0..140 {
                    bytes.extend(codec::frame(12741, &[0, 0]).unwrap());
                }
                stream.write_all(&bytes).await.unwrap();
                tokio::time::sleep(Duration::from_millis(80)).await;
                let bytes = bag_reply(
                    supplement,
                    json!([{"id":first+1,"base_id":216001,"quantity":15}]),
                );
                stream.write_all(&bytes[..9]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
                stream.write_all(&bytes[9..]).await.unwrap();
            }
            assert!(stream.read_u8().await.is_err());
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(address, codec(), &cancel).await.unwrap();
        for command in [10500, 10501] {
            let packets = session.bag_page(command, &cancel).await.unwrap();
            assert_eq!(packets.len(), 2);
            assert_eq!(packets[0].command, command);
            assert_eq!(
                packets[1].data.as_ref().unwrap()["item_list"][0]["quantity"],
                15
            );
            assert!(!session
                .cached()
                .await
                .iter()
                .any(|packet| packet.sequence == packets[0].sequence));
        }
        session.close().await;
        server.await.unwrap();
    }
    #[tokio::test]
    async fn bad_or_partial_bag_windows_close_instead_of_publishing_base_only() {
        for fault in [
            "earlySupplement",
            "duplicateBase",
            "partialTcp",
            "trailing",
            "eof",
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let mut stream = accept(listener).await;
                assert_eq!(read_wire(&mut stream).await.0, 1197);
                assert_eq!(read_wire(&mut stream).await.0, 10500);
                let mut base = bag_reply(10500, json!([]));
                match fault {
                    "earlySupplement" => {
                        base = bag_reply(10504, json!([]));
                    }
                    "duplicateBase" => {
                        base.extend(bag_reply(10500, json!([])));
                    }
                    "partialTcp" => {
                        base.extend(&bag_reply(10504, json!([]))[..5]);
                    }
                    "trailing" => {
                        let size = u32::from_be_bytes(base[..4].try_into().unwrap()) + 1;
                        base[..4].copy_from_slice(&size.to_be_bytes());
                        base.push(1);
                    }
                    "eof" => return,
                    _ => unreachable!(),
                }
                stream.write_all(&base).await.unwrap();
                assert!(stream.read_u8().await.is_err());
            });
            let cancel = CancellationToken::new();
            let session = Session::connect(address, codec(), &cancel).await.unwrap();
            let error = session.bag_page(10500, &cancel).await.unwrap_err();
            assert_eq!(error.outcome, Outcome::UnconfirmedRead);
            session.close().await;
            server.await.unwrap();
        }
    }
    #[tokio::test]
    async fn cancelled_bag_collection_does_not_continue_to_another_page() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let mut stream = accept(listener).await;
            assert_eq!(read_wire(&mut stream).await.0, 1197);
            assert_eq!(read_wire(&mut stream).await.0, 10500);
            server_cancel.cancel();
            assert!(stream.read_u8().await.is_err());
        });
        let session = Session::connect(address, codec(), &cancel).await.unwrap();
        let error = session.bag_page(10500, &cancel).await.unwrap_err();
        assert_eq!(error.cause, Cause::Cancelled);
        assert!(session.bag_page(10501, &cancel).await.is_err());
        session.close().await;
        server.await.unwrap();
    }
