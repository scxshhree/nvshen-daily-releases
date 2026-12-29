//! Additive action-boundary faults using actual original owners and sockets.
use super::*;
use std::sync::atomic::AtomicBool;

type ActionCallback = Box<dyn FnOnce(&mut Actor, &ActionOwner)>;

struct ActionHook {
    phase: &'static str,
    callback: ActionCallback,
}

thread_local! {
    static ACTION_BOUNDARY: std::cell::RefCell<Option<ActionHook>> =
        const { std::cell::RefCell::new(None) };
}

pub(in crate::transport) fn action_boundary(actor: &mut Actor, owner: &ActionOwner, phase: &str) {
    let callback = ACTION_BOUNDARY.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|hook| hook.phase == phase) {
            slot.take().map(|hook| hook.callback)
        } else { None }
    });
    if let Some(callback) = callback { callback(actor, owner); }
}

struct ActionBoundary;
impl Drop for ActionBoundary {
    fn drop(&mut self) { ACTION_BOUNDARY.with(|slot| { slot.borrow_mut().take(); }); }
}

fn boundary(
    phase: &'static str, callback: impl FnOnce(&mut Actor, &ActionOwner) + 'static,
) -> ActionBoundary {
    ACTION_BOUNDARY.with(|slot| {
        assert!(slot.borrow_mut().replace(ActionHook {
            phase, callback:Box::new(callback),
        }).is_none());
    });
    ActionBoundary
}

