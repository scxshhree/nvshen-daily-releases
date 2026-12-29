use super::*;

const NOW: u32 = 1793621877;

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}

async fn read_clock(peer: &mut TcpStream) {
    let size = peer.read_u32().await.unwrap();
    assert_eq!(peer.read_u16().await.unwrap(), 1197);
    let mut signature = vec![0; size as usize - 2];
    peer.read_exact(&mut signature).await.unwrap();
    assert_eq!(signature.len(), 44);
    assert_eq!(peer.read_u32().await.unwrap(), 2);
    assert_eq!(peer.read_u16().await.unwrap(), 1199);
}

async fn eof(peer: &mut TcpStream) {
    let mut bytes = [0];
    assert_eq!(
        peer.read(&mut bytes).await.unwrap(),
        0,
        "unexpected second request"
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

#[tokio::test]
async fn resource_clock109_split_native_input_is_completed_without_requery(){
    for purpose in [NativeClockUse::Observation, NativeClockUse::MutationPreparation] {
        let (session,mut actor,mut peer,_,_)=close_diagnostic_tests::seeded_actor().await;
        let clock=frame(1199,json!({"time":NOW}));
        actor.buffer.extend_from_slice(&clock[..3]);
        let first_sequence=actor.sequence;
        let cancel=CancellationToken::new();
        assert_eq!(actor.observe_native_clock_for(&cancel,purpose).await.unwrap_err(),Error::before(Cause::ScopeChanged));
        let caller=async{
            let native=match purpose {
                NativeClockUse::Observation => session.observe_resource_clock(&cancel).await,
                _ => session.observe_daily_preparation_clock(&cancel).await,
            }.unwrap();
            assert_eq!(native.sequence(),first_sequence+1);
            assert_eq!(native.server_time_for(&session,purpose).unwrap(),i64::from(NOW));
            session.close().await;
        };
        let server=async{
            tokio::time::sleep(Duration::from_millis(20)).await;
            peer.write_all(&clock[3..5]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            peer.write_all(&clock[5..]).await.unwrap();eof(&mut peer).await;
        };
        tokio::join!(actor.run(),caller,server);
        assert_eq!(session.close_diagnostic().unwrap().writes_started,0);
    }
}

#[tokio::test]
async fn daily_preparation_clock_refreshes_without_reusing_an_observation_only_sample() {
    let (session, mut actor, mut peer, _, _)=close_diagnostic_tests::seeded_actor().await;
    actor.native_clock.as_mut().unwrap().age_for_test(Duration::from_secs(9));
    let push=codec::frame(64000,&[]).unwrap();
    actor.buffer.extend_from_slice(&push[..3]);
    let cancel=CancellationToken::new();
    let caller=async {
        let clock=session.observe_daily_preparation_clock(&cancel).await.unwrap();
        assert_eq!(clock.server_time_for(&session,NativeClockUse::MutationPreparation).unwrap(),i64::from(NOW+9));
        session.close().await;
    };
    let server=async{
        tokio::time::sleep(Duration::from_millis(20)).await;
        peer.write_all(&push[3..]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(1),read_clock(&mut peer)).await.unwrap();
        peer.write_all(&frame(1199,json!({"time":NOW+9}))).await.unwrap();
        eof(&mut peer).await;
    };
    tokio::join!(actor.run(),caller,server);
}

#[tokio::test]
async fn resource_clock109_timeout_cancel_and_second_partial_never_send(){
    for case in ["timeout","cancel","next-frame"]{
        let (session,mut actor,mut peer,_,_)=close_diagnostic_tests::seeded_actor().await;
        let packet=frame(1199,json!({"time":NOW}));actor.buffer.extend_from_slice(&packet[..3]);
        let cancel=CancellationToken::new();let initial=actor.sequence;
        let peer_action=async{
            tokio::time::sleep(Duration::from_millis(20)).await;
            match case{
                "cancel"=>cancel.cancel(),
                "next-frame"=>{let mut rest=packet[3..].to_vec();rest.extend_from_slice(&packet[..2]);peer.write_all(&rest).await.unwrap();}
                _=>{}
            }
        };
        let observe=actor.observe_bounded_clock_native(&cancel,NativeClockUse::MutationPreparation);
        let (result,())=tokio::join!(observe,peer_action);
        let cause=match case{"cancel"=>Cause::Cancelled,"next-frame"=>Cause::ScopeChanged,_=>Cause::Timeout};
        assert_eq!(result.unwrap_err(),Error::before(cause),"{case}");
        assert_eq!(actor.sequence,initial+u64::from(case=="next-frame"));
        finish(session,actor,peer).await;
    }
}

#[tokio::test]
async fn resource_clock109_partial_continuation_preserves_single_drain_frame_budget(){
    let (session,mut actor,mut peer,_,_)=close_diagnostic_tests::seeded_actor().await;
    let packet=codec::frame(64000,&[]).unwrap();
    for _ in 1..GUARD_FRAME_BUDGET{actor.buffer.extend_from_slice(&packet);}
    actor.buffer.extend_from_slice(&packet[..3]);
    let cancel=CancellationToken::new();let initial=actor.sequence;
    let server=async{tokio::time::sleep(Duration::from_millis(20)).await;peer.write_all(&packet[3..]).await.unwrap();};
    let(result,())=tokio::join!(actor.observe_bounded_clock_native(&cancel,NativeClockUse::Observation),server);
    assert_eq!(result.unwrap_err(),Error::before(Cause::ScopeChanged));
    assert_eq!(actor.sequence-initial,GUARD_FRAME_BUDGET as u64);
    finish(session,actor,peer).await;
}

#[tokio::test]
async fn resource_clock109_stale_observation_sends_once_and_does_not_retry_a_partial_reply_tail(){
    let (session,mut actor,mut peer,_,_)=close_diagnostic_tests::seeded_actor().await;
    actor.native_clock.as_mut().unwrap().age_for_test(Duration::from_secs(11));
    let first=codec::frame(64000,&[]).unwrap();actor.buffer.extend_from_slice(&first[..3]);
    let cancel=CancellationToken::new();
    let server=async{
        tokio::time::sleep(Duration::from_millis(20)).await;
        peer.write_all(&first[3..]).await.unwrap();read_clock(&mut peer).await;
        let mut reply=frame(1199,json!({"time":NOW+11}));reply.extend_from_slice(&first[..3]);
        peer.write_all(&reply).await.unwrap();
    };
    let(result,())=tokio::join!(actor.observe_bounded_clock_native(&cancel,NativeClockUse::Observation),server);
    assert_eq!(result.unwrap_err(),Error::after(Cause::ScopeChanged,Effect::ReadOnly));
    finish(session,actor,peer).await;
}

#[tokio::test]
async fn native_clock_recent_login_and_clock_samples_keep_their_original_provenance() {
    for login in [false, true] {
        let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        if login {
            actor.buffer = frame(10102, json!({"code":1,"timestamp":NOW}));
        }
        let cancel = CancellationToken::new();
        let first = actor.observe_native_clock(&cancel).await.unwrap();
        let sequence = first.sequence();
        for _ in 0..32 {
            let current = actor.observe_native_clock(&cancel).await.unwrap();
            assert_eq!(current.sequence(), sequence);
            assert_eq!(current.server_time(&session).unwrap(), i64::from(NOW));
        }
        assert_eq!(actor.index, 0);
        assert_eq!(sequence, if login { 3 } else { 2 });
        assert!(actor.buffer.is_empty());
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn native_clock_expired_sample_refreshes_once_for_all_queued_observers() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor
        .native_clock
        .as_mut()
        .unwrap()
        .age_for_test(Duration::from_secs(11));
    let original_sequence = actor.sequence;
    let cancel = CancellationToken::new();
    let mut replies = vec![];
    for _ in 0..12 {
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::ObserveClock {
                cancel: cancel.clone(),
                reply,
            })
            .await
            .unwrap();
        replies.push(receive);
    }
    let server = tokio::spawn(async move {
        read_clock(&mut peer).await;
        peer.write_all(&frame(1199, json!({"time":NOW+11})))
            .await
            .unwrap();
        eof(&mut peer).await;
    });
    let actor_task = tokio::spawn(actor.run());
    for reply in replies {
        let observation = reply.await.unwrap().unwrap();
        assert_eq!(observation.sequence(), original_sequence + 1);
        assert_eq!(
            observation.server_time(&session).unwrap(),
            i64::from(NOW + 11)
        );
    }
    session.close().await;
    let diagnostic = session.close_diagnostic().unwrap();
    assert_eq!(diagnostic.foreground_clocks_started, 1);
    assert_eq!(diagnostic.heartbeat_clocks_started, 0);
    assert_eq!(diagnostic.writes_started, 2);
    actor_task.await.unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn native_clock_ten_second_boundary_expires_observation_and_both_guard_checks() {
    let (session, mut actor, peer, scope, guard) = close_diagnostic_tests::seeded_actor().await;
    let observation = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let mut expired = observation.clone();
    expired.age_for_test(Duration::from_secs(10));
    assert_eq!(expired.server_time(&session), Err(Cause::ScopeChanged));
    actor
        .native_clock
        .as_mut()
        .unwrap()
        .age_for_test(Duration::from_secs(10));
    assert!(!actor.native_clock.as_ref().unwrap().recent());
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
    assert_eq!(
        guard
            .recheck(
                &actor.codec,
                actor.session_nonce,
                actor.latest_role.as_ref(),
                actor.native_clock.as_ref(),
                0,
            )
            .err(),
        Some(Cause::ScopeChanged)
    );
    assert!(guard.wire_assets().is_none());
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn native_clock_malformed_latest_sample_never_heals_itself_or_reuses_an_older_time() {
    for invalid in [
        codec::frame(1199, &[0]).unwrap(),
        codec::frame(1199, &[106, 233, 95, 245, 99]).unwrap(),
        frame(1199, json!({"time":0})),
        frame(10102, json!({"code":0,"timestamp":NOW})),
    ] {
        let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        let original = actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap();
        actor.buffer = invalid;
        let error = actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        assert_eq!(actor.index, 0);
        assert!(!actor.native_clock.as_ref().unwrap().valid());
        assert_eq!(original.server_time(&session), Err(Cause::ScopeChanged));
        assert!(session.close_diagnostic().is_none());
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn native_clock_later_native_sequences_invalidate_issued_observations_even_when_valid() {
    for next in [NOW - 1, NOW, NOW + 1] {
        let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        let original = actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap();
        actor.buffer = frame(1199, json!({"time":next}));
        let latest = actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(original.server_time(&session), Err(Cause::ScopeChanged));
        assert_eq!(latest.sequence(), original.sequence() + 1);
        assert_eq!(latest.server_time(&session).unwrap(), i64::from(next));
        assert_eq!(actor.index, 0);
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn native_clock_refresh_checks_coalesced_reply_tail_before_publishing_an_observation() {
    for fault in ["bad", "zero", "trailing", "partial", "notice"] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor
            .native_clock
            .as_mut()
            .unwrap()
            .age_for_test(Duration::from_secs(11));
        let server = tokio::spawn(async move {
            read_clock(&mut peer).await;
            let mut bytes = frame(1199, json!({"time":NOW+11}));
            bytes.extend(match fault {
                "bad" => codec::frame(1199, &[0]).unwrap(),
                "zero" => frame(1199, json!({"time":0})),
                "trailing" => {
                    let mut body = (NOW + 11).to_be_bytes().to_vec();
                    body.push(7);
                    codec::frame(1199, &body).unwrap()
                }
                "partial" => frame(1199, json!({"time":NOW+11}))[..3].to_vec(),
                "notice" => frame(10310, json!({"is_show":1,"msg":"fixture-close"})),
                _ => unreachable!(),
            });
            peer.write_all(&bytes).await.unwrap();
            eof(&mut peer).await;
        });
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::ObserveClock {
                cancel: CancellationToken::new(),
                reply,
            })
            .await
            .unwrap();
        let actor_task = tokio::spawn(actor.run());
        let error = receive.await.unwrap().unwrap_err();
        assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
        let first = session.close_diagnostic().unwrap();
        assert_eq!(first.outcome, Some("unconfirmedRead"), "{fault}");
        assert_eq!(first.writes_started, 2, "{fault}");
        if fault == "notice" {
            assert_eq!(first.reason, CloseReason::ServerClosed);
        }
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
        actor_task.await.unwrap();
        server.await.unwrap();
    }
}

#[tokio::test]
async fn native_clock_partial_input_refuses_without_discarding_bytes_and_can_complete_later() {
    let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let fresh = frame(1199, json!({"time":NOW+1}));
    actor.buffer = fresh[..3].to_vec();
    assert_eq!(
        actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap_err(),
        Error::before(Cause::ScopeChanged)
    );
    assert_eq!(actor.buffer, fresh[..3]);
    assert_eq!(actor.index, 0);
    actor.buffer.extend(&fresh[3..]);
    let observation = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(observation.sequence(), 3);
    assert_eq!(
        observation.server_time(&session).unwrap(),
        i64::from(NOW + 1)
    );
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn native_clock_buffered_close_and_ready_eof_are_prewire_with_first_cause() {
    for notice in [false, true] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        if notice {
            actor.buffer = frame(10310, json!({"is_show":1,"msg":"fixture-close"}));
        } else {
            peer.shutdown().await.unwrap();
            actor.stream.readable().await.unwrap();
        }
        let error = actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::Disconnected));
        assert_eq!(actor.index, 0);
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
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn native_clock_active_refresh_faults_keep_unconfirmed_reads_without_replay() {
    for fault in ["eof", "cancel", "timeout", "bad"] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor
            .native_clock
            .as_mut()
            .unwrap()
            .age_for_test(Duration::from_secs(11));
        let cancel = CancellationToken::new();
        let remote = cancel.clone();
        let server = tokio::spawn(async move {
            read_clock(&mut peer).await;
            match fault {
                "eof" => {
                    peer.shutdown().await.unwrap();
                }
                "cancel" => remote.cancel(),
                "bad" => peer
                    .write_all(&codec::frame(1199, &[0]).unwrap())
                    .await
                    .unwrap(),
                "timeout" => {}
                _ => unreachable!(),
            }
            eof(&mut peer).await;
        });
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::ObserveClock { cancel, reply })
            .await
            .unwrap();
        let actor_task = tokio::spawn(actor.run());
        let error = receive.await.unwrap().unwrap_err();
        assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
        let first = session.close_diagnostic().unwrap();
        assert_eq!(first.writes_started, 2);
        assert_eq!(first.outcome, Some("unconfirmedRead"));
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
        actor_task.await.unwrap();
        server.await.unwrap();
    }
}

#[tokio::test]
async fn native_clock_observer_queued_behind_real_heartbeat_uses_its_reply_without_another_query() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor
        .native_clock
        .as_mut()
        .unwrap()
        .age_for_test(Duration::from_secs(11));
    actor.last_io -= Duration::from_secs(11);
    let (ready, observed) = oneshot::channel();
    let (release, released) = oneshot::channel();
    let server = tokio::spawn(async move {
        read_clock(&mut peer).await;
        ready.send(()).unwrap();
        released.await.unwrap();
        peer.write_all(&frame(1199, json!({"time":NOW+11})))
            .await
            .unwrap();
        eof(&mut peer).await;
    });
    let actor_task = tokio::spawn(actor.run());
    observed.await.unwrap();
    let (reply, receive) = oneshot::channel();
    session
        .messages
        .send(Message::ObserveClock {
            cancel: CancellationToken::new(),
            reply,
        })
        .await
        .unwrap();
    release.send(()).unwrap();
    let time = receive.await.unwrap().unwrap();
    assert_eq!(time.server_time(&session).unwrap(), i64::from(NOW + 11));
    session.close().await;
    let diagnostic = session.close_diagnostic().unwrap();
    assert_eq!(diagnostic.foreground_clocks_started, 0);
    assert_eq!(diagnostic.heartbeat_clocks_started, 1);
    assert_eq!(diagnostic.writes_started, 2);
    actor_task.await.unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn native_clock_observation_is_bound_to_its_live_session_not_just_equal_time() {
    let (first, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let (second, other_actor, other_peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let observation = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(observation.server_time(&second), Err(Cause::ScopeChanged));
    assert_eq!(observation.server_time(&first).unwrap(), i64::from(NOW));
    finish(first, actor, peer).await;
    finish(second, other_actor, other_peer).await;
}

#[tokio::test]
async fn native_clock_pre_cancel_never_refreshes_or_closes_the_usable_connection() {
    let (session, actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        session.observe_clock(&cancel).await.unwrap_err(),
        Error::before(Cause::Cancelled)
    );
    assert!(session.is_connected());
    assert!(session.close_diagnostic().is_none());
    assert_eq!(actor.index, 0);
    finish(session, actor, peer).await;
}

#[tokio::test]
async fn native_clock_resources_recheck_the_original_role_and_day_after_a_real_actor_queue_wait() {
    for fault in ["role", "day", "invalid", "cancel", "age"] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        let role = crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let mut role_data = actor.latest_role.as_ref().unwrap().data.clone().unwrap();
        let mut bytes = frame(10302, json!({"lev":80,"coin":111,"activity":1}));
        let packet = take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence)
            .unwrap()
            .unwrap();
        actor.remember(packet).unwrap();
        let (forward, receive) = mpsc::channel(16);
        let mut pending = std::mem::replace(&mut actor.receiver, receive);
        let stopped = session.stop.clone();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let proxy = tokio::spawn(async move {
            let mut waited = false;
            loop {
                let message = tokio::select! {
                    biased;
                    _ = stopped.cancelled() => break,
                    message = pending.recv() => message.unwrap(),
                };
                if matches!(&message, Message::LatestAssets(_)) {
                    assert!(!waited);
                    waited = true;
                    if fault == "age" {
                        let due = Instant::now() + Duration::from_millis(11100);
                        read_clock(&mut peer).await;
                        peer.write_all(&frame(1199, json!({"time":NOW+11})))
                            .await
                            .unwrap();
                        tokio::time::sleep_until(due).await;
                    } else if fault == "cancel" {
                        remote_cancel.cancel();
                    } else {
                        let bytes = match fault {
                            "role" => {
                                role_data["rid"] = json!(8);
                                frame(10301, role_data.clone())
                            }
                            "day" => frame(1199, json!({"time":NOW+86400})),
                            "invalid" => frame(1199, json!({"time":0})),
                            _ => unreachable!(),
                        };
                        peer.write_all(&bytes).await.unwrap();
                        tokio::time::timeout(Duration::from_secs(1), async {
                            loop {
                                let (reply, receive) = oneshot::channel();
                                forward.send(Message::Cached(reply)).await.unwrap();
                                if receive
                                    .await
                                    .unwrap()
                                    .iter()
                                    .any(|packet| packet.sequence > 3)
                                {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(1)).await;
                            }
                        })
                        .await
                        .expect("queued native update was not observed");
                        let (reply, receive) = oneshot::channel();
                        forward
                            .send(Message::ObserveClock {
                                cancel: CancellationToken::new(),
                                reply,
                            })
                            .await
                            .unwrap();
                        let observation = receive.await.unwrap();
                        if fault == "invalid" {
                            assert_eq!(
                                observation.unwrap_err(),
                                Error::before(Cause::ScopeChanged)
                            );
                        } else {
                            observation.unwrap();
                        }
                    }
                }
                forward.send(message).await.unwrap();
            }
            assert!(waited);
            eof(&mut peer).await;
        });
        let actor_task = tokio::spawn(actor.run());
        let result = crate::tasks::resources(&session, role, 9, &cancel).await;
        if fault == "age" {
            let resources = result.unwrap();
            assert_eq!(resources.assets["coin"], 111);
            assert!(resources.server_time >= NOW + 11);
            assert!(resources.query_sequence > resources.sequence);
        } else {
            assert!(result.is_err(), "{fault}");
        }
        session.close().await;
        actor_task.await.unwrap();
        proxy.await.unwrap();
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started, 0, "{fault}");
        assert_eq!(
            diagnostic.heartbeat_clocks_started,
            u64::from(fault == "age"),
            "{fault}"
        );
        assert_eq!(
            diagnostic.writes_started,
            if fault == "age" { 2 } else { 0 },
            "{fault}"
        );
    }
}

#[tokio::test]
async fn native_clock_final_response_delay_keeps_original_day_role_and_native_generation() {
    for gift_code in [false, true] {
        for fault in ["sameDay", "midnight", "role", "native", "cancel"] {
            let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
            let role = crate::login::gateway::Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Fixture".into(),
                level: 80,
            };
            let mut role_data = actor.latest_role.as_ref().unwrap().data.clone().unwrap();
            let time = if fault == "midnight" {
                ((NOW + 28800) / 86400 + 1) * 86400 - 28800 - 1
            } else {
                NOW
            };
            let mut bytes = frame(10302, json!({"lev":80,"coin":111,"activity":1}));
            bytes.extend(frame(1199, json!({"time":time})));
            while let Some(packet) =
                take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence).unwrap()
            {
                actor.remember(packet).unwrap();
            }
            let (forward, receive) = mpsc::channel(16);
            let mut pending = std::mem::replace(&mut actor.receiver, receive);
            let stopped = session.stop.clone();
            let native_sequence = session.clock_sequence.clone();
            let role_sequence = session.role_sequence.clone();
            let cancel = CancellationToken::new();
            let remote_cancel = cancel.clone();
            let proxy = tokio::spawn(async move {
                let mut guards = 0;
                let mut held_final = false;
                loop {
                    let message = tokio::select! {
                        biased;
                        _ = stopped.cancelled() => break,
                        message = pending.recv() => message.unwrap(),
                    };
                    let Message::PrepareGuard {
                        scope,
                        constraints,
                        cancel,
                        reply,
                    } = message
                    else {
                        forward.send(message).await.unwrap();
                        continue;
                    };
                    guards += 1;
                    let (actor_reply, receive) = oneshot::channel();
                    forward
                        .send(Message::PrepareGuard {
                            scope,
                            constraints,
                            cancel,
                            reply: actor_reply,
                        })
                        .await
                        .unwrap();
                    let result = receive.await.unwrap();
                    if guards == if gift_code { 1 } else { 2 } {
                        assert!(!held_final);
                        assert!(result.is_ok());
                        held_final = true;
                        if ["sameDay", "midnight"].contains(&fault) {
                            tokio::time::sleep(Duration::from_millis(2100)).await;
                        } else if fault == "cancel" {
                            remote_cancel.cancel();
                        } else {
                            let (generation, bytes) = if fault == "role" {
                                role_data["rid"] = json!(8);
                                (&role_sequence, frame(10301, role_data.clone()))
                            } else {
                                (&native_sequence, frame(1199, json!({"time":0})))
                            };
                            let previous = generation.load(Ordering::SeqCst);
                            peer.write_all(&bytes).await.unwrap();
                            tokio::time::timeout(Duration::from_secs(1), async {
                                while generation.load(Ordering::SeqCst) == previous {
                                    tokio::time::sleep(Duration::from_millis(1)).await;
                                }
                            })
                            .await
                            .expect("post-check native change was not observed");
                        }
                    }
                    let _ = reply.send(result);
                }
                assert!(held_final);
                eof(&mut peer).await;
            });
            let gift_scope = if gift_code {
                let clock = actor.observe_native_clock(&cancel).await.unwrap();
                Some(RunScope::from_native(&session, &role, i64::from(time), &clock).unwrap())
            } else {
                None
            };
            let actor_task = tokio::spawn(actor.run());
            let result = if gift_code {
                crate::receipts::gift_codes::Scope::capture(
                    &session,
                    &role,
                    &"b".repeat(64),
                    gift_scope.unwrap(),
                    &cancel,
                )
                .await
                .map(|_| ())
            } else {
                crate::tasks::resources(&session, role, 9, &cancel)
                    .await
                    .map(|resources| {
                        assert!(resources.server_time >= time + 2);
                    })
            };
            assert_eq!(
                result.is_ok(),
                fault == "sameDay",
                "gift={gift_code}/{fault}:{result:?}"
            );
            session.close().await;
            actor_task.await.unwrap();
            proxy.await.unwrap();
            let diagnostic = session.close_diagnostic().unwrap();
            assert_eq!(diagnostic.writes_started, 0);
            assert_eq!(diagnostic.foreground_clocks_started, 0);
            assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        }
    }
}

#[tokio::test]
async fn native_clock_issued_observation_is_invalid_after_processed_close_or_eof() {
    for notice in [false, true] {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        let observation = actor
            .observe_native_clock(&CancellationToken::new())
            .await
            .unwrap();
        let actor_task = tokio::spawn(actor.run());
        if notice {
            peer.write_all(&frame(10310, json!({"is_show":1,"msg":"fixture-close"})))
                .await
                .unwrap();
        } else {
            peer.shutdown().await.unwrap();
        }
        tokio::time::timeout(Duration::from_secs(1), async {
            while session.is_connected() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(observation.server_time(&session), Err(Cause::ScopeChanged));
        let first = session.close_diagnostic().unwrap();
        assert_eq!(
            first.reason,
            if notice {
                CloseReason::ServerClosed
            } else {
                CloseReason::PeerEof
            }
        );
        assert_eq!(first.writes_started, 0);
        session.close().await;
        assert_eq!(session.close_diagnostic(), Some(first));
        actor_task.await.unwrap();
        eof(&mut peer).await;
    }
}

#[tokio::test]
async fn native_clock_publication_retains_floor_phase_for_day_and_absolute_expiry() {
    for fault in ["sameDay", "midnight", "expiry"] {
        let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        let base = if fault == "midnight" {
            ((NOW + 28800) / 86400 + 1) * 86400 - 28800 - 2
        } else {
            NOW
        };
        actor.buffer = frame(1199, json!({"time":base}));
        let cancel = CancellationToken::new();
        actor.observe_native_clock(&cancel).await.unwrap();
        let role = crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let scope = RunScope::new(&session, &role, i64::from(base)).unwrap();
        let mut bounds = Constraints::role_day();
        if fault == "expiry" {
            bounds.bound_absolute_expiry(base + 2).unwrap();
        }
        scope
            .check(
                &actor.codec,
                actor.session_nonce,
                actor.latest_role.as_ref(),
                actor.native_clock.as_ref(),
                0,
                &bounds,
            )
            .unwrap();
        // Advance only the retained floor origin to model an integral phase-lagged sample.
        scope.age_floor_for_test(Duration::from_millis(1500));
        actor.buffer = frame(1199, json!({"time":base+1}));
        let observation = actor.observe_native_clock(&cancel).await.unwrap();
        let guard = scope
            .check(
                &actor.codec,
                actor.session_nonce,
                actor.latest_role.as_ref(),
                actor.native_clock.as_ref(),
                0,
                &bounds,
            )
            .unwrap();
        assert_eq!(guard.server_time(), i64::from(base + 1));
        scope.age_floor_for_test(Duration::from_millis(700));
        assert_eq!(
            observation.server_time(&session).unwrap(),
            i64::from(base + 1)
        );
        let publication = guard.publication_time(&session, &observation, &cancel);
        if fault == "sameDay" {
            assert_eq!(publication.unwrap(), i64::from(base + 2));
        } else {
            assert_eq!(publication, Err(Cause::ScopeChanged), "{fault}");
        }
        assert_eq!(actor.index, 0);
        finish(session, actor, peer).await;
    }
}

#[tokio::test]
async fn native_clock_publication_guard_rejects_a_foreign_session_with_equal_sequences() {
    let (session, mut actor, peer, _, guard) = close_diagnostic_tests::seeded_actor().await;
    let (foreign, mut other_actor, other_peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let cancel = CancellationToken::new();
    let own = actor.observe_native_clock(&cancel).await.unwrap();
    let other = other_actor.observe_native_clock(&cancel).await.unwrap();
    assert_eq!(own.sequence(), other.sequence());
    assert_eq!(
        session.native_role_sequence(),
        foreign.native_role_sequence()
    );
    assert_eq!(
        guard.publication_time(&session, &own, &cancel).unwrap(),
        i64::from(NOW)
    );
    assert_eq!(
        guard.publication_time(&foreign, &other, &cancel),
        Err(Cause::ScopeChanged)
    );
    finish(session, actor, peer).await;
    finish(foreign, other_actor, other_peer).await;
}

mod mutation_clock_tests {
    use super::*;

    const NOW: u32 = 1793621877;
    const MUTATION: NativeClockUse = NativeClockUse::MutationPreparation;

    fn frame(command: u16, value: Value) -> Vec<u8> {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
        )
        .unwrap()
    }

    async fn read_clock(peer: &mut TcpStream) {
        let size = peer.read_u32().await.unwrap();
        assert_eq!(peer.read_u16().await.unwrap(), 1197);
        let mut body = vec![0; size as usize - 2];
        peer.read_exact(&mut body).await.unwrap();
        assert_eq!(body.len(), 44);
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut used = 0;
        let signature =
            codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
        assert_eq!(used, body.len());
        assert_eq!(signature["idx"], 1);
        assert_eq!(
            signature,
            signing_fields(1199, 1, signature["time"].as_u64().unwrap() as u32)
        );
        assert_eq!(peer.read_u32().await.unwrap(), 2);
        assert_eq!(peer.read_u16().await.unwrap(), 1199);
    }

    async fn eof(peer: &mut TcpStream) {
        let mut byte = [0];
        assert_eq!(
            peer.read(&mut byte).await.unwrap(),
            0,
            "unexpected request or retry"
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

    #[test]
    fn mutation_clock_fixed_reuse_policy_has_exact_nine_and_ten_second_boundaries() {
        let sample = Instant::now();
        for (age, mutation, ordinary) in [
            (Duration::from_nanos(8_999_999_999), true, true),
            (Duration::from_secs(9), false, true),
            (Duration::from_nanos(9_999_999_999), false, true),
            (Duration::from_secs(10), false, false),
        ] {
            let at = sample + age;
            assert_eq!(MUTATION.reusable_at(sample, at), mutation, "{age:?}");
            assert_eq!(
                NativeClockUse::Observation.reusable_at(sample, at),
                ordinary,
                "{age:?}"
            );
        }
        let future = sample + Duration::from_nanos(1);
        assert!(
            !MUTATION.reusable_at(future, sample),
            "future_is_after={} checked_duration={:?}",
            future > sample,
            sample.checked_duration_since(future)
        );
        assert!(!NativeClockUse::Observation.reusable_at(future, sample));
    }

    #[test]
    fn journal_mutation_clock_refreshes_at_five_seconds_without_changing_other_purposes() {
        let sample = Instant::now();
        let journal = NativeClockUse::JournalMutationPreparation;
        let boundary = sample + Duration::from_secs(5);
        assert!(journal.reusable_at(sample, boundary - Duration::from_nanos(1)));
        assert!(!journal.reusable_at(sample, boundary));
        assert!(MUTATION.reusable_at(sample, boundary));
        assert!(NativeClockUse::Observation.reusable_at(sample, boundary));
    }

    #[tokio::test]
    async fn mutation_clock_reuses_below_nine_while_ordinary_reuses_between_nine_and_ten() {
        for (purpose, age) in [
            (MUTATION, Duration::from_secs(8)),
            (NativeClockUse::Observation, Duration::from_millis(9200)),
        ] {
            let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
            actor.native_clock.as_mut().unwrap().age_for_test(age);
            let sequence = actor.sequence;
            let observation = actor
                .observe_native_clock_for(&CancellationToken::new(), purpose)
                .await
                .unwrap();
            assert_eq!(observation.sequence(), sequence);
            assert!(observation.server_time_for(&session, purpose).is_ok());
            assert_eq!(actor.index, 0);
            if purpose == NativeClockUse::Observation {
                assert_eq!(
                    observation.server_time_for(&session, MUTATION),
                    Err(Cause::ScopeChanged)
                );
                let role = crate::login::gateway::Role {
                    rid: 7,
                    server_id: "ns_300".into(),
                    name: "Fixture".into(),
                    level: 80,
                };
                let scope =
                    RunScope::from_native(&session, &role, i64::from(NOW), &observation).unwrap();
                let guard = scope
                    .check(
                        &actor.codec,
                        actor.session_nonce,
                        actor.latest_role.as_ref(),
                        actor.native_clock.as_ref(),
                        0,
                        &Constraints::role_day(),
                    )
                    .unwrap();
                assert!(guard
                    .recheck(
                        &actor.codec,
                        actor.session_nonce,
                        actor.latest_role.as_ref(),
                        actor.native_clock.as_ref(),
                        0,
                    )
                    .is_ok());
                assert!(guard.wire_assets().is_none());
            }
            finish(session, actor, peer).await;
        }
    }

    #[tokio::test]
    async fn mutation_clock_at_nine_seconds_refreshes_once_for_all_queued_observers() {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor
            .native_clock
            .as_mut()
            .unwrap()
            .age_for_test(Duration::from_secs(9));
        let original_sequence = actor.sequence;
        let mut replies = vec![];
        for _ in 0..12 {
            let (reply, receive) = oneshot::channel();
            session
                .messages
                .send(Message::ObserveMutationClock {
                    cancel: CancellationToken::new(),
                    reply,
                })
                .await
                .unwrap();
            replies.push(receive);
        }
        let server = tokio::spawn(async move {
            read_clock(&mut peer).await;
            peer.write_all(&frame(1199, json!({"time":NOW+9})))
                .await
                .unwrap();
            eof(&mut peer).await;
        });
        let actor_task = tokio::spawn(actor.run());
        for reply in replies {
            let observation = reply.await.unwrap().unwrap();
            assert_eq!(observation.sequence(), original_sequence + 1);
            assert_eq!(
                observation.server_time_for(&session, MUTATION).unwrap(),
                i64::from(NOW + 9)
            );
        }
        let ordinary = session
            .observe_clock(&CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(ordinary.sequence(), original_sequence + 1);
        session.close().await;
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started, 1);
        assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        assert_eq!(diagnostic.writes_started, 2);
        actor_task.await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn mutation_clock_guard_handoff_wait_crossing_exact_ten_seconds_refuses_without_wire() {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor
            .native_clock
            .as_mut()
            .unwrap()
            .age_for_test(Duration::from_secs(8));
        let deadline = actor.native_clock.as_ref().unwrap().sampled_at_for_test()
            + crate::run_scope::NATIVE_CLOCK_MAX_AGE;
        let observation = actor
            .observe_native_clock_for(&CancellationToken::new(), MUTATION)
            .await
            .unwrap();
        let role = crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let scope = RunScope::from_native(&session, &role, i64::from(NOW), &observation).unwrap();
        let codec = actor.codec.clone();
        let (forward, receive) = mpsc::channel(16);
        let mut pending = std::mem::replace(&mut actor.receiver, receive);
        let stopped = session.stop.clone();
        let (held, waited) = oneshot::channel();
        let proxy = tokio::spawn(async move {
            let mut held = Some(held);
            loop {
                let message = tokio::select! {
                    biased;
                    _ = stopped.cancelled() => break,
                    message = pending.recv() => message.unwrap(),
                };
                if matches!(&message, Message::GuardedRequest { .. }) {
                    assert!(held.is_some(), "no repeated guarded request");
                    let before = Instant::now();
                    assert!(
                        before < deadline,
                        "guard must be prepared before clock expiry"
                    );
                    tokio::time::sleep_until(deadline).await;
                    assert!(Instant::now() >= deadline);
                    held.take().unwrap().send(Instant::now() - before).unwrap();
                }
                forward.send(message).await.unwrap();
            }
            assert!(held.is_none());
        });
        let server = tokio::spawn(async move { eof(&mut peer).await });
        let actor_task = tokio::spawn(actor.run());
        let cancel = CancellationToken::new();
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let error = session
            .request_guarded(
                &codec,
                RequestSpec {
                    command: 28704,
                    expected: 28704,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(1),
                },
                &json!({"id":3}),
                &guard,
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        assert!(waited.await.unwrap() > Duration::ZERO);
        assert!(guard.wire_assets().is_none());
        assert!(session.is_connected());
        session.close().await;
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started, 0);
        assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        assert_eq!(diagnostic.writes_started, 0);
        actor_task.await.unwrap();
        proxy.await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn mutation_clock_malformed_latest_is_not_healed_or_replaced_by_a_read() {
        for invalid in [
            codec::frame(1199, &[0]).unwrap(),
            codec::frame(1199, &[106, 233, 95, 245, 99]).unwrap(),
            frame(1199, json!({"time":0})),
            frame(10102, json!({"code":0,"timestamp":NOW})),
        ] {
            let (session, mut actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
            let original = actor
                .observe_native_clock_for(&CancellationToken::new(), MUTATION)
                .await
                .unwrap();
            actor
                .native_clock
                .as_mut()
                .unwrap()
                .age_for_test(Duration::from_secs(9));
            actor.buffer = invalid;
            let error = actor
                .observe_native_clock_for(&CancellationToken::new(), MUTATION)
                .await
                .unwrap_err();
            assert_eq!(error, Error::before(Cause::ScopeChanged));
            assert!(!actor.native_clock.as_ref().unwrap().valid());
            assert_eq!(original.server_time(&session), Err(Cause::ScopeChanged));
            assert_eq!(actor.index, 0);
            assert!(session.close_diagnostic().is_none());
            finish(session, actor, peer).await;
        }
    }

    #[tokio::test]
    async fn mutation_clock_active_refresh_failure_is_not_retried_and_settles_queued_followers() {
        for fault in ["eof", "cancel", "timeout", "bad"] {
            let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
            actor
                .native_clock
                .as_mut()
                .unwrap()
                .age_for_test(Duration::from_secs(9));
            let cancel = CancellationToken::new();
            let remote = cancel.clone();
            let server = tokio::spawn(async move {
                read_clock(&mut peer).await;
                match fault {
                    "eof" => peer.shutdown().await.unwrap(),
                    "cancel" => remote.cancel(),
                    "bad" => peer
                        .write_all(&codec::frame(1199, &[0]).unwrap())
                        .await
                        .unwrap(),
                    "timeout" => {}
                    _ => unreachable!(),
                }
                eof(&mut peer).await;
            });
            let (reply, receive) = oneshot::channel();
            session
                .messages
                .send(Message::ObserveMutationClock { cancel, reply })
                .await
                .unwrap();
            let (reply, follower) = oneshot::channel();
            session
                .messages
                .send(Message::ObserveMutationClock {
                    cancel: CancellationToken::new(),
                    reply,
                })
                .await
                .unwrap();
            let actor_task = tokio::spawn(actor.run());
            let error = receive.await.unwrap().unwrap_err();
            assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
            assert_eq!(
                follower.await.unwrap().unwrap_err(),
                Error::before(Cause::Disconnected),
                "{fault}"
            );
            let first = session.close_diagnostic().unwrap();
            assert_eq!(first.foreground_clocks_started, 1);
            assert_eq!(first.heartbeat_clocks_started, 0);
            assert_eq!(first.writes_started, 2);
            assert_eq!(first.outcome, Some("unconfirmedRead"));
            session.close().await;
            assert_eq!(session.close_diagnostic(), Some(first));
            actor_task.await.unwrap();
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn mutation_clock_refresh_checks_ready_trailing_input_before_returning_success() {
        for fault in ["bad", "zero", "trailing", "partial", "notice"] {
            let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
            actor
                .native_clock
                .as_mut()
                .unwrap()
                .age_for_test(Duration::from_secs(9));
            let server = tokio::spawn(async move {
                read_clock(&mut peer).await;
                let mut bytes = frame(1199, json!({"time":NOW+9}));
                bytes.extend(match fault {
                    "bad" => codec::frame(1199, &[0]).unwrap(),
                    "zero" => frame(1199, json!({"time":0})),
                    "trailing" => {
                        let mut body = (NOW + 9).to_be_bytes().to_vec();
                        body.push(7);
                        codec::frame(1199, &body).unwrap()
                    }
                    "partial" => frame(1199, json!({"time":NOW+9}))[..3].to_vec(),
                    "notice" => frame(10310, json!({"is_show":1,"msg":"fixture-close"})),
                    _ => unreachable!(),
                });
                peer.write_all(&bytes).await.unwrap();
                eof(&mut peer).await;
            });
            let actor_task = tokio::spawn(actor.run());
            let error = session
                .observe_clock_for(&CancellationToken::new(), MUTATION)
                .await
                .unwrap_err();
            assert_eq!(error.outcome, Outcome::UnconfirmedRead, "{fault}");
            let first = session.close_diagnostic().unwrap();
            assert_eq!(first.writes_started, 2);
            assert_eq!(first.outcome, Some("unconfirmedRead"));
            if fault == "notice" {
                assert_eq!(first.reason, CloseReason::ServerClosed);
            }
            session.close().await;
            assert_eq!(session.close_diagnostic(), Some(first));
            actor_task.await.unwrap();
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn mutation_clock_queued_behind_real_heartbeat_rejects_its_later_invalid_sample() {
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor
            .native_clock
            .as_mut()
            .unwrap()
            .age_for_test(Duration::from_secs(9));
        actor.last_io -= Duration::from_secs(11);
        let (ready, observed) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            read_clock(&mut peer).await;
            ready.send(()).unwrap();
            released.await.unwrap();
            let mut bytes = frame(1199, json!({"time":NOW+9}));
            bytes.extend(frame(1199, json!({"time":0})));
            peer.write_all(&bytes).await.unwrap();
            eof(&mut peer).await;
        });
        let actor_task = tokio::spawn(actor.run());
        observed.await.unwrap();
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::ObserveMutationClock {
                cancel: CancellationToken::new(),
                reply,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        assert_eq!(
            receive.await.unwrap().unwrap_err(),
            Error::before(Cause::ScopeChanged)
        );
        assert!(session.is_connected());
        assert!(session.close_diagnostic().is_none());
        session.close().await;
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started, 0);
        assert_eq!(diagnostic.heartbeat_clocks_started, 1);
        assert_eq!(diagnostic.writes_started, 2);
        actor_task.await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn mutation_clock_pre_cancel_and_queued_cancel_never_send_or_close_usable_session() {
        let (session, actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(
            session
                .observe_clock_for(&cancel, MUTATION)
                .await
                .unwrap_err(),
            Error::before(Cause::Cancelled)
        );
        let (reply, receive) = oneshot::channel();
        session
            .messages
            .send(Message::ObserveMutationClock { cancel, reply })
            .await
            .unwrap();
        let server = tokio::spawn(async move { eof(&mut peer).await });
        let actor_task = tokio::spawn(actor.run());
        assert_eq!(
            receive.await.unwrap().unwrap_err(),
            Error::before(Cause::Cancelled)
        );
        assert!(session.is_connected());
        assert!(session.close_diagnostic().is_none());
        session.close().await;
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.writes_started, 0);
        assert_eq!(diagnostic.foreground_clocks_started, 0);
        actor_task.await.unwrap();
        server.await.unwrap();
    }
}
