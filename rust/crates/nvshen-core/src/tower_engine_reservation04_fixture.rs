//! New04 loopback peer; old fixtures and their deadlines stay unchanged.
use super::*;
use std::sync::{
    atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicUsize, Ordering},
    Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockReply {
    Advancing,
    Frozen,
    Rollback,
    NewDay,
    Failed,
    RoleChanged,
    QuotaExcursion,
    DailyExcursion,
    WalletExcursion,
    CombatExcursion,
}

pub(crate) struct Control {
    released: AtomicBool,
    reply: AtomicU8,
    unknown_buy: AtomicBool,
    queries: AtomicUsize,
    first_wire_queries: AtomicUsize,
    last_time: AtomicI64,
}

impl Control {
    fn new() -> Self {
        Self {
            released: AtomicBool::new(false),
            reply: AtomicU8::new(0),
            unknown_buy: AtomicBool::new(false),
            queries: AtomicUsize::new(0),
            first_wire_queries: AtomicUsize::new(usize::MAX),
            last_time: AtomicI64::new(NOW),
        }
    }

    pub(crate) fn release(&self, reply: ClockReply, unknown_buy: bool) {
        self.reply.store(
            match reply {
                ClockReply::Advancing => 0,
                ClockReply::Frozen => 1,
                ClockReply::Rollback => 2,
                ClockReply::NewDay => 3,
                ClockReply::Failed => 4,
                ClockReply::RoleChanged => 5,
                ClockReply::QuotaExcursion => 6,
                ClockReply::DailyExcursion => 7,
                ClockReply::WalletExcursion => 8,
                ClockReply::CombatExcursion => 9,
            },
            Ordering::SeqCst,
        );
        self.unknown_buy.store(unknown_buy, Ordering::SeqCst);
        self.released.store(true, Ordering::SeqCst);
    }

    pub(crate) fn queries(&self) -> usize {
        self.queries.load(Ordering::SeqCst)
    }

    pub(crate) fn first_wire_queries(&self) -> Option<usize> {
        let count = self.first_wire_queries.load(Ordering::SeqCst);
        (count != usize::MAX).then_some(count)
    }

    fn mark_wire(&self) {
        if self.released.load(Ordering::SeqCst) {
            let count = self.queries.load(Ordering::SeqCst);
            let _ = self.first_wire_queries.compare_exchange(
                usize::MAX, count, Ordering::SeqCst, Ordering::SeqCst,
            );
        }
    }
}

