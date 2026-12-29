use super::*;
use crate::{
    dispatch_execute::ActionKind,
    receipts::{
        dispatch_claim::mutations::{Execution, MutationPermit, PaidDispatch},
        Journal,
    },
};
use fixture::{input_scenario, Input, ResourceFault};

fn ledger(input: &Input) -> std::path::PathBuf {
    input.source.path().join("diamond_spending.sqlite3")
}
fn rows(input: &Input) -> (String, Option<i64>, String, Option<String>) {
    let db = rusqlite::Connection::open(ledger(input)).unwrap();
    db.query_row(
        "SELECT e.state,e.spent,e.id,p.evidence FROM entries e
         JOIN dispatch_debit_proofs_v1 p ON p.entry_id=e.id",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}
fn receipt(input: &Input) -> (String, Option<String>, String) {
    rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT state,after_json,id FROM dispatch_claim_receipts_v1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}
async fn paid(input: &Input) -> (BeforeRead, Draft, WireBinding, MutationPermit, PaidDispatch) {
    let before = input.before().await.unwrap();
    let (draft, wire) = input.prepared_assignment(&before).await;
    let execution = Execution::from_actor(&before, &input.session, &draft, &wire).unwrap();
    let journal = Journal::new(&input.destination.path().join("free-rewards-v1.sqlite3"));
    let permit = journal.reserve_dispatch_mutation(execution).unwrap();
    let money = permit.reserve_diamonds(&input.session).unwrap();
    (before, draft, wire, permit, money)
}
async fn send(
    input: &Input,
    before: &BeforeRead,
    draft: &Draft,
    wire: &WireBinding,
    permit: &mut MutationPermit,
    money: &PaidDispatch,
) -> NativeResources {
    permit.prepare().unwrap();
    let handoff = money.handoff(permit).unwrap();
    let ready = input
        .session
        .prepare_dispatch_attempt(before, draft, wire, handoff, &input.authority.cancel)
        .await
        .unwrap();
    let AttemptPreparation::Ready(ready) = ready else {
        panic!("Expected original post-SQL admission");
    };
    ready.check_current(&input.session).unwrap();
    let assets = input.session.latest_assets().await;
    let cursor = input.session.cached().await.last().unwrap().sequence;
    wire.guard()
        .record_wire_assets(cursor, assets.as_ref())
        .unwrap();
    let command = draft.kind().command();
    let ack = input
        .session
        .request_raw(
            RequestSpec {
                command,
                expected: command,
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
    let after = input
        .session
        .capture_dispatch_after(
            before,
            draft,
            wire,
            &ack,
            input.rules.clone(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    input
        .session
        .capture_dispatch_resources(&after, &input.authority.cancel)
        .await
        .unwrap()
}

#[tokio::test]
async fn dispatch_finance_original_actor_plan_reserves_the_same_receipt_id_in_the_existing_ledger()
{
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (_, _, wire, permit, money) = paid(&input).await;
    let money_row = rows(&input);
    let receipt_row = receipt(&input);
    assert_eq!(
        (
            &money_row.0,
            money_row.1,
            &money_row.2,
            money_row.3.as_ref()
        ),
        (&"pending".into(), None, &receipt_row.2, None)
    );
    assert_eq!(receipt_row.0, "reserved");
    assert!(wire.guard().wire_assets().is_none());
    money.require_pending().unwrap();
    assert!(permit.reserve_diamonds(&input.session).is_err());
    let db = rusqlite::Connection::open(ledger(&input)).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(!input.commands.lock().unwrap().contains(&23804));
    input.close().await;
}

#[tokio::test]
async fn dispatch_finance_exact_native_thirty_is_saved_without_clearing_the_unfinished_operation() {
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (before, draft, wire, mut permit, money) = paid(&input).await;
    let resources = send(&input, &before, &draft, &wire, &mut permit, &money).await;
    assert!(resources.require_confirmation(&input.session).is_err());
    money.record_native_charge(&permit, &resources).unwrap();
    let row = rows(&input);
    assert_eq!((row.0.as_str(), row.1), ("confirmed", Some(30)));
    let evidence: Value = serde_json::from_str(row.3.as_ref().unwrap()).unwrap();
    assert_eq!(evidence["native"]["diamonds"]["observedDiamonds"], 30);
    assert_eq!(evidence["receiptConfirmed"], false);
    assert_eq!(receipt(&input).0, "attempted");
    assert!(receipt(&input).1.is_none());
    assert!(money.record_native_charge(&permit, &resources).is_err());
    assert!(!input
        .destination
        .path()
        .join("run-history-v1.sqlite3")
        .exists());
    input.close().await;
}

#[tokio::test]
async fn dispatch_finance_cancellation_generation_and_source_changes_do_not_erase_a_known_native_debit(
) {
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (before, draft, wire, mut permit, money) = paid(&input).await;
    let resources = send(&input, &before, &draft, &wire, &mut permit, &money).await;
    input.authority.cancel.cancel();
    input.authority.generation.fetch_add(1, Ordering::SeqCst);
    let path = input.source.path().join("task_params.json");
    let mut raw = std::fs::read(&path).unwrap();
    raw.push(b' ');
    std::fs::write(path, raw).unwrap();
    assert!(resources.check_current(&input.session).is_err());
    money.record_native_charge(&permit, &resources).unwrap();
    assert_eq!(rows(&input).1, Some(30));
    assert_eq!(receipt(&input).0, "attempted");
    input.close().await;
}

#[tokio::test]
async fn dispatch_finance_equal_role_foreign_receipt_resources_cannot_confirm_original_debit() {
    let first = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let second = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (before, draft, wire, mut permit, money) = paid(&first).await;
    let (other_before, other_draft, other_wire, mut other_permit, other_money) =
        paid(&second).await;
    let resources = send(
        &second,
        &other_before,
        &other_draft,
        &other_wire,
        &mut other_permit,
        &other_money,
    )
    .await;
    permit.prepare().unwrap();
    let _original_handoff = money.handoff(&mut permit).unwrap();
    assert!(money.record_native_charge(&permit, &resources).is_err());
    assert!(money
        .record_native_charge(&other_permit, &resources)
        .is_err());
    assert_eq!(rows(&first).0, "pending");
    other_money
        .record_native_charge(&other_permit, &resources)
        .unwrap();
    assert_eq!(rows(&second).0, "confirmed");
    assert!(!first.commands.lock().unwrap().contains(&23804));
    assert!(wire.guard().wire_assets().is_none());
    drop((before, draft));
    first.close().await;
    second.close().await;
}

#[tokio::test]
async fn dispatch_finance_original_persisted_not_sent_cancels_only_its_matching_pending_debit() {
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (before, draft, wire, mut permit, money) = paid(&input).await;
    assert!(money.cancel_not_sent(&permit).is_err());
    permit.prepare().unwrap();
    let handoff = money.handoff(&mut permit).unwrap();
    let mut assets = before.context.read_anchors()[1].data.clone().unwrap();
    assets["energy"] = json!(1);
    let bytes = fixture::frame(Codec::bundled().unwrap(), 10302, &assets);
    let (written, done) = std::sync::mpsc::channel();
    input.pushed.send((bytes, written)).unwrap();
    tokio::task::spawn_blocking(move || done.recv_timeout(Duration::from_secs(4)).unwrap())
        .await
        .unwrap();
    let result = input
        .session
        .prepare_dispatch_attempt(&before, &draft, &wire, handoff, &input.authority.cancel)
        .await
        .unwrap();
    let AttemptPreparation::NotSent { proof, .. } = result else {
        panic!("Expected NotSent");
    };
    permit.actor_not_sent(proof).unwrap();
    money.cancel_not_sent(&permit).unwrap();
    assert_eq!((rows(&input).0, rows(&input).1), ("cancelled".into(), None));
    assert_eq!(receipt(&input).0, "not_sent");
    assert!(!input.commands.lock().unwrap().contains(&23804));
    assert!(money.cancel_not_sent(&permit).is_err());
    input.close().await;
}

#[tokio::test]
async fn dispatch_finance_unhanded_cancel_is_durable_and_dropped_ownership_does_not_cancel() {
    for cancel in [false, true] {
        let input = input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::DiamondRefresh30,
            ResourceFault::None,
        )
        .await;
        let (_, _, _, mut permit, money) = paid(&input).await;
        if cancel {
            permit.cancel_unhanded().unwrap();
            money.cancel_not_sent(&permit).unwrap();
        }
        drop(money);
        drop(permit);
        assert_eq!(rows(&input).0, if cancel { "cancelled" } else { "pending" });
        assert_eq!(
            receipt(&input).0,
            if cancel { "not_sent" } else { "reserved" }
        );
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_finance_every_original_ledger_field_and_link_is_immutable() {
    for change in [
        "day=day+1",
        "identity='foreign'",
        "category='tower'",
        "reserved=29",
        "spent=1",
        "income=30",
        "state='confirmed'",
        "created=created+1",
        "updated=updated+1",
        "binding",
    ] {
        let input = input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::DiamondRefresh30,
            ResourceFault::None,
        )
        .await;
        let (_, _, _, mut permit, money) = paid(&input).await;
        let db = rusqlite::Connection::open(ledger(&input)).unwrap();
        if change == "binding" {
            db.execute(
                "UPDATE dispatch_debit_proofs_v1 SET binding=?",
                ["0".repeat(64)],
            )
            .unwrap();
        } else {
            db.execute(&format!("UPDATE entries SET {change}"), [])
                .unwrap();
        }
        assert!(money.require_pending().is_err(), "{change}");
        permit.cancel_unhanded().unwrap();
        assert!(money.cancel_not_sent(&permit).is_err(), "{change}");
        assert!(!input.commands.lock().unwrap().contains(&23804));
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_finance_deleted_ledger_or_proof_table_is_never_recreated_after_reservation() {
    for deleted in ["file", "proof", "entries"] {
        let input = input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::DiamondRefresh30,
            ResourceFault::None,
        )
        .await;
        let (_, _, _, mut permit, money) = paid(&input).await;
        let path = ledger(&input);
        if deleted == "file" {
            std::fs::remove_file(&path).unwrap();
        } else {
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute_batch(if deleted == "proof" {
                    "DROP TABLE dispatch_debit_proofs_v1"
                } else {
                    "DROP TABLE entries"
                })
                .unwrap();
        }
        assert!(money.require_pending().is_err(), "{deleted}");
        permit.cancel_unhanded().unwrap();
        assert!(money.cancel_not_sent(&permit).is_err(), "{deleted}");
        if deleted == "file" {
            assert!(!path.exists());
        }
        input.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn dispatch_finance_second_sql_wait_drains_new_native_input_before_ready_and_never_sends() {
    for fault in [
        "unchanged",
        "assets",
        "partial",
        "cancel",
        "source",
        "generation",
    ] {
        let input = input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::DiamondRefresh30,
            ResourceFault::None,
        )
        .await;
        let (before, draft, wire, mut permit, money) = paid(&input).await;
        permit.prepare().unwrap();
        let mut handoff = money.handoff(&mut permit).unwrap();
        let (signal, wait) = std::sync::mpsc::channel();
        handoff.observe_finance_sql_wait(signal);
        let path = ledger(&input);
        let receipt_path = input.destination.path().join("free-rewards-v1.sqlite3");
        let pushed = input.pushed.clone();
        let source = input.source.path().join("task_params.json");
        let cancel = input.authority.cancel.clone();
        let generation = input.authority.generation.clone();
        let mut assets = before.context.read_anchors()[1].data.clone().unwrap();
        if fault == "assets" {
            assets["energy"] = json!(1);
        }
        let bytes = if fault == "partial" {
            vec![0, 0]
        } else {
            fixture::frame(Codec::bundled().unwrap(), 10302, &assets)
        };
        let (locked, ready) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let db = rusqlite::Connection::open(path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            locked.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(4)).unwrap();
            let receipt_writer = rusqlite::Connection::open(receipt_path).unwrap();
            receipt_writer.busy_timeout(Duration::ZERO).unwrap();
            let competing_write = receipt_writer.execute_batch("BEGIN IMMEDIATE");
            assert!(
                matches!(competing_write,Err(rusqlite::Error::SqliteFailure(code,_))
                    if code.code == rusqlite::ErrorCode::DatabaseBusy),
                "The original receipt must stay locked throughout the financial SQL wait"
            );
            if fault == "cancel" {
                cancel.cancel();
            } else if fault == "generation" {
                generation.fetch_add(1, Ordering::SeqCst);
            } else if fault == "source" {
                let mut raw = std::fs::read(&source).unwrap();
                raw.push(b' ');
                std::fs::write(source, raw).unwrap();
            } else {
                let (written, done) = std::sync::mpsc::channel();
                pushed.send((bytes, written)).unwrap();
                done.recv_timeout(Duration::from_secs(4)).unwrap();
            }
            db.execute_batch("COMMIT").unwrap();
        });
        ready.recv_timeout(Duration::from_secs(4)).unwrap();
        let preparation = input
            .session
            .prepare_dispatch_attempt(&before, &draft, &wire, handoff, &input.authority.cancel)
            .await
            .unwrap();
        worker.join().unwrap();
        if fault == "unchanged" {
            assert!(matches!(preparation, AttemptPreparation::Ready(_)));
            assert_eq!(receipt(&input).0, "attempted");
            assert_eq!(rows(&input).0, "pending");
        } else {
            let AttemptPreparation::NotSent { proof, .. } = preparation else {
                panic!("{fault}");
            };
            permit.actor_not_sent(proof).unwrap();
            money.cancel_not_sent(&permit).unwrap();
            assert_eq!(rows(&input).0, "cancelled");
        }
        assert!(!input.commands.lock().unwrap().contains(&23804), "{fault}");
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_finance_nonpaid_action_and_prepared_operation_cannot_reserve_money() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, wire) = input.prepared_assignment(&before).await;
    let execution = Execution::from_actor(&before, &input.session, &draft, &wire).unwrap();
    let permit = Journal::new(&input.destination.path().join("free-rewards-v1.sqlite3"))
        .reserve_dispatch_mutation(execution)
        .unwrap();
    assert!(permit.reserve_diamonds(&input.session).is_err());
    let mut permit = permit;
    permit.prepare().unwrap();
    assert!(permit.reserve_diamonds(&input.session).is_err());
    assert!(!ledger(&input).exists());
    input.close().await;
}

#[tokio::test]
async fn dispatch_finance_changed_generation_before_queue_is_not_an_actor_unsent_proof() {
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (before, draft, wire, mut permit, money) = paid(&input).await;
    permit.prepare().unwrap();
    let handoff = money.handoff(&mut permit).unwrap();
    input.authority.generation.fetch_add(1, Ordering::SeqCst);
    assert!(input
        .session
        .prepare_dispatch_attempt(&before, &draft, &wire, handoff, &input.authority.cancel,)
        .await
        .is_err());
    assert!(money.cancel_not_sent(&permit).is_err());
    assert_eq!(rows(&input).0, "pending");
    assert_eq!(receipt(&input).0, "attempted");
    assert!(!input.commands.lock().unwrap().contains(&23804));
    input.close().await;
}

#[tokio::test]
async fn dispatch_finance_paid_native_admission_cannot_bypass_its_financial_handoff() {
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let (_, _, _, mut permit, money) = paid(&input).await;
    permit.prepare().unwrap();
    assert!(permit.handoff().is_err());
    let _original_handoff = money.handoff(&mut permit).unwrap();
    assert!(money.handoff(&mut permit).is_err());
    assert_eq!(rows(&input).0, "pending");
    assert_eq!(receipt(&input).0, "attempted");
    assert!(!input.commands.lock().unwrap().contains(&23804));
    input.close().await;
}
