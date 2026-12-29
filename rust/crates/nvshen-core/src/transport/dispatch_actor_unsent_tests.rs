use super::*;
use crate::receipts::dispatch_claim::mutations::native_gate_fixture;

fn row(path: &std::path::Path) -> (String, Option<String>) {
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
async fn dispatch_unsent_ready_capture_does_not_mark_an_unissued_action_as_terminal() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (_permit, handoff) = native_gate_fixture(&selection, &binding);
    let commands = input.commands.lock().unwrap().clone();
    match input
        .session
        .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel)
        .await
        .unwrap()
    {
        AttemptPreparation::Ready(observed) => observed.check_current(&input.session).unwrap(),
        AttemptPreparation::NotSent { .. } => panic!("Ready capture was mislabeled NotSent"),
    }
    assert_eq!(*input.commands.lock().unwrap(), commands);
    assert_eq!(row(selection.journal_path()), ("attempted".into(), None));
    assert!(binding.guard().wire_assets().is_none());
    input.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn dispatch_unsent_original_actor_refusal_after_real_sql_wait_persists_one_not_sent_receipt()
{
    for fault in ["source", "generation", "cancel", "energy"] {
        let input = input(Entry::Manual, Fault::None).await;
        let before = input.before().await.unwrap();
        let (draft, binding) = input.prepared_assignment(&before).await;
        let selection = before.saved.receipt_selection(&draft).unwrap();
        let (mut permit, mut handoff) = native_gate_fixture(&selection, &binding);
        let (busy, wait) = std::sync::mpsc::channel();
        handoff.observe_sql_wait(busy);
        let path = selection.journal_path().to_owned();
        let source = input.source.path().join("task_params.json");
        let generation = input.authority.generation.clone();
        let cancel = input.authority.cancel.clone();
        let pushed = input.pushed.clone();
        let mut changed = before.context.read_anchors()[1].data.clone().unwrap();
        changed["energy"] = json!(1);
        let bytes = fixture::frame(Codec::bundled().unwrap(), 10302, &changed);
        let (ready, locked) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let db = rusqlite::Connection::open(path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            ready.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(4)).unwrap();
            match fault {
                "source" => {
                    let mut raw = std::fs::read(&source).unwrap();
                    raw.push(b' ');
                    std::fs::write(source, raw).unwrap();
                }
                "generation" => {
                    generation.fetch_add(1, Ordering::SeqCst);
                }
                "cancel" => cancel.cancel(),
                _ => {
                    let (written, ready) = std::sync::mpsc::channel();
                    pushed.send((bytes, written)).unwrap();
                    ready.recv_timeout(Duration::from_secs(4)).unwrap();
                }
            }
            db.execute_batch("COMMIT").unwrap();
        });
        locked.recv_timeout(Duration::from_secs(4)).unwrap();
        let commands = input.commands.lock().unwrap().clone();
        let proof = match input
            .session
            .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel)
            .await
            .unwrap()
        {
            AttemptPreparation::NotSent { proof, .. } => proof,
            AttemptPreparation::Ready(_) => panic!("Changed input was accepted: {fault}"),
        };
        worker.join().unwrap();
        permit.actor_not_sent(proof).unwrap();
        assert_eq!(*input.commands.lock().unwrap(), commands, "{fault}");
        let (state, terminal) = row(selection.journal_path());
        assert_eq!(state, "not_sent", "{fault}");
        assert!(terminal.is_some(), "{fault}");
        assert!(permit.handoff().is_err());
        assert!(permit.cancel_unhanded().is_err());
        assert!(binding.guard().wire_assets().is_none());
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_unsent_an_actual_prior_outgoing_mutation_cannot_receive_a_not_sent_proof() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (mut permit, handoff) = native_gate_fixture(&selection, &binding);
    input
        .session
        .request_raw(
            RequestSpec {
                command: 23802,
                expected: 23802,
                effect: Effect::Mutation,
                timeout: Duration::from_secs(2),
            },
            draft
                .read_expected_body(Codec::bundled().unwrap())
                .unwrap(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    assert!(binding.guard().wire_assets().is_none());
    assert!(input
        .session
        .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel,)
        .await
        .is_err());
    assert_eq!(row(selection.journal_path()), ("attempted".into(), None));
    assert!(permit.cancel_unhanded().is_err());
    input.close().await;
}

#[tokio::test]
async fn dispatch_unsent_reencoded_original_receive_cannot_supply_outgoing_history_custody() {
    let input = input(Entry::Manual, Fault::None).await;
    let mut before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (_permit, handoff) = native_gate_fixture(&selection, &binding);
    before.queries[0].responses[0].body = before.queries[0].responses[0].body.to_vec().into();
    let commands = input.commands.lock().unwrap().clone();
    assert!(input
        .session
        .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel,)
        .await
        .is_err());
    assert_eq!(*input.commands.lock().unwrap(), commands);
    assert_eq!(row(selection.journal_path()), ("attempted".into(), None));
    input.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn dispatch_unsent_fatal_native_frame_closes_actor_after_delivering_a_persistable_refusal() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (mut permit, mut handoff) = native_gate_fixture(&selection, &binding);
    let (busy, wait) = std::sync::mpsc::channel();
    handoff.observe_sql_wait(busy);
    let path = selection.journal_path().to_owned();
    let pushed = input.pushed.clone();
    let (ready, locked) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        ready.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(4)).unwrap();
        let (written, ready) = std::sync::mpsc::channel();
        pushed.send((vec![0, 0, 0, 1, 0], written)).unwrap();
        ready.recv_timeout(Duration::from_secs(4)).unwrap();
        db.execute_batch("COMMIT").unwrap();
    });
    locked.recv_timeout(Duration::from_secs(4)).unwrap();
    let commands = input.commands.lock().unwrap().clone();
    match input
        .session
        .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel)
        .await
        .unwrap()
    {
        AttemptPreparation::NotSent {
            proof,
            cause: Cause::InvalidPacket,
        } => {
            permit.actor_not_sent(proof).unwrap();
        }
        _ => panic!("A malformed frame did not retain its native fatal cause"),
    }
    worker.join().unwrap();
    tokio::time::timeout(Duration::from_secs(1), async {
        while input.session.is_connected() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("NotSent receipt delivery must not heal a fatal native connection");
    assert_eq!(*input.commands.lock().unwrap(), commands);
    assert_eq!(row(selection.journal_path()).0, "not_sent");
    assert!(input.session.close_diagnostic().is_some());
    input.close().await;
}