#[tokio::test]
async fn executor11_equal_byte_foreign_body_arc_before_sql_cannot_mint_original_attempt() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let seen = Arc::new(AtomicBool::new(false));
    let captured = seen.clone();
    let boundary = boundary("owner", move |actor, owner| {
        captured.store(true, Ordering::SeqCst);
        let original = owner.wallet_packet().clone();
        let window = actor.stonedun_reads.window.as_mut().unwrap();
        let packet = &mut window.frames.iter_mut()
            .find(|row| state::original(&row.packet, &original)).unwrap().packet;
        packet.body = Arc::from(packet.body.to_vec());
        assert_eq!(packet.body.as_ref(), original.body.as_ref());
        assert!(!Arc::ptr_eq(&packet.body, &original.body));
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    refused(result);
    assert!(seen.load(Ordering::SeqCst));
    assert_eq!(served.actions(), 0);
    assert!(read_rows(&fixture.journal).is_empty());
}

#[tokio::test]
async fn executor11_original_before_transcript_cursor_gap_refuses_before_pending_or_wire() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let boundary = boundary("owner", |actor, _| {
        actor.stonedun_reads.window.as_mut().unwrap().frames[0].packet.sequence += 1;
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    refused(result);
    assert_eq!(served.actions(), 0);
    assert!(read_rows(&fixture.journal).is_empty());
}

#[tokio::test]
async fn executor11_cancellation_after_original_handoff_uses_positive_untouched_wire_proof() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let boundary = boundary("handoff", |_, owner| {
        assert!(owner.0.handed.load(Ordering::SeqCst));
        assert_eq!(owner.0.wire.load(Ordering::SeqCst), 0);
        owner.0.before.0.cancel.cancel();
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    let report = result.unwrap();
    assert!(!report.confirmed());
    assert_eq!(served.actions(), 0);
    assert_eq!(report.evidence()["wireStarted"], false);
    assert_eq!(report.evidence()["notSentSaved"], true);
    assert_eq!(report.evidence()["receiptPending"], false);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "not_sent");
    assert!(rows[0].handoff.is_some());
    assert_eq!(rows[0].terminal.as_ref().unwrap()["kind"], "ActorBeforeWire");
    assert_eq!(entries(&fixture.journal), vec![
        ("stargod".into(), 100, None, 0, "cancelled".into())
    ]);
}

#[tokio::test]
async fn executor11_body_encoding_changed_after_handoff_cannot_reuse_original_send_owner() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let boundary = boundary("handoff", |actor, _| {
        let mut codec = Codec::new(crate::PROTOCOL).unwrap();
        codec.schema.send.get_mut("13032").unwrap()[0].kind = "uint16".into();
        actor.codec = Arc::new(codec);
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    let report = result.unwrap();
    assert!(!report.confirmed());
    assert_eq!(served.actions(), 0);
    assert_eq!(report.evidence()["wireStarted"], false);
    assert_eq!(report.evidence()["notSentSaved"], true);
    assert_eq!(read_rows(&fixture.journal)[0].state, "not_sent");
}

#[tokio::test]
async fn executor11_actual_failed_socket_write_after_boundary_keeps_original_pending() {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "Ws2_32")]
    extern "system" {
        #[link_name = "shutdown"]
        fn shutdown_write(socket: usize, how: i32) -> i32;
    }
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let boundary = boundary("handoff", |actor, _| {
        // Disable the real socket's outgoing half. The original write_all
        // must now fail after its genuine action boundary has been entered.
        assert_eq!(unsafe { shutdown_write(actor.stream.as_raw_socket() as usize, 1) }, 0);
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    let report = result.unwrap();
    assert!(!report.confirmed());
    assert_eq!(served.actions(), 0);
    assert_eq!(report.evidence()["wireStarted"], true);
    assert_eq!(report.evidence()["notSentSaved"], false);
    assert_eq!(report.evidence()["receiptPending"], true);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows[0].state, "handed");
    assert!(rows[0].ack.is_none() && rows[0].terminal.is_none());
    assert_eq!(entries(&fixture.journal), vec![
        ("stargod".into(), 100, None, 0, "pending".into())
    ]);
}

#[tokio::test]
async fn executor11_resource_cursor_gap_cannot_be_hidden_by_original_final_wallet() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let boundary = boundary("resources", |actor, owner| {
        let baseline = owner.wallet_packet().sequence;
        let window = actor.stonedun_reads.window.as_mut().unwrap();
        let row = window.frames.iter_mut()
            .find(|row| row.packet.sequence > baseline && row.packet.command == 10305).unwrap();
        row.packet.sequence += 1;
    });
    let (result, served, _) = fixture.run(&invocation, Fault::None).await;
    drop(boundary);
    let row = pending_after_wire(result, &fixture);
    assert_eq!(served.actions(), 1);
    assert!(row.known.is_some() && row.cost.is_some() && row.terminal.is_none());
    assert_eq!(entries(&fixture.journal), vec![
        ("stargod".into(), 100, Some(100), 0, "confirmed".into())
    ]);
}

#[tokio::test]
async fn executor11_cancellation_after_complete_original_known_clock_preserves_known_without_more_io() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let seen = Arc::new(AtomicBool::new(false));
    let captured = seen.clone();
    let boundary = boundary("known-clock", move |actor, owner| {
        captured.store(true, Ordering::SeqCst);
        let window = actor.stonedun_reads.window.as_ref().unwrap();
        assert_eq!(window.sends.last().unwrap().command, 1199);
        assert_eq!(window.frames.last().unwrap().packet.command, 1199);
        owner.0.before.0.cancel.cancel();
    });
    let (result, served, _) = fixture.run(&invocation, Fault::None).await;
    drop(boundary);
    let row = pending_after_wire(result, &fixture);
    assert!(seen.load(Ordering::SeqCst));
    assert_eq!(served.actions(), 1);
    assert!(row.ack.is_some() && row.known.is_some());
    assert!(row.cost.is_none() && row.terminal.is_none());
    assert_eq!(row.state, "known");
    assert_eq!(served.commands(), vec![1199,10300,13030,1199,13032,13030,1199]);
    assert_eq!(row.known.as_ref().unwrap()["after"]["data"], fixture.scenario.after());
    assert_eq!(entries(&fixture.journal), vec![
        ("stargod".into(), 100, None, 0, "pending".into())
    ]);
}

