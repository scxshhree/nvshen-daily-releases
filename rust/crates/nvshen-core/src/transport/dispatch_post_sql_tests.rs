use super::*;
use crate::receipts::dispatch_claim::mutations::native_gate_fixture;

fn state(path: &std::path::Path) -> (String, Option<String>) {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT state,after_json FROM dispatch_claim_receipts_v1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

#[tokio::test]
async fn dispatch_post_sql_original_actor_issues_a_current_capture_without_any_send() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (_permit, handoff) = native_gate_fixture(&selection, &binding);
    let commands = input.commands.lock().unwrap().clone();
    let observed = input
        .session
        .recheck_dispatch_post_sql(&before, &draft, &binding, handoff, &input.authority.cancel)
        .await
        .unwrap();
    observed.check_current(&input.session).unwrap();
    assert_eq!(observed.evidence()["originalActorDrainEstablished"], true);
    assert_eq!(observed.evidence()["grantsWireAuthority"], false);
    assert_eq!(*input.commands.lock().unwrap(), commands);
    assert_eq!(state(selection.journal_path()), ("attempted".into(), None));
    assert!(binding.guard().wire_assets().is_none());
    input.close().await;
}

#[tokio::test]
async fn dispatch_post_sql_foreign_saved_owner_or_guard_cannot_consume_the_original_capture() {
    for fault in ["saved", "guard", "draft", "duplicate-query-owner"] {
        let input = input(Entry::Manual, Fault::None).await;
        let mut before = input.before().await.unwrap();
        let (draft, binding) = input.prepared_assignment(&before).await;
        let selection = before.saved.receipt_selection(&draft).unwrap();
        let (_permit, handoff) = native_gate_fixture(&selection, &binding);
        let commands = input.commands.lock().unwrap().clone();
        let mut given_draft = draft.clone();
        let mut given_binding = binding.clone();
        match fault {
            "saved" => {
                let foreign = fixture::input(Entry::Manual, Fault::None).await;
                before.saved = foreign.before().await.unwrap().saved;
                foreign.close().await;
            }
            "guard" => {
                let guard = input
                    .scope
                    .prepare(
                        &input.session,
                        &Constraints::role_day(),
                        &input.authority.cancel,
                    )
                    .await
                    .unwrap();
                given_binding = WireBinding::capture(&draft, &guard).unwrap();
            }
            "draft" => {
                given_draft = match Draft::next(
                    before.saved.plan(),
                    &before.saved.plan().remaining(),
                    &before.context,
                    &input.rules,
                    0,
                )
                .unwrap()
                {
                    crate::dispatch_execute::Next::Action(draft) => draft,
                    _ => panic!("Expected a twin assignment"),
                };
            }
            _ => before.queries[0].query_owner = before.queries[2].query_owner.clone(),
        }
        let after_setup = input.commands.lock().unwrap().clone();
        assert!(
            input
                .session
                .recheck_dispatch_post_sql(
                    &before,
                    &given_draft,
                    &given_binding,
                    handoff,
                    &input.authority.cancel,
                )
                .await
                .is_err(),
            "{fault}"
        );
        assert_eq!(*input.commands.lock().unwrap(), after_setup, "{fault}");
        assert_eq!(state(selection.journal_path()), ("attempted".into(), None));
        assert!(binding.guard().wire_assets().is_none());
        assert!(commands.iter().all(|command| *command != 23802));
        input.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn dispatch_post_sql_actual_sqlite_contention_drains_new_tcp_input_before_publication() {
    for fault in [
        "unchanged",
        "role",
        "assets",
        "inventory",
        "list",
        "roster",
        "day",
        "partial",
    ] {
        let input = input(Entry::Manual, Fault::None).await;
        let before = input.before().await.unwrap();
        let (draft, binding) = input.prepared_assignment(&before).await;
        let selection = before.saved.receipt_selection(&draft).unwrap();
        let (_permit, mut handoff) = native_gate_fixture(&selection, &binding);
        let (busy, wait) = std::sync::mpsc::channel();
        handoff.observe_sql_wait(busy);
        let codec = Codec::bundled().unwrap();
        let anchors = before.context.read_anchors();
        let bytes = match fault {
            "unchanged" => fixture::frame(codec, 10302, anchors[1].data.as_ref().unwrap()),
            "role" => {
                let mut value = anchors[0].data.clone().unwrap();
                value["rid"] = json!(99);
                fixture::frame(codec, 10301, &value)
            }
            "assets" => {
                let mut value = anchors[1].data.clone().unwrap();
                value["energy"] = json!(1);
                fixture::frame(codec, 10302, &value)
            }
            "inventory" => fixture::frame(codec, 10504, &json!({"item_list":[]})),
            "list" => {
                let mut value = anchors[4].data.clone().unwrap();
                value["coin_times"] = json!(999);
                fixture::frame(codec, 23800, &value)
            }
            "roster" => {
                let mut value = anchors[2].data.clone().unwrap();
                value["partners"] = json!([]);
                fixture::frame(codec, 11000, &value)
            }
            "day" => fixture::frame(
                codec,
                1199,
                &json!({
                    "time": crate::dispatch_execute::tests::NOW + 86400
                }),
            ),
            _ => vec![0, 0],
        };
        let path = selection.journal_path().to_owned();
        let pushed = input.pushed.clone();
        let (ready, locked) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let db = rusqlite::Connection::open(path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            ready.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(4)).unwrap();
            let (written, native_written) = std::sync::mpsc::channel();
            pushed.send((bytes, written)).unwrap();
            native_written.recv_timeout(Duration::from_secs(4)).unwrap();
            db.execute_batch("COMMIT").unwrap();
        });
        locked.recv_timeout(Duration::from_secs(4)).unwrap();
        let commands = input.commands.lock().unwrap().clone();
        let result = input
            .session
            .recheck_dispatch_post_sql(&before, &draft, &binding, handoff, &input.authority.cancel)
            .await;
        worker.join().unwrap();
        assert_eq!(result.is_ok(), fault == "unchanged", "{fault}");
        if let Ok(observed) = result {
            assert!(observed.cursor > before.cursor);
            observed.check_current(&input.session).unwrap();
        }
        assert_eq!(*input.commands.lock().unwrap(), commands, "{fault}");
        assert_eq!(
            state(selection.journal_path()),
            ("attempted".into(), None),
            "{fault}"
        );
        assert!(binding.guard().wire_assets().is_none(), "{fault}");
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_post_sql_later_native_input_invalidates_the_returned_capture() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (_permit, handoff) = native_gate_fixture(&selection, &binding);
    let observed = input
        .session
        .recheck_dispatch_post_sql(&before, &draft, &binding, handoff, &input.authority.cancel)
        .await
        .unwrap();
    let previous = input.commands.lock().unwrap().len();
    input
        .session
        .request_raw(
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(2),
            },
            Vec::new(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    assert_eq!(input.commands.lock().unwrap().len(), previous + 1);
    assert_eq!(input.commands.lock().unwrap().last(), Some(&1199));
    assert!(observed.check_current(&input.session).is_err());
    assert_eq!(state(selection.journal_path()), ("attempted".into(), None));
    input.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn dispatch_post_sql_rechecks_held_leases_generation_stop_and_source_after_real_lock_wait() {
    for fault in [
        "source",
        "generation",
        "finished",
        "cancel",
        "account-lease",
        "role-lease",
    ] {
        let mut input = input(Entry::Manual, Fault::None).await;
        let before = input.before().await.unwrap();
        let (draft, binding) = input.prepared_assignment(&before).await;
        let selection = before.saved.receipt_selection(&draft).unwrap();
        let (_permit, mut handoff) = native_gate_fixture(&selection, &binding);
        let (busy, wait) = std::sync::mpsc::channel();
        handoff.observe_sql_wait(busy);
        let role_lease = input.authority.role_lease.take();
        let account_lease = input.authority.account_lease.take();
        let generation = input.authority.generation.clone();
        let active = input.authority.active.clone();
        let cancel = input.authority.cancel.clone();
        let source = input.source.path().join("task_params.json");
        let path = selection.journal_path().to_owned();
        let (ready, locked) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let db = rusqlite::Connection::open(path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            ready.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(4)).unwrap();
            let mut role_lease = role_lease;
            let mut account_lease = account_lease;
            match fault {
                "source" => {
                    let mut raw = std::fs::read(&source).unwrap();
                    raw.push(b' ');
                    std::fs::write(source, raw).unwrap();
                }
                "generation" => {
                    generation.fetch_add(1, Ordering::SeqCst);
                }
                "finished" => active.store(false, Ordering::SeqCst),
                "cancel" => cancel.cancel(),
                "account-lease" => {
                    account_lease.take();
                }
                _ => {
                    role_lease.take();
                }
            }
            db.execute_batch("COMMIT").unwrap();
            (role_lease, account_lease)
        });
        locked.recv_timeout(Duration::from_secs(4)).unwrap();
        let commands = input.commands.lock().unwrap().clone();
        assert!(
            input
                .session
                .recheck_dispatch_post_sql(
                    &before,
                    &draft,
                    &binding,
                    handoff,
                    &input.authority.cancel,
                )
                .await
                .is_err(),
            "{fault}"
        );
        let _leases = worker.join().unwrap();
        assert_eq!(*input.commands.lock().unwrap(), commands, "{fault}");
        assert_eq!(
            state(selection.journal_path()),
            ("attempted".into(), None),
            "{fault}"
        );
        assert!(binding.guard().wire_assets().is_none(), "{fault}");
        input.close().await;
    }
}
