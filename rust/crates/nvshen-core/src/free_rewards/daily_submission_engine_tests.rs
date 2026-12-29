use super::*;
use crate::{
    codec::Codec,
    free_rewards::{
        task_rewards::tests::{frame, role, role_frame, signed, DURABLE_BOUNDARY},
        Kind,
    },
    receipts::{FreeAction, Journal},
    settings::Store,
    tasks::ExecutionAdmission,
    transport::Session,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;

const NOW: i64 = 1793621877;

#[path = "daily_submission_journal_tests.rs"]
mod journal_pairing;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    Stable,
    AckOnly,
    WrongId,
    Tail,
    Eof,
    Partial,
    SecondUnknown,
    CancelAfterFirst,
    QueueWait,
    RoleAtPreflight,
    DayAtPreflight,
    RollbackAtPreflight,
}

pub(crate) struct Harness {
    session: Option<Arc<Session>>,
    pub(crate) journal: Journal,
    pub(crate) original: ExecutionAdmission,
    pub(crate) store: Store,
    pub(crate) revision: Option<String>,
    pub(crate) source: tempfile::TempDir,
    pub(crate) destination: tempfile::TempDir,
    pub(crate) cancel: CancellationToken,
    pub(crate) identity: String,
    queued: Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    peer: tokio::task::JoinHandle<Vec<(u16, Value)>>,
}

impl Harness {
    pub(crate) async fn new(fault: Fault, row: Value, ready_count: usize) -> Self {
        Self::with_imported_lock(fault, row, ready_count, false).await
    }

    async fn with_imported_lock(
        fault: Fault,
        row: Value,
        ready_count: usize,
        seed_original_lock: bool,
    ) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        if seed_original_lock {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(source.path().join("unattended.lock"))
                .unwrap();
        }
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(
                &json!({"dailytask":row,"mainquest":{"max_claim":50,"dry_run":false}}),
            )
            .unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let path = destination.path().join("free-rewards-v1.sqlite3");
        let original = ExecutionAdmission::load(&store, saved.revision.as_deref(), &path).unwrap();
        let journal = Journal::new(&path);
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let cancel = CancellationToken::new();
        let peer_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let queued = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let peer_queue = Arc::clone(&queued);
        let peer = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            socket.read_exact(&mut preamble).await.unwrap();
            let mut signature = None;
            let mut index = 0;
            let mut mutations = vec![];
            let mut claimed = BTreeSet::new();
            let started = std::time::Instant::now();
            let daily = crate::tasks::daily_task_ids();
            let available: BTreeSet<u32> = daily.iter().copied().take(ready_count).collect();
            let mut reads = 0;
            while let Ok(length) = socket.read_u32().await {
                let mut bytes = vec![0; length as usize];
                if socket.read_exact(&mut bytes).await.is_err() {
                    break;
                }
                let Some((command, value)) = signed(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                let reply = match command {
                    1199 => {
                        if index == 1 {
                            socket.write_all(&role_frame(&codec)).await.unwrap();
                        }
                        socket
                            .write_all(&frame(
                                &codec,
                                10302,
                                &json!({
                                    "lev":67,"coin":0,"activity":20
                                }),
                            ))
                            .await
                            .unwrap();
                        json!({"time":NOW+started.elapsed().as_secs() as i64})
                    }
                    10400 => {
                        reads += 1;
                        if reads == 2 && fault == Fault::RoleAtPreflight {
                            let mut value: Value = codec.schema.recv["10301"]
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
                            value["rid"] = json!(8);
                            value["srv_id"] = json!("ns_300");
                            value["name"] = json!("Fixture");
                            socket
                                .write_all(&frame(&codec, 10301, &value))
                                .await
                                .unwrap();
                        }
                        if reads == 2
                            && matches!(fault, Fault::DayAtPreflight | Fault::RollbackAtPreflight)
                        {
                            let time = if fault == Fault::DayAtPreflight {
                                NOW + 86400
                            } else {
                                NOW - 20
                            };
                            socket
                                .write_all(&frame(&codec, 1199, &json!({"time":time})))
                                .await
                                .unwrap();
                        }
                        if fault == Fault::QueueWait {
                            peer_queue.0.notify_one();
                            peer_queue.1.notified().await;
                        }
                        let mut rows: Vec<Value> = daily
                            .iter()
                            .map(|id| {
                                json!({
                                    "id":id,"finish":if claimed.contains(id) {2}
                                        else if available.contains(id) {1}else{0},
                                    "progress":[],"accept_time":10
                                })
                            })
                            .collect();
                        rows.push(json!({"id":12345,"finish":1,"progress":[],"accept_time":10}));
                        json!({"quest_list":rows})
                    }
                    10406 => {
                        let id = value["id"].as_u64().unwrap() as u32;
                        assert!(available.contains(&id));
                        assert!(!claimed.contains(&id));
                        mutations.push((command, value.clone()));
                        if fault == Fault::Eof {
                            break;
                        }
                        if fault == Fault::Partial {
                            socket.write_all(&[0, 0, 0, 20, 40]).await.unwrap();
                            break;
                        }
                        if fault != Fault::AckOnly
                            && !(fault == Fault::SecondUnknown && mutations.len() == 2)
                        {
                            claimed.insert(id);
                        }
                        if fault == Fault::CancelAfterFirst {
                            peer_cancel.cancel();
                        }
                        let ack = json!({"flag":1,"id":if fault==Fault::WrongId {id+100}else{id},"msg":""});
                        if fault == Fault::Tail {
                            let mut encoded =
                                crate::codec::encode_fields(&codec.schema.recv["10406"], &ack, 0)
                                    .unwrap();
                            encoded.push(17);
                            socket
                                .write_all(&crate::codec::frame(10406, &encoded).unwrap())
                                .await
                                .unwrap();
                            continue;
                        }
                        ack
                    }
                    other => {
                        panic!("dailytask must not request chest/achievement/extra command {other}")
                    }
                };
                if socket
                    .write_all(&frame(&codec, command, &reply))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            mutations
        });
        let session = Arc::new(
            Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        Self {
            session: Some(session),
            journal,
            original,
            store,
            revision: saved.revision,
            source,
            destination,
            cancel,
            identity,
            peer,
            queued,
        }
    }