#[tokio::test]
async fn executor11_actual_large_native_packets_exceed_byte_bound_before_frame_bound() {
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let context = fixture.peer_context();
    let (mut reply, _receive) = oneshot::channel();
    let (done, mut finished) = oneshot::channel();
    let work = async {
        let result = fixture.actor.stonedun_single_in_actor(
            invocation, &fixture.authority.cancel, &mut reply,
        ).await;
        let _ = done.send(());
        result
    };
    let server = async {
        let mut signatures = 0;
        for expected in fixture.scenario.before_order() {
            let sent = request(&mut fixture.peer, &mut signatures).await.unwrap();
            assert_eq!(sent.command, expected);
            let bytes = match expected {
                1199 => context.clock(),
                10300 => {
                    let mut bytes = role(13, 7);
                    bytes.extend(wallet(10000, 0, 5000));
                    bytes
                }
                13030 => frame(13030, fixture.scenario.before()),
                _ => unreachable!(),
            };
            fixture.peer.write_all(&bytes).await.unwrap();
        }
        let sent = request(&mut fixture.peer, &mut signatures).await.unwrap();
        assert_eq!(sent.command, 13032);
        pending_before_peer_ack(&context.journal, &fixture.scenario, &sent);
        let one = codec::frame(65000, &vec![0; 3 * 1024 * 1024]).unwrap();
        let mut bytes = Vec::with_capacity(one.len() * 3);
        bytes.extend_from_slice(&one);
        bytes.extend_from_slice(&one);
        bytes.extend_from_slice(&one);
        tokio::select! {
            biased;
            _ = &mut finished => {}
            written = fixture.peer.write_all(&bytes) => { let _ = written; }
        }
    };
    let (result, ()) = tokio::join!(work, server);
    let row = pending_after_wire(result, &fixture);
    assert!(row.ack.is_none() && row.known.is_none() && row.terminal.is_none());
    assert!(fixture.actor.stonedun_reads.window.as_ref().unwrap().frames.len() < 100);
    assert!(fixture.actor.stonedun_reads.failure.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn executor11_actual_final_sql_wait_crosses_original_wallet_sample_nine_second_bound() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let retained = Arc::new(Mutex::new(None));
    let captured = retained.clone();
    let boundary = boundary("publication", move |_, owner| {
        owner.check_publication().unwrap();
        let sampled_at = owner.0.publication.lock().unwrap().as_ref().unwrap().wallet_at;
        let journal = owner.journal_path();
        let captured = captured.clone();
        SQL_BOUNDARY.with(|slot| {
            assert!(slot.borrow_mut().replace(SqlHook {
                phase:"final",
                callback:Box::new(move |path| {
                    assert_eq!(path, journal);
                    let before_wait = Instant::now();
                    let remaining = (sampled_at + Duration::from_millis(4500))
                        .checked_duration_since(before_wait).unwrap_or_default();
                    std::thread::sleep(remaining);
                    assert!(Instant::now().duration_since(sampled_at) < Duration::from_secs(9));
                    let (locked, received) = std::sync::mpsc::channel();
                    let path = path.to_path_buf();
                    let released = Arc::new(AtomicBool::new(false));
                    let release = released.clone();
                    let worker = std::thread::spawn(move || {
                        let db = Connection::open(&path).unwrap();
                        db.execute_batch("BEGIN IMMEDIATE").unwrap();
                        locked.send(()).unwrap();
                        let remaining = (sampled_at + Duration::from_millis(9100))
                            .checked_duration_since(Instant::now()).unwrap_or_default();
                        std::thread::sleep(remaining);
                        db.execute_batch("COMMIT").unwrap();
                        release.store(true, Ordering::SeqCst);
                    });
                    received.recv_timeout(Duration::from_secs(1)).unwrap();
                    *captured.lock().unwrap() = Some((sampled_at, released, worker));
                }),
            }).is_none());
        });
    });
    let (result, served, ended) = fixture.run(&invocation, Fault::None).await;
    drop(boundary);
    let (sampled_at, released, worker) = retained.lock().unwrap().take()
        .expect("the actual final transaction hook must hold an original SQLite lock");
    let ended = Instant::from_std(ended);
    assert!(ended.duration_since(sampled_at) >= Duration::from_millis(9100));
    assert!(ended.duration_since(sampled_at) < Duration::from_secs(10));
    assert!(fixture.authority.admission.deadline().unwrap() > ended);
    worker.join().unwrap();
    let row = pending_after_wire(result, &fixture);
    assert_eq!(served.actions(), 1);
    assert!(released.load(Ordering::SeqCst));
    assert!(row.known.is_some() && row.cost.is_some() && row.terminal.is_none());
    assert_eq!(entries(&fixture.journal), vec![
        ("stargod".into(), 100, Some(100), 0, "confirmed".into())
    ]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn executor11_original_final_reader_commit_lock_is_acquired_before_last_sample_check() {
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    let retained = Arc::new(Mutex::new(None));
    let captured = retained.clone();
    let boundary = boundary("publication", move |_, owner| {
        owner.check_publication().unwrap();
        let sampled_at = owner.0.publication.lock().unwrap().as_ref().unwrap().wallet_at;
        let journal = owner.journal_path();
        let captured = captured.clone();
        SQL_BOUNDARY.with(|slot| {
            assert!(slot.borrow_mut().replace(SqlHook {
                phase:"final",
                callback:Box::new(move |path| {
                    assert_eq!(path, journal);
                    let remaining = (sampled_at + Duration::from_millis(4500))
                        .checked_duration_since(Instant::now()).unwrap_or_default();
                    std::thread::sleep(remaining);
                    assert!(Instant::now().duration_since(sampled_at) < Duration::from_secs(9));
                    let (locked, received) = std::sync::mpsc::channel();
                    let path = path.to_path_buf();
                    let worker = std::thread::spawn(move || {
                        let db = Connection::open(&path).unwrap();
                        let mode:String = db.query_row("PRAGMA journal_mode", [], |row| row.get(0)).unwrap();
                        assert_ne!(mode.to_ascii_lowercase(), "wal");
                        db.execute_batch("BEGIN DEFERRED").unwrap();
                        let pending:i64 = db.query_row(
                            "SELECT COUNT(*) FROM stonedun_attempts_v1 WHERE terminal_json IS NULL",
                            [], |row| row.get(0),
                        ).unwrap();
                        assert_eq!(pending, 1);
                        // A RESERVED writer can coexist with this SHARED reader,
                        // but cannot finish COMMIT until this reader releases.
                        let writer = Connection::open(&path).unwrap();
                        writer.busy_timeout(Duration::from_millis(1)).unwrap();
                        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
                        writer.execute_batch("ROLLBACK").unwrap();
                        let observer = Connection::open(&path).unwrap();
                        observer.busy_timeout(Duration::from_millis(1)).unwrap();
                        assert!(observer.execute_batch("BEGIN EXCLUSIVE").is_err());
                        locked.send(()).unwrap();
                        let remaining = (sampled_at + Duration::from_millis(9100))
                            .checked_duration_since(Instant::now()).unwrap_or_default();
                        std::thread::sleep(remaining);
                        db.execute_batch("COMMIT").unwrap();
                    });
                    received.recv_timeout(Duration::from_secs(1)).unwrap();
                    *captured.lock().unwrap() = Some((sampled_at, worker));
                }),
            }).is_none());
        });
    });
    let (result, served, ended) = fixture.run(&invocation, Fault::None).await;
    drop(boundary);
    let (sampled_at, worker) = retained.lock().unwrap().take().unwrap();
    let ended = Instant::from_std(ended);
    assert!(ended.duration_since(sampled_at) >= Duration::from_millis(9100));
    assert!(ended.duration_since(sampled_at) < Duration::from_secs(10));
    assert!(fixture.authority.admission.deadline().unwrap() > ended);
    worker.join().unwrap();
    let row = pending_after_wire(result, &fixture);
    assert_eq!(served.actions(), 1);
    assert!(row.known.is_some() && row.cost.is_some() && row.terminal.is_none());
    assert_eq!(entries(&fixture.journal), vec![
        ("stargod".into(), 100, Some(100), 0, "confirmed".into())
    ]);
}
#[tokio::test]
async fn stonedun17_paid_handoff_current_files_are_still_checked_after_owner_walk_consolidation() {
    for mode in 0..4 {
        let mut fixture = Fixture::new(Scenario::paid()).await;
        let invocation = fixture.invocation();
        let path = match mode {
            0 => fixture.source.join("task_params.json"),
            1 => fixture.account_path.clone(),
            2 => fixture.protected_path.clone(),
            _ => fixture.source.join("unattended_settings.json"),
        };
        let hit = Arc::new(AtomicBool::new(false));
        let captured = hit.clone();
        let boundary = boundary("handoff", move |_, owner| {
            owner.check_current().unwrap();
            captured.store(true, Ordering::SeqCst);
            let mut raw = fs::read(&path).unwrap();
            raw.push(b' ');
            fs::write(&path, raw).unwrap();
            assert!(owner.check_current().is_err());
            owner.0.control.server_time().unwrap();
            assert!(Instant::now() < owner.0.invocation.0.admission.deadline().unwrap());
        });
        let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
        drop(boundary);
        let report = result.unwrap();
        assert!(hit.load(Ordering::SeqCst));
        assert!(!report.confirmed());
        assert_eq!(served.actions(), 0);
        assert_eq!(report.evidence()["wireStarted"], false);
        assert_eq!(report.evidence()["notSentSaved"], true);
        assert_eq!(report.evidence()["receiptPending"], false);
        let rows = read_rows(&fixture.journal);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, "not_sent");
        assert_eq!(rows[0].terminal.as_ref().unwrap()["kind"], "ActorBeforeWire");
        assert_eq!(entries(&fixture.journal), vec![
            ("stargod".into(),100,None,0,"cancelled".into())
        ]);
    }
}

fn clock29_view(fixture: &Fixture, mode: u8) -> Result<(), Cause> {
    let admission = &fixture.authority.admission;
    match mode {
        0 => admission.clock_precheck(
            &fixture.actor.codec, fixture.actor.session_nonce, fixture.actor.latest_role.as_ref(),
        ),
        1 => admission.check_actor(
            &fixture.actor.codec, fixture.actor.session_nonce, fixture.actor.latest_role.as_ref(),
            fixture.actor.native_clock.as_ref(), fixture.actor.activity_epoch.load(Ordering::SeqCst),
        ).map(|_| ()),
        _ => admission.check_control_actor(
            &fixture.actor.codec, fixture.actor.session_nonce, fixture.actor.latest_role.as_ref(),
            fixture.actor.native_clock.as_ref(), fixture.actor.activity_epoch.load(Ordering::SeqCst),
        ).map(|_| ()),
    }
}

#[tokio::test]
async fn stonedun29_clock_views_keep_one_final_full_current_check() {
    use crate::login::service::stonedun_read_admission::CURRENT29_CHECKS;
    for mode in 0..3 {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        CURRENT29_CHECKS.with(|count| count.set(0));
        clock29_view(&fixture, mode).unwrap();
        assert_eq!(CURRENT29_CHECKS.with(std::cell::Cell::get), 1, "{mode}");
        fixture.no_bytes().await;
        assert!(!fixture.journal.exists());
    }
}

#[tokio::test]
async fn stonedun29_source_edit_during_clock_view_refuses_before_any_io_with_live_time() {
    use crate::login::service::stonedun_read_admission::CLOCK29_CURRENT_HOOK;
    for mode in 0..3 {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        clock29_view(&fixture, mode).unwrap();
        let (control, _) = fixture.authority.admission.check_control_actor(
            &fixture.actor.codec, fixture.actor.session_nonce, fixture.actor.latest_role.as_ref(),
            fixture.actor.native_clock.as_ref(), fixture.actor.activity_epoch.load(Ordering::SeqCst),
        ).unwrap();
        let path = fixture.source.join("task_params.json");
        let mut changed = fs::read(&path).unwrap();
        changed.push(b' ');
        let expected = changed.clone();
        let output = path.clone();
        let hit = Arc::new(AtomicBool::new(false));
        let captured = hit.clone();
        CLOCK29_CURRENT_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace(Box::new(move || {
                fs::write(&output, changed).unwrap();
                captured.store(true, Ordering::SeqCst);
            })).is_none());
        });
        assert_eq!(clock29_view(&fixture, mode), Err(Cause::ScopeChanged), "{mode}");
        assert!(hit.load(Ordering::SeqCst), "{mode}");
        assert!(CLOCK29_CURRENT_HOOK.with(|slot| slot.borrow().is_none()));
        control.server_time().unwrap();
        assert!(Instant::now() < fixture.authority.admission.deadline().unwrap());
        fixture.no_bytes().await;
        assert!(!fixture.journal.exists());
        assert!(!fixture.root.path().join("free-rewards-v1.sqlite3").exists());
        assert_eq!(fs::read(&path).unwrap(), expected);
    }
}

