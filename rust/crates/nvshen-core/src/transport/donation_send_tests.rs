use super::*;
use crate::{
    donation::{send::DonationSendGuard, Next, PlannedAction, Planner, Rules},
    economic::{Action, Journal as EconomicJournal, Permit, Quote},
};

const NOW: i64 = 1793621877;

fn selected() -> crate::login::gateway::Role {
    crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}

fn guild(id: u32) -> Vec<u8> {
    frame(13518, json!({"gid":id,"gsrv_id":"ns_300"}))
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

fn pair(actor: &Actor) -> DonationObservation {
    actor
        .capture_donation_observation(actor.coins.snapshot(), &CancellationToken::new())
        .unwrap()
}

struct Fixture {
    session: Session,
    actor: Box<Actor>,
    peer: TcpStream,
    planned: Box<PlannedAction>,
    quote: Quote,
    scope: RunScope,
    fresh: DonationObservation,
    codec: Arc<Codec>,
}

async fn fixture(box_claim: bool) -> Fixture {
    let (session, actor, peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    // Post-proof tests hold two independent actor fixtures across awaits.
    let mut actor = Box::new(actor);
    let count = u8::from(box_claim);
    let activity = if box_claim { 3000 } else { 0 };
    let mut bytes = frame(
        10301,
        json!({
            "rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,"gid":9,"gsrv_id":"ns_300",
        }),
    );
    bytes.extend(guild(9));
    bytes.extend(own(count, activity));
    bytes.extend(full(21056));
    remember(&mut actor, bytes);
    let original = pair(&actor);
    let inspection = original
        .donation()
        .retained_inspection(&actor.codec)
        .unwrap();
    let options = json!({"do_donate":!box_claim,"claim":box_claim,"types":[1]});
    let planner = Planner::new(Rules::bundled().unwrap(), Some(&options)).unwrap();
    let Next::Action(planned) = planner.next(&inspection, Some(original.coin())).unwrap() else {
        panic!("coherent native fixture must plan one requested action");
    };
    let native = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    let scope = RunScope::from_native(&session, &selected(), NOW, &native).unwrap();
    let quote = planned
        .quote(&selected(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    let mut bytes = guild(9);
    bytes.extend(own(count, activity));
    bytes.extend(full(21056));
    remember(&mut actor, bytes);
    let fresh = pair(&actor);
    planned
        .check_preflight(
            &fresh.donation().retained_inspection(&actor.codec).unwrap(),
            Some(fresh.coin()),
        )
        .unwrap();
    let codec = actor.codec.clone();
    Fixture {
        session,
        actor,
        peer,
        planned,
        quote,
        scope,
        fresh,
        codec,
    }
}

fn identity() -> String {
    crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
}

fn journal(folder: &tempfile::TempDir) -> EconomicJournal {
    EconomicJournal::new(&folder.path().join("diamond_spending.sqlite3"), &identity()).unwrap()
}

fn state(folder: &tempfile::TempDir) -> String {
    let connection =
        rusqlite::Connection::open(folder.path().join("diamond_spending.sqlite3")).unwrap();
    connection
        .query_row(
            "SELECT state FROM economic_actions ORDER BY rowid LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

async fn wire(peer: &mut TcpStream) -> (u16, Vec<u8>) {
    let size = peer.read_u32().await.unwrap() as usize;
    let command = peer.read_u16().await.unwrap();
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await.unwrap();
    (command, body)
}

async fn signed(peer: &mut TcpStream, command: u16, index: u32) -> Value {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let (prefix, body) = wire(peer).await;
    assert_eq!(prefix, 1197);
    assert_eq!(body.len(), 44);
    let mut used = 0;
    let signature = codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
    assert_eq!(used, body.len());
    assert_eq!(signature["idx"], index);
    assert_eq!(
        signature,
        signing_fields(command, index, signature["time"].as_u64().unwrap() as u32,)
    );
    let (actual, body) = wire(peer).await;
    assert_eq!(actual, command);
    let mut used = 0;
    let values = codec::decode_fields(
        &codec.schema.send[&command.to_string()],
        &body,
        &mut used,
        0,
    )
    .unwrap();
    assert_eq!(used, body.len());
    values
}

async fn eof(peer: &mut TcpStream) {
    let mut byte = [0];
    assert_eq!(
        peer.read(&mut byte).await.unwrap(),
        0,
        "no second mutation or retry"
    );
}

struct Running {
    session: Session,
    actor: tokio::task::JoinHandle<()>,
    proxy: Option<tokio::task::JoinHandle<()>>,
    peer: Option<TcpStream>,
    planned: Box<PlannedAction>,
    guard: DonationSendGuard,
    permit: Permit,
    journal: EconomicJournal,
    folder: tempfile::TempDir,
    codec: Arc<Codec>,
}

async fn running(
    box_claim: bool,
    mismatch_revision: bool,
    constraints: Constraints,
    consuming_queued: Option<oneshot::Sender<()>>,
) -> Running {
    let Fixture {
        session,
        mut actor,
        peer,
        planned,
        quote,
        scope,
        fresh,
        codec,
    } = fixture(box_claim).await;
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let permit_quote = planned
        .quote(
            &selected(),
            NOW,
            Some(&if mismatch_revision {
                "b".repeat(64)
            } else {
                "a".repeat(64)
            }),
            None,
        )
        .unwrap();
    let mut permit = journal.reserve(permit_quote).unwrap();
    permit.prepare_send(NOW).unwrap();
    let proxy = consuming_queued.map(|queued| {
        let (forward, receive) = mpsc::channel(16);
        let mut pending = std::mem::replace(&mut actor.receiver, receive);
        let stopped = session.stop.clone();
        tokio::spawn(async move {
            let mut queued = Some(queued);
            loop {
                let message = tokio::select! {
                    biased;
                    _ = stopped.cancelled() => break,
                    message = pending.recv() => message.unwrap(),
                };
                if matches!(&message, Message::GuardedDonation { .. }) {
                    queued
                        .take()
                        .expect("one consuming handoff")
                        .send(())
                        .unwrap();
                }
                forward.send(message).await.unwrap();
            }
        })
    });
    let actor_task = tokio::spawn(actor.run());
    let guard = planned
        .prepare_donation_send(
            &codec,
            &session,
            &scope,
            constraints,
            &quote,
            &fresh,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(guard.wire_observation().is_none());
    Running {
        session,
        actor: actor_task,
        proxy,
        peer: Some(peer),
        planned,
        guard,
        permit,
        journal,
        folder,
        codec,
    }
}

async fn finish(run: Running, server: tokio::task::JoinHandle<()>) {
    run.session.close().await;
    run.actor.await.unwrap();
    if let Some(proxy) = run.proxy {
        proxy.await.unwrap();
    }
    server.await.unwrap();
}

#[tokio::test]
async fn donation_send_native_donation_and_box_use_exact_body_and_capture_without_ack_settlement() {
    for box_claim in [false, true] {
        let mut run = running(box_claim, false, Constraints::role_day(), None).await;
        let action = run.planned.action().clone();
        assert_eq!(run.guard.action().command(), action.command());
        let mut peer = run.peer.take().unwrap();
        let server_action = action.clone();
        let server = tokio::spawn(async move {
            assert_eq!(
                signed(&mut peer, server_action.command(), 1).await,
                server_action.values()
            );
            peer.write_all(&frame(
                server_action.command(),
                match server_action {
                    Action::DonateCoin { .. } => json!({"code":1,"msg":""}),
                    Action::DonationBox { box_id, .. } => {
                        json!({"code":1,"msg":"","box_id":box_id})
                    }
                    _ => panic!("equipment is not authorized"),
                },
            ))
            .await
            .unwrap();
            eof(&mut peer).await;
        });
        let ack = run
            .permit
            .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
            .await
            .unwrap();
        let captured = run.guard.wire_observation().unwrap();
        assert!(captured.cursor() < ack.sequence);
        assert_eq!(
            captured.cursor(),
            captured.observation().donation().cursor()
        );
        assert_eq!(captured.cursor(), captured.observation().coin().cursor());
        assert_eq!(
            captured.observation().coin().session_nonce(),
            run.session.scope_nonce()
        );
        assert_eq!(
            captured.native_guard().wire_assets().unwrap().sequence(),
            captured.cursor()
        );
        assert_eq!(
            state(&run.folder),
            "attempted",
            "ACK is not independent business/cost proof"
        );
        assert_eq!(run.journal.pending().unwrap().len(), 1);
        if !box_claim {
            let mut different_stamp = ack.clone();
            different_stamp.sequence += 1;
            let independent = json!({"business":{"observed":true},"resources":{"observed":true}});
            let native = crate::economic::NativeProof::new(
                &run.session,
                &selected(),
                Some(crate::economic::Guild::new(9, "ns_300").unwrap()),
                NOW + 1,
                captured.cursor(),
                &different_stamp,
                different_stamp.sequence + 1,
                &independent,
            )
            .unwrap();
            let confirmation = crate::economic::Confirmation::donation(
                run.permit.quote(),
                native,
                0,
                1,
                0,
                1,
                21056,
                1056,
            )
            .unwrap();
            assert_eq!(
                run.permit.confirm(confirmation),
                Err(crate::economic::Error::Changed)
            );
            assert_eq!(state(&run.folder), "attempted");
        }
        finish(run, server).await;
    }
}

#[tokio::test]
async fn donation_send_guard_clones_share_one_capture_and_refuse_a_second_live_permit() {
    let mut run = running(false, false, Constraints::role_day(), None).await;
    let cloned = run.guard.clone();
    let other_folder = tempfile::tempdir().unwrap();
    let other_journal = journal(&other_folder);
    let quote = run
        .planned
        .quote(&selected(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    let mut second = other_journal.reserve(quote).unwrap();
    second.prepare_send(NOW).unwrap();
    let mut peer = run.peer.take().unwrap();
    let server = tokio::spawn(async move {
        assert_eq!(signed(&mut peer, 13524, 1).await, json!({"type":1}));
        peer.write_all(&frame(13524, json!({"code":1,"msg":""})))
            .await
            .unwrap();
        eof(&mut peer).await;
    });
    run.permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap();
    assert!(std::ptr::eq(
        run.guard.wire_observation().unwrap(),
        cloned.wire_observation().unwrap(),
    ));
    let rejected = second
        .send_prepared_donation(&run.session, &cloned, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(rejected.not_sent && rejected.receipt_settled);
    assert_eq!(state(&other_folder), "not_sent");
    assert_eq!(state(&run.folder), "attempted");
    finish(run, server).await;
}

#[tokio::test]
async fn donation_send_exact_quote_revision_mismatch_is_prequeue_unsent() {
    let mut run = running(false, true, Constraints::role_day(), None).await;
    let mut peer = run.peer.take().unwrap();
    let server = tokio::spawn(async move { eof(&mut peer).await });
    let error = run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(error.not_sent && error.receipt_settled);
    assert!(run.guard.wire_observation().is_none());
    assert_eq!(state(&run.folder), "not_sent");
    finish(run, server).await;
}

#[tokio::test]
async fn donation_send_a_reserved_or_already_handed_permit_cannot_recreate_handoff() {
    let mut run = running(false, false, Constraints::role_day(), None).await;
    let reserved_folder = tempfile::tempdir().unwrap();
    let reserved_journal = journal(&reserved_folder);
    let quote = run
        .planned
        .quote(&selected(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    let mut reserved = reserved_journal.reserve(quote).unwrap();
    let early = reserved
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(!early.receipt_settled);
    assert_eq!(state(&reserved_folder), "reserved");
    let mut peer = run.peer.take().unwrap();
    let server = tokio::spawn(async move {
        assert_eq!(signed(&mut peer, 13524, 1).await, json!({"type":1}));
        peer.write_all(&frame(13524, json!({"code":1,"msg":""})))
            .await
            .unwrap();
        eof(&mut peer).await;
    });
    run.permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap();
    let repeated = run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(!repeated.receipt_settled);
    assert_eq!(state(&run.folder), "attempted");
    finish(run, server).await;
}

#[tokio::test]
async fn donation_send_current_persisted_attempted_row_must_still_match_original() {
    let mut run = running(false, false, Constraints::role_day(), None).await;
    let connection =
        rusqlite::Connection::open(run.folder.path().join("diamond_spending.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE economic_actions SET settings_revision=?",
            ["c".repeat(64)],
        )
        .unwrap();
    let mut peer = run.peer.take().unwrap();
    let server = tokio::spawn(async move { eof(&mut peer).await });
    let error = run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(error.not_sent && !error.receipt_settled);
    assert!(run.guard.wire_observation().is_none());
    assert!(
        run.journal.pending().is_err(),
        "corrupt original evidence is retained, not rewritten"
    );
    assert!(run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new(),)
        .await
        .is_err());
    finish(run, server).await;
}

#[tokio::test]
async fn donation_send_preparation_drains_latest_scope_business_and_partial_refusals() {
    for fault in [
        "own", "guild", "coin", "invalid", "role", "day", "age", "partial", "cancel", "eof",
    ] {
        let Fixture {
            session,
            mut actor,
            mut peer,
            planned,
            quote,
            scope,
            fresh,
            codec,
        } = fixture(false).await;
        let cancel = CancellationToken::new();
        actor.buffer = match fault {
            "own" => own(1, 0),
            "guild" => guild(10),
            "coin" => frame(10305, json!({"assets":[{"label":1,"val":20000}]})),
            "invalid" => codec::frame(13523, &[0]).unwrap(),
            "role" => frame(
                10301,
                json!({
                    "rid":8,"srv_id":"ns_300","name":"Other","gid":9,"gsrv_id":"ns_300",
                }),
            ),
            "day" => frame(1199, json!({"time":NOW+86400})),
            "partial" => own(0, 0)[..3].to_vec(),
            "age" => {
                actor
                    .native_clock
                    .as_mut()
                    .unwrap()
                    .age_for_test(Duration::from_secs(10));
                vec![]
            }
            "cancel" => {
                cancel.cancel();
                vec![]
            }
            "eof" => {
                peer.shutdown().await.unwrap();
                let mut byte = [0u8; 1];
                assert_eq!(
                    tokio::time::timeout(Duration::from_secs(1), actor.stream.peek(&mut byte))
                        .await
                        .unwrap()
                        .unwrap(),
                    0,
                    "the actual actor socket must observe peer EOF before preparation",
                );
                vec![]
            }
            _ => unreachable!(),
        };
        let actor_task = tokio::spawn(actor.run());
        let error = planned
            .prepare_donation_send(
                &codec,
                &session,
                &scope,
                Constraints::role_day(),
                &quote,
                &fresh,
                &cancel,
            )
            .await
            .expect_err(&format!("guard preparation must refuse fault={fault}"));
        assert_eq!(error.outcome, Outcome::NotSent, "{fault}");
        assert!(matches!(
            error.cause,
            Cause::ScopeChanged | Cause::Cancelled | Cause::Disconnected
        ));
        session.close().await;
        actor_task.await.unwrap();
        eof(&mut peer).await;
        assert_eq!(
            session.close_diagnostic().unwrap().writes_started,
            0,
            "{fault}"
        );
    }
}

#[tokio::test]
async fn donation_send_preparation_refuses_selected_expiry_deadline_and_catalog_mismatch() {
    for fault in ["expiry", "deadline", "catalog"] {
        let Fixture {
            session,
            actor,
            mut peer,
            planned,
            quote,
            scope,
            fresh,
            codec,
        } = fixture(false).await;
        let mut constraints = Constraints::role_day();
        match fault {
            "expiry" => constraints.bound_absolute_expiry((NOW - 1) as u32).unwrap(),
            "deadline" => constraints.bound_deadline(Instant::now()),
            "catalog" => constraints.pin_catalog(1).unwrap(),
            _ => unreachable!(),
        }
        let actor_task = tokio::spawn(actor.run());
        let error = planned
            .prepare_donation_send(
                &codec,
                &session,
                &scope,
                constraints,
                &quote,
                &fresh,
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged), "{fault}");
        session.close().await;
        actor_task.await.unwrap();
        eof(&mut peer).await;
    }
}

#[tokio::test]
async fn donation_send_original_quote_pair_scope_and_day_cannot_be_substituted() {
    for fault in ["quote", "pair", "scope", "day"] {
        let first = fixture(false).await;
        let second = fixture(false).await;
        let next_day_quote = first
            .planned
            .quote(&selected(), NOW + 86400, Some(&"a".repeat(64)), None)
            .unwrap();
        let quote = match fault {
            "quote" => &second.quote,
            "day" => &next_day_quote,
            _ => &first.quote,
        };
        let scope = if fault == "scope" {
            &second.scope
        } else {
            &first.scope
        };
        let fresh = if fault == "pair" {
            &second.fresh
        } else {
            &first.fresh
        };
        let error = first
            .planned
            .prepare_donation_send(
                &first.codec,
                &first.session,
                scope,
                Constraints::role_day(),
                quote,
                fresh,
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged), "{fault}");
        for Fixture {
            session,
            actor,
            mut peer,
            ..
        } in [first, second]
        {
            let task = tokio::spawn(actor.run());
            session.close().await;
            task.await.unwrap();
            eof(&mut peer).await;
            assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
        }
    }
}

#[tokio::test]
async fn donation_send_actual_handoff_wait_at_native_ten_seconds_refuses_without_refresh_or_capture(
) {
    let Fixture {
        session,
        mut actor,
        mut peer,
        planned,
        quote,
        scope: _,
        fresh: _,
        codec,
    } = fixture(false).await;
    actor
        .native_clock
        .as_mut()
        .unwrap()
        .age_for_test(Duration::from_secs(8));
    let deadline = actor.native_clock.as_ref().unwrap().sampled_at_for_test()
        + crate::run_scope::NATIVE_CLOCK_MAX_AGE;
    let native = actor
        .observe_native_clock(&CancellationToken::new())
        .await
        .unwrap();
    let scope = RunScope::from_native(&session, &selected(), NOW, &native).unwrap();
    let fresh = pair(&actor);
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let permit_quote = planned
        .quote(&selected(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    let mut permit = journal.reserve(permit_quote).unwrap();
    permit.prepare_send(NOW).unwrap();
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
            if matches!(&message, Message::GuardedDonation { .. }) {
                let before = Instant::now();
                assert!(before < deadline);
                tokio::time::sleep_until(deadline).await;
                assert!(Instant::now() >= deadline);
                held.take()
                    .expect("one handoff")
                    .send(Instant::now() - before)
                    .unwrap();
            }
            forward.send(message).await.unwrap();
        }
        assert!(held.is_none());
    });
    let actor_task = tokio::spawn(actor.run());
    let guard = planned
        .prepare_donation_send(
            &codec,
            &session,
            &scope,
            Constraints::role_day(),
            &quote,
            &fresh,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let server = tokio::spawn(async move { eof(&mut peer).await });
    let error = permit
        .send_prepared_donation(&session, &guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(error.not_sent && error.receipt_settled);
    assert!(waited.await.unwrap() > Duration::ZERO);
    assert!(guard.wire_observation().is_none());
    assert_eq!(state(&folder), "not_sent");
    session.close().await;
    actor_task.await.unwrap();
    proxy.await.unwrap();
    server.await.unwrap();
    let diagnostic = session.close_diagnostic().unwrap();
    assert_eq!(diagnostic.foreground_clocks_started, 0);
    assert_eq!(diagnostic.heartbeat_clocks_started, 0);
    assert_eq!(diagnostic.writes_started, 0);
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
            timeout: Duration::from_secs(6),
            after_sequence: None,
            cancel: CancellationToken::new(),
            reply,
        })
        .await
        .unwrap();
    receive
}

fn changed_and_returned(fault: &str) -> Vec<u8> {
    match fault {
        "own" => {
            let mut bytes = own(1, 0);
            bytes.extend(own(0, 0));
            bytes
        }
        "guild" => {
            let mut bytes = guild(10);
            bytes.extend(guild(9));
            bytes
        }
        "coin" => {
            let mut bytes = frame(10305, json!({"assets":[{"label":1,"val":20000}]}));
            bytes.extend(frame(10305, json!({"assets":[{"label":1,"val":21056}]})));
            bytes
        }
        "invalid" => codec::frame(13523, &[0]).unwrap(),
        "partial" => own(0, 0)[..3].to_vec(),
        "ack" => frame(13524, json!({"code":1,"msg":"stale"})),
        _ => vec![],
    }
}

#[tokio::test]
async fn donation_send_queued_after_real_read_rejects_change_return_invalid_ack_scope_and_cancel() {
    for fault in [
        "own", "guild", "coin", "invalid", "partial", "ack", "day", "expiry", "cancel", "eof",
    ] {
        let mut constraints = Constraints::role_day();
        if fault == "expiry" {
            constraints.bound_absolute_expiry((NOW + 1) as u32).unwrap();
        }
        let (queued, waiting) = oneshot::channel();
        let mut run = running(false, false, constraints, Some(queued)).await;
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let mut peer = run.peer.take().unwrap();
        let (ready, observed) = oneshot::channel();
        let server = tokio::spawn(async move {
            assert_eq!(signed(&mut peer, 1199, 1).await, json!({}));
            ready.send(()).unwrap();
            waiting.await.unwrap();
            if fault == "eof" {
                peer.shutdown().await.unwrap();
            } else {
                if fault == "cancel" {
                    remote_cancel.cancel();
                }
                let time = match fault {
                    "day" => NOW + 86400,
                    "expiry" => NOW + 2,
                    _ => NOW + 1,
                };
                let mut bytes = frame(1199, json!({"time":time}));
                bytes.extend(changed_and_returned(fault));
                peer.write_all(&bytes).await.unwrap();
            }
            eof(&mut peer).await;
        });
        let read = queue_clock(&run.session, &run.codec).await;
        observed.await.unwrap();
        let error = run
            .permit
            .send_prepared_donation(&run.session, &run.guard, &cancel)
            .await
            .unwrap_err();
        assert!(
            error.not_sent && error.receipt_settled,
            "{fault}: {}",
            error.detail
        );
        if fault == "eof" {
            assert!(read.await.unwrap().is_err());
        } else {
            assert!(read.await.unwrap().is_ok());
        }
        assert!(run.guard.wire_observation().is_none(), "{fault}");
        assert_eq!(state(&run.folder), "not_sent", "{fault}");
        assert!(run.journal.pending().unwrap().is_empty());
        finish(run, server).await;
    }
}

#[tokio::test]
async fn donation_send_no_id_ack_before_fresh_pair_is_refused_at_actor_preparation() {
    let Fixture {
        session,
        mut actor,
        mut peer,
        planned,
        quote,
        scope,
        fresh: _,
        codec,
    } = fixture(false).await;
    let mut bytes = frame(13524, json!({"code":1,"msg":"prior"}));
    bytes.extend(guild(9));
    bytes.extend(own(0, 0));
    bytes.extend(full(21056));
    remember(&mut actor, bytes);
    let fresh = pair(&actor);
    let actor_task = tokio::spawn(actor.run());
    let error = planned
        .prepare_donation_send(
            &codec,
            &session,
            &scope,
            Constraints::role_day(),
            &quote,
            &fresh,
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error, Error::before(Cause::ScopeChanged));
    session.close().await;
    actor_task.await.unwrap();
    eof(&mut peer).await;
    assert_eq!(session.close_diagnostic().unwrap().writes_started, 0);
}

#[test]
fn donation_send_no_id_ack_allowlist_retains_original_cursor_and_eviction_semantics() {
    let mut constraints = Constraints::role_day();
    constraints.pin_ack_window(13524, 7).unwrap();
    assert!(constraints.pin_ack_window(13524, 8).is_err());
    assert!(Constraints::role_day().pin_ack_window(11080, 7).is_err());
    assert!(Constraints::role_day()
        .pin_ack_window(13524, u64::MAX)
        .is_err());
    assert!(Constraints::role_day().pin_ack_window(10945, 7).is_ok());
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let packet = |command: u16, sequence: u64, value: Value| {
        let mut bytes = frame(command, value);
        let mut cursor = sequence - 1;
        take_buffered_packet(&mut bytes, &codec, &mut cursor)
            .unwrap()
            .unwrap()
    };
    let mut cache = VecDeque::new();
    cache.push_back(packet(1199, 8, json!({"time":NOW})));
    assert!(constraints.check_ack_window(&cache, 8).is_ok());
    assert_eq!(
        constraints.check_ack_window(&cache, 6),
        Err(Cause::ScopeChanged)
    );
    cache.clear();
    assert_eq!(
        constraints.check_ack_window(&cache, 8),
        Err(Cause::ScopeChanged)
    );
    cache.push_back(packet(1199, 9, json!({"time":NOW})));
    assert_eq!(
        constraints.check_ack_window(&cache, 9),
        Err(Cause::ScopeChanged)
    );
    cache.push_front(packet(1199, 8, json!({"time":NOW})));
    cache.push_back(packet(13524, 10, json!({"code":1,"msg":"prior"})));
    assert_eq!(
        constraints.check_ack_window(&cache, 10),
        Err(Cause::ScopeChanged)
    );
}

#[tokio::test]
async fn donation_send_failed_not_sent_save_retains_attempted_fence_and_cannot_replay() {
    let (queued, waiting) = oneshot::channel();
    let mut run = running(false, false, Constraints::role_day(), Some(queued)).await;
    let connection =
        rusqlite::Connection::open(run.folder.path().join("diamond_spending.sqlite3")).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_unsent BEFORE UPDATE OF state ON economic_actions
         WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'unsent-fault'); END;",
        )
        .unwrap();
    let mut peer = run.peer.take().unwrap();
    let (ready, observed) = oneshot::channel();
    let server = tokio::spawn(async move {
        assert_eq!(signed(&mut peer, 1199, 1).await, json!({}));
        ready.send(()).unwrap();
        waiting.await.unwrap();
        let mut bytes = frame(1199, json!({"time":NOW+1}));
        bytes.extend(own(1, 0));
        peer.write_all(&bytes).await.unwrap();
        eof(&mut peer).await;
    });
    let read = queue_clock(&run.session, &run.codec).await;
    observed.await.unwrap();
    let error = run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(error.not_sent && !error.receipt_settled);
    assert!(error.detail.contains("not-sent save failed"));
    assert!(read.await.unwrap().is_ok());
    assert_eq!(state(&run.folder), "attempted");
    assert_eq!(run.journal.pending().unwrap().len(), 1);
    assert!(run.guard.wire_observation().is_none());
    assert!(run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new(),)
        .await
        .is_err());
    finish(run, server).await;
}

#[tokio::test]
async fn donation_send_possible_wire_eof_keeps_unknown_attempt_and_never_replays() {
    let mut run = running(false, false, Constraints::role_day(), None).await;
    let mut peer = run.peer.take().unwrap();
    let server = tokio::spawn(async move {
        assert_eq!(signed(&mut peer, 13524, 1).await, json!({"type":1}));
        peer.shutdown().await.unwrap();
        eof(&mut peer).await;
    });
    let error = run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(!error.not_sent && !error.receipt_settled);
    assert!(run.guard.wire_observation().is_some());
    assert_eq!(state(&run.folder), "attempted");
    assert_eq!(run.journal.pending().unwrap().len(), 1);
    let diagnostic = run.session.close_diagnostic().unwrap();
    assert_eq!(diagnostic.outcome, Some("unknownWrite"));
    assert_eq!(diagnostic.writes_started, 2);
    assert!(run
        .permit
        .send_prepared_donation(&run.session, &run.guard, &CancellationToken::new(),)
        .await
        .is_err());
    finish(run, server).await;
}

#[path = "donation_send_tests/postproof.rs"]
mod postproof;