    pub(crate) fn take_session(&mut self) -> Session {
        Arc::try_unwrap(self.session.take().unwrap()).ok().unwrap()
    }

    fn session(&self) -> &Session {
        self.session.as_deref().unwrap()
    }

    fn admission(&self) -> crate::economic_callers::DailySubmissionAdmission {
        self.original
            .daily_submission_admission("fixture", "gjx", &role())
            .unwrap()
    }

    async fn alias(&self) -> ResultSummary {
        let held = self.admission();
        let engine =
            Engine::new(self.session(), &self.journal, &self.identity, &self.cancel).unwrap();
        engine.daily_submission(&held, &role()).await
    }

    pub(crate) async fn finish(self) -> (Vec<(u16, Value)>, tempfile::TempDir) {
        if let Some(session) = &self.session {
            session.close().await;
        }
        let writes = self.peer.await.unwrap();
        (writes, self.destination)
    }
}

fn states(path: &std::path::Path) -> Vec<(String, String)> {
    if !path.exists() {
        return vec![];
    }
    let db = rusqlite::Connection::open(path).unwrap();
    let mut statement = db
        .prepare("SELECT task,state FROM free_reward_receipts ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[tokio::test]
async fn alias_uses_only_earned_daily_submissions_with_original_fixed_limit() {
    let h = Harness::new(Fault::Stable, json!({"only_ready":false,"stop_at":0}), 13).await;
    let result = h.alias().await;
    let (writes, destination) = h.finish().await;
    assert_eq!(result.task, "dailytask");
    assert_eq!(result.kind, Kind::Completed);
    assert_eq!(result.done, 13);
    assert_eq!(writes.len(), 13);
    assert!(writes.iter().all(|(command, value)| *command == 10406
        && crate::tasks::daily_task_ids().contains(&(value["id"].as_u64().unwrap() as u32))));
    let rows = states(&destination.path().join("free-rewards-v1.sqlite3"));
    assert_eq!(rows.len(), 13);
    assert!(rows
        .iter()
        .all(|row| row == &("mainquest".into(), "confirmed".into())));
}

#[tokio::test]
async fn preview_preserves_hidden_dry_without_journal_or_write_and_does_not_claim() {
    let h = Harness::new(
        Fault::Stable,
        json!({
            "only_ready":false,"stop_at":0,"dry_run":true,"claim_chest":false,"unknown":0
        }),
        13,
    )
    .await;
    let raw = std::fs::read(h.source.path().join("task_params.json")).unwrap();
    let result = h.alias().await;
    let after = std::fs::read(h.source.path().join("task_params.json")).unwrap();
    let (writes, destination) = h.finish().await;
    assert_eq!(after, raw);
    assert_eq!(result.kind, Kind::Queried);
    assert_eq!(result.done, 0);
    assert!(writes.is_empty());
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
}

#[tokio::test]
async fn confirmed_alias_and_mainquest_share_receipts_and_no_second_submission() {
    let h = Harness::new(Fault::Stable, json!({}), 1).await;
    let first = h.alias().await;
    let main = Engine::new(h.session(), &h.journal, &h.identity, &h.cancel)
        .unwrap()
        .task_rewards(false, 50, false, &role())
        .await;
    let again = h.alias().await;
    let (writes, destination) = h.finish().await;
    assert_eq!((first.done, main.done, again.done), (1, 0, 0));
    assert_eq!(writes, vec![(10406, json!({"id":90000}))]);
    assert_eq!(
        states(&destination.path().join("free-rewards-v1.sqlite3")),
        vec![("mainquest".into(), "confirmed".into())]
    );
}

#[tokio::test]
async fn canonical_pending_and_attempted_rows_survive_restart_and_block_every_alias() {
    for prepared in [false, true] {
        let h = Harness::new(Fault::Stable, json!({}), 1).await;
        let mut permit = h
            .journal
            .reserve(
                &h.identity,
                FreeAction::DailyTask(90000),
                "daily",
                NOW - 86400,
                &json!({"original":true}),
            )
            .unwrap();
        if prepared {
            permit.prepare_send(NOW - 86400).unwrap();
        }
        drop(permit);
        let original = states(&h.destination.path().join("free-rewards-v1.sqlite3"));
        let result = h.alias().await;
        let reopened = Journal::new(&h.destination.path().join("free-rewards-v1.sqlite3"));
        let main = Engine::new(h.session(), &reopened, &h.identity, &h.cancel)
            .unwrap()
            .task_rewards(false, 50, false, &role())
            .await;
        let daily = Engine::new(h.session(), &reopened, &h.identity, &h.cancel)
            .unwrap()
            .daily_activity(false, false, &role())
            .await;
        let (writes, destination) = h.finish().await;
        assert!(writes.is_empty());
        assert_eq!((result.kind, main.kind), (Kind::Failed, Kind::Failed));
        assert_eq!(daily.kind, Kind::Failed);
        assert_eq!(
            states(&destination.path().join("free-rewards-v1.sqlite3")),
            original
        );
    }
}

#[tokio::test]
async fn ack_only_wrong_identity_tail_partial_and_eof_never_confirm_or_retry() {
    for fault in [
        Fault::AckOnly,
        Fault::WrongId,
        Fault::Tail,
        Fault::Partial,
        Fault::Eof,
    ] {
        let h = Harness::new(fault, json!({}), 1).await;
        let result = h.alias().await;
        let (writes, destination) = h.finish().await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 0);
        assert_eq!(writes.len(), 1);
        assert_eq!(
            states(&destination.path().join("free-rewards-v1.sqlite3")),
            vec![("mainquest".into(), "attempted".into())]
        );
    }
}

#[tokio::test]
async fn later_unknown_retains_independently_confirmed_prefix_without_replaying_either() {
    let h = Harness::new(Fault::SecondUnknown, json!({}), 2).await;
    let result = h.alias().await;
    let retry = h.alias().await;
    let (writes, destination) = h.finish().await;
    assert_eq!(result.kind, Kind::Failed);
    assert_eq!(result.done, 1);
    assert_eq!(retry.kind, Kind::Failed);
    assert_eq!(retry.done, 0);
    assert_eq!(writes.len(), 2);
    let rows = states(&destination.path().join("free-rewards-v1.sqlite3"));
    assert_eq!(rows.iter().filter(|row| row.1 == "confirmed").count(), 1);
    assert_eq!(rows.iter().filter(|row| row.1 == "attempted").count(), 1);
}

#[tokio::test]
async fn cancellation_after_native_attempt_preserves_unknown_and_stops_the_next_target() {
    let h = Harness::new(Fault::CancelAfterFirst, json!({}), 2).await;
    let result = h.alias().await;
    let (writes, destination) = h.finish().await;
    assert_eq!(result.kind, Kind::Failed);
    assert_eq!(result.done, 0);
    assert_eq!(writes.len(), 1);
    assert!(states(&destination.path().join("free-rewards-v1.sqlite3"))
        .iter()
        .any(|row| row.1 == "attempted"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn original_settings_are_rechecked_after_both_real_sqlite_waits() {
    for prepared in [false, true] {
        for drift in ["settings", "source", "legacy", "cancel"] {
            let h = if drift == "source" {
                Harness::with_imported_lock(Fault::Stable, json!({}), 1, true).await
            } else {
                Harness::new(Fault::Stable, json!({}), 1).await
            };
            let held = h.admission();
            let path = h.destination.path().join("free-rewards-v1.sqlite3");
            let foreign = crate::spending::identity("foreign", "gjx", 9, "ns_300").unwrap();
            drop(
                h.journal
                    .reserve(
                        &foreign,
                        FreeAction::DailyTask(90000),
                        "seed",
                        NOW,
                        &json!({"foreign":true}),
                    )
                    .unwrap(),
            );
            let (start, wait_start) = std::sync::mpsc::channel();
            let (ready, wait_ready) = std::sync::mpsc::channel();
            let store = h.store.clone();
            let revision = h.revision.clone();
            let cancel_during_wait = h.cancel.clone();
            let legacy_path = h.source.path().join("unattended.json");
            let legacy_identity = h.identity.clone();
            let other = tempfile::tempdir().unwrap();
            std::fs::write(
                other.path().join("task_params.json"),
                br#"{"dailytask":{}}"#,
            )
            .unwrap();
            let path_copy = path.clone();
            let blocker = std::thread::spawn(move || {
                wait_start.recv().unwrap();
                let db = rusqlite::Connection::open(path_copy).unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                ready.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
                match drift {
                    "settings" => {
                        store.inject_external_change_for_test(revision.as_deref(),|document| {
                            document["params"]["dailytask"]["stop_at"]=json!(0);
                        }).unwrap();
                    }
                    "source" => {
                        let changed=other.path().canonicalize().unwrap();
                        store.inject_external_change_for_test(revision.as_deref(),|document| {
                            document["legacySource"]=json!(changed);
                        }).unwrap();
                    }
                    "legacy" => {
                        std::fs::write(
                            legacy_path,
                            serde_json::to_vec(&json!({
                                "schema":1,"enabled":false,"roles":{(legacy_identity):{
                                    "daily_state":"done","daily_blocked":{"actdaily":"unknown"}
                                }}
                            }))
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    _ => cancel_during_wait.cancel(),
                }
                db.execute_batch("COMMIT").unwrap();
            });
            let session = Arc::clone(h.session.as_ref().unwrap());
            let journal = h.journal.clone();
            let identity = h.identity.clone();
            let cancel = h.cancel.clone();
            let result = tokio::task::spawn_blocking(move || {
                DURABLE_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some((
                        prepared,
                        Box::new(move || {
                            start.send(()).unwrap();
                            wait_ready.recv().unwrap();
                        }),
                    ))
                });
                let result = tokio::runtime::Handle::current().block_on(async {
                    Engine::new(&session, &journal, &identity, &cancel)
                        .unwrap()
                        .daily_submission(&held, &role())
                        .await
                });
                DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
                result
            })
            .await
            .unwrap();
            blocker.join().unwrap();
            let (writes, destination) = h.finish().await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert!(writes.is_empty());
            let rows = states(&destination.path().join("free-rewards-v1.sqlite3"));
            assert!(rows
                .iter()
                .any(|row| row == &("mainquest".into(), "not_sent".into())));
            assert!(rows
                .iter()
                .any(|row| row == &("mainquest".into(), "reserved".into())));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn final_socket_owner_rechecks_settings_after_the_guard_was_queued() {
    let h = Harness::new(Fault::QueueWait, json!({}), 1).await;
    let held = h.admission();
    let engine = Engine::new(h.session(), &h.journal, &h.identity, &h.cancel).unwrap();
    let (scope, constraints) = engine.basic_scope(&role()).await.unwrap();
    constraints.require_daily_submission(held, &role()).unwrap();
    let guard = engine.basic_guard(&scope, &constraints).await.unwrap();
    let mut permit = h
        .journal
        .reserve(
            &h.identity,
            FreeAction::DailyTask(90000),
            "daily",
            guard.server_time(),
            &json!({"kind":"daily-submission-final-queue-fixture"}),
        )
        .unwrap();
    permit.prepare_send(guard.server_time()).unwrap();
    let reader_session = Arc::clone(h.session.as_ref().unwrap());
    let reader_cancel = h.cancel.clone();
    let reader = tokio::spawn(async move {
        reader_session
            .request(
                &Codec::new(crate::PROTOCOL).unwrap(),
                crate::transport::RequestSpec {
                    command: 10400,
                    expected: 10400,
                    effect: crate::transport::Effect::ReadOnly,
                    timeout: Duration::from_secs(5),
                },
                &json!({}),
                &reader_cancel,
            )
            .await
    });
    h.queued.0.notified().await;
    let edit = async {
        tokio::time::sleep(Duration::from_millis(80)).await;
        h.store.inject_external_change_for_test(h.revision.as_deref(),|document| {
            document["params"]["dailytask"]["stop_at"]=json!(0);
        }).unwrap();
        h.queued.1.notify_one();
    };
    let (sent, ()) = tokio::join!(
        permit.send_prepared_guarded(h.session(), &guard, &h.cancel),
        edit,
    );
    let read = reader.await.unwrap();
    drop(permit);
    let (writes, destination) = h.finish().await;
    assert!(read.is_ok());
    assert!(sent.err().unwrap().not_sent);
    assert!(writes.is_empty());
    assert_eq!(
        states(&destination.path().join("free-rewards-v1.sqlite3")),
        vec![("mainquest".into(), "not_sent".into())]
    );
}

#[tokio::test]
async fn changed_native_role_day_or_clock_between_quote_and_handoff_remains_unsent() {
    for fault in [
        Fault::RoleAtPreflight,
        Fault::DayAtPreflight,
        Fault::RollbackAtPreflight,
    ] {
        let h = Harness::new(fault, json!({}), 1).await;
        let result = h.alias().await;
        let (writes, destination) = h.finish().await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 0);
        assert!(writes.is_empty());
        assert_eq!(
            states(&destination.path().join("free-rewards-v1.sqlite3")),
            vec![("mainquest".into(), "not_sent".into())]
        );
    }
}