#[tokio::test]
async fn stonedun32_after_mark_sent_source_edit_is_checked_before_original_receive() {
    use crate::transport::stonedun_native_read::actor::FIXED32_AFTER_SENT_HOOK;
    for mode in 0..3 {
        let mut fixture = Fixture::new(Scenario::free_sweep()).await;
        let invocation = fixture.invocation();
        let cursor = fixture.actor.sequence;
        let path = match mode {
            0 => fixture.source.join("task_params.json"),
            1 => fixture.account_path.clone(),
            _ => fixture.protected_path.clone(),
        };
        let mut changed = fs::read(&path).unwrap();
        changed.push(b' ');
        let expected = changed.clone();
        let output = path.clone();
        let hit = Arc::new(AtomicBool::new(false));
        let captured = hit.clone();
        FIXED32_AFTER_SENT_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace(Box::new(move || {
                fs::write(&output, changed).unwrap();
                captured.store(true, Ordering::SeqCst);
            })).is_none());
        });
        let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
        assert!(hit.load(Ordering::SeqCst));
        assert!(FIXED32_AFTER_SENT_HOOK.with(|slot| slot.borrow().is_none()));
        assert_eq!(result.err().expect("edited source must refuse").cause, Cause::ScopeChanged);
        assert_eq!(fixture.actor.sequence, cursor);
        assert_eq!(served.actions(), 0);
        assert!(!fixture.journal.exists());
        assert_eq!(fs::read(&path).unwrap(), expected);
    }
}