#[cfg(windows)]
pub(crate) async fn new() -> (Harness, Arc<Control>) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let mut original = row();
    original["sweep_to"] = json!(55);
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"tower":original})).unwrap(),
    ).unwrap();
    let mut care = crate::care::defaults();
    care["spending"] = serde_json::to_value(crate::spending::Policy::default()).unwrap();
    std::fs::write(
        source.path().join("unattended_settings.json"),
        serde_json::to_vec(&care).unwrap(),
    ).unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let admission = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    let seeded = seed(State::default());
    let started = StdInstant::now();
    peer.write_all(&seeded).await.unwrap();
    tokio::time::timeout(Duration::from_secs(8), actor.stream.readable())
        .await.unwrap().unwrap();
    actor.drain_scope_input().unwrap();
    let actor = tokio::spawn(actor.run());
    let control = Arc::new(Control::new());
    let retained = Arc::clone(&control);
    let peer = tokio::spawn(async move {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut state = State::default();
        let mut trace = Trace { commands: vec![], mutations: vec![] };
        let mut signed = false;
        loop {
            let received = tokio::time::timeout(Duration::from_secs(60), wire(&mut peer))
                .await.expect("Tower04 fixture must close after its selected hold");
            let (command, body) = match received {
                Ok(value) => value,
                Err(error) if matches!(
                    error.kind(),
                    std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                ) => break,
                Err(error) => panic!("Tower04 fixture wire: {error}"),
            };
            if command == 1197 {
                assert!(!signed);
                assert_eq!(body.len(), 44);
                signed = true;
                continue;
            }
            assert_eq!(signed, needs_signature(command));
            signed = false;
            trace.commands.push(command);
            let output = match command {
                11320 => {
                    assert!(body.is_empty());
                    quota(state)
                }
                10400 => {
                    assert!(body.is_empty());
                    daily(state)
                }
                20030 => {
                    assert!(body.is_empty());
                    frame(20030, json!({"is_in_combat":0}))
                }
                10300 => {
                    assert!(body.is_empty());
                    wallet(state)
                }
                1199 => {
                    assert!(body.is_empty());
                    let released = retained.released.load(Ordering::SeqCst);
                    let reply = retained.reply.load(Ordering::SeqCst);
                    if released {
                        retained.queries.fetch_add(1, Ordering::SeqCst);
                    }
                    if released && reply == 4 {
                        break;
                    }
                    let real_time = NOW + i64::try_from(started.elapsed().as_secs()).unwrap();
                    let previous = retained.last_time.load(Ordering::SeqCst);
                    let time = if released {
                        match reply {
                            1 => previous,
                            2 => previous - 1,
                            3 => real_time + 86400,
                            _ => real_time,
                        }
                    } else {
                        real_time
                    };
                    retained.last_time.store(time, Ordering::SeqCst);
                    let mut output = Vec::new();
                    if released {
                        match reply {
                            5 => output.extend(role_frame(8)),
                            6 => {
                                let mut changed = state;
                                changed.count += 1;
                                output.extend(quota(changed));
                                output.extend(quota(state));
                            }
                            7 => {
                                let mut changed = state;
                                changed.daily += 1;
                                output.extend(daily(changed));
                                output.extend(daily(state));
                            }
                            8 => {
                                for gold in [state.gold - 1, state.gold] {
                                    output.extend(frame(
                                        10305, json!({"assets":[{"label":3,"val":gold}]}),
                                    ));
                                }
                            }
                            9 => {
                                output.extend(frame(20030, json!({"is_in_combat":1})));
                                output.extend(frame(20030, json!({"is_in_combat":0})));
                            }
                            _ => {}
                        }
                    }
                    output.extend(frame(1199, json!({"time":time})));
                    output
                }
                11324 => {
                    assert_eq!(body, codec.encode(11324, &json!({"tower":55})).unwrap());
                    assert!(state.count > 0);
                    retained.mark_wire();
                    trace.mutations.push(command);
                    assert!(trace.mutations.len() <= 4);
                    state.count -= 1;
                    state.daily += 1;
                    frame(
                        11324,
                        json!({"result":1,"msg":"","count":state.count,"buy_count":state.bought}),
                    )
                }
                11321 => {
                    assert!(body.is_empty());
                    assert_eq!(state.count, 0);
                    assert_eq!(state.bought, 0);
                    retained.mark_wire();
                    trace.mutations.push(command);
                    assert!(trace.mutations.len() <= 4);
                    if retained.unknown_buy.load(Ordering::SeqCst) {
                        break;
                    }
                    state.count = 1;
                    state.bought = 1;
                    state.gold -= 20;
                    frame(
                        11321,
                        json!({"result":1,"msg":"","count":state.count,"buy_count":state.bought}),
                    )
                }
                other => panic!("unexpected Tower04 fixture command {other}"),
            };
            peer.write_all(&output).await.unwrap();
        }
        assert!(!signed);
        trace
    });
    let cancel = CancellationToken::new();
    let clock = session.observe_clock_for(
        &cancel, crate::run_scope::NativeClockUse::Observation,
    ).await.unwrap();
    let role = crate::login::gateway::Role {
        rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80,
    };
    let scope = crate::run_scope::RunScope::from_native(&session, &role, NOW, &clock).unwrap();
    (
        Harness {
            session, cancel, source, destination, store,
            revision: saved.revision, admission, role, scope, clock,
            queue_ready: None, queue_release: None, actor, peer,
        },
        control,
    )
}