#[tokio::test]
async fn stonedun32_after_mark_sent_cancellation_stops_before_original_receive() {
    use crate::transport::stonedun_native_read::actor::FIXED32_AFTER_SENT_HOOK;
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let cursor = fixture.actor.sequence;
    let cancel = fixture.authority.cancel.clone();
    FIXED32_AFTER_SENT_HOOK.with(|slot| {
        assert!(slot.borrow_mut().replace(Box::new(move || cancel.cancel())).is_none());
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    assert!(FIXED32_AFTER_SENT_HOOK.with(|slot| slot.borrow().is_none()));
    assert_eq!(result.err().expect("cancelled read must refuse").cause, Cause::Cancelled);
    assert_eq!(fixture.actor.sequence, cursor);
    assert_eq!(served.actions(), 0);
    assert!(!fixture.journal.exists());
}

#[tokio::test]
async fn stonedun34_same_invocation_retains_funding_config_but_rechecks_each_use() {
    use crate::economic_callers::stonedun_origin06::SOURCE30_WALKS;
    let mut fixture = Fixture::new(Scenario::paid()).await;
    let invocation = fixture.invocation();
    SOURCE30_WALKS.with(|count| count.set(0));
    let first = invocation.original_funding().unwrap();
    assert_eq!(SOURCE30_WALKS.with(std::cell::Cell::get), 2);
    let second = invocation.original_funding().unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(SOURCE30_WALKS.with(std::cell::Cell::get), 3);
    assert!(invocation.0.funding.get().unwrap().is_ok());
    fixture.no_bytes().await;
    assert!(!fixture.journal.exists());
}

#[tokio::test]
async fn stonedun34_cold_and_warm_funding_refuse_real_edits_at_final_current() {
    use crate::economic_callers::stonedun_origin06::SOURCE30_CURRENT_HOOK;
    for warm in [false, true] {
        for mode in 0..3 {
            let mut fixture = Fixture::new(Scenario::paid()).await;
            let invocation = fixture.invocation();
            if warm { invocation.original_funding().unwrap(); }
            let path = match mode {
                0 => fixture.source.join("task_params.json"),
                1 => fixture.account_path.clone(),
                _ => fixture.protected_path.clone(),
            };
            let mut changed = fs::read(&path).unwrap();
            changed.push(b' ');
            let expected = changed.clone();
            let output = path.clone();
            let hit = Arc::new(AtomicBool::new(false));
            let captured = hit.clone();
            SOURCE30_CURRENT_HOOK.with(|slot| {
                assert!(slot.borrow_mut().replace(Box::new(move || {
                    fs::write(&output, changed).unwrap();
                    captured.store(true, Ordering::SeqCst);
                })).is_none());
            });
            assert!(invocation.original_funding().is_err());
            assert!(hit.load(Ordering::SeqCst));
            assert!(SOURCE30_CURRENT_HOOK.with(|slot| slot.borrow().is_none()));
            assert!(invocation.original_funding().is_err());
            assert_eq!(invocation.0.funding.get().unwrap().is_ok(), warm);
            fixture.no_bytes().await;
            assert!(!fixture.journal.exists());
            assert_eq!(fs::read(&path).unwrap(), expected);
        }
    }
}

#[tokio::test]
async fn stonedun34_action_check_keeps_pre_drain_and_final_full_current_only() {
    use crate::login::service::stonedun_read_admission::CURRENT29_CHECKS;
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let hit = Arc::new(AtomicBool::new(false));
    let captured = hit.clone();
    let cancel = fixture.authority.cancel.clone();
    let boundary = boundary("owner", move |actor, owner| {
        CURRENT29_CHECKS.with(|count| count.set(0));
        let mut check = ActionCheck { actor, owner:owner.clone() };
        check.recheck().unwrap();
        assert_eq!(CURRENT29_CHECKS.with(std::cell::Cell::get), 2);
        owner.0.control.server_time().unwrap();
        assert!(Instant::now() < owner.0.invocation.0.admission.deadline().unwrap());
        captured.store(true, Ordering::SeqCst);
        cancel.cancel();
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    refused(result);
    assert!(hit.load(Ordering::SeqCst));
    assert_eq!(served.actions(), 0);
    assert!(!fixture.journal.exists());
}

#[tokio::test]
async fn stonedun34_action_check_detects_source_edit_in_final_control_calculation() {
    use crate::login::service::stonedun_read_admission::CLOCK29_CURRENT_HOOK;
    let mut fixture = Fixture::new(Scenario::free_sweep()).await;
    let invocation = fixture.invocation();
    let path = fixture.source.join("task_params.json");
    let mut changed = fs::read(&path).unwrap();
    changed.push(b' ');
    let expected = changed.clone();
    let output = path.clone();
    let hit = Arc::new(AtomicBool::new(false));
    let captured = hit.clone();
    let boundary = boundary("owner", move |actor, owner| {
        CLOCK29_CURRENT_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace(Box::new(move || {
                fs::write(&output, changed).unwrap();
                captured.store(true, Ordering::SeqCst);
            })).is_none());
        });
        let mut check = ActionCheck { actor, owner:owner.clone() };
        assert!(check.recheck().is_err());
        assert!(CLOCK29_CURRENT_HOOK.with(|slot| slot.borrow().is_none()));
        owner.0.control.server_time().unwrap();
        assert!(Instant::now() < owner.0.invocation.0.admission.deadline().unwrap());
    });
    let (result, served, _) = fixture.run(&invocation, Fault::BeforeOnly).await;
    drop(boundary);
    refused(result);
    assert!(hit.load(Ordering::SeqCst));
    assert_eq!(served.actions(), 0);
    assert!(!fixture.journal.exists());
    assert_eq!(fs::read(&path).unwrap(), expected);
}
