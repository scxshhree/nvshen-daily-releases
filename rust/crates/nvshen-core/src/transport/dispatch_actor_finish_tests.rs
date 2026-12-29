use super::*;
use crate::{
    dispatch_execute::ActionKind,
    receipts::{dispatch_claim::mutations::Execution, Journal},
};
use fixture::{input_scenario, Input, ResourceFault};

fn journal(input: &Input) -> std::path::PathBuf {
    input.destination.path().join("free-rewards-v1.sqlite3")
}
fn stored(input: &Input) -> (String, Option<Value>) {
    rusqlite::Connection::open(journal(input))
        .unwrap()
        .query_row(
            "SELECT state,after_json FROM dispatch_claim_receipts_v1",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?
                        .map(|raw| serde_json::from_str(&raw).unwrap()),
                ))
            },
        )
        .unwrap()
}
fn mutation_count(input: &Input) -> usize {
    input
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|command| matches!(**command, 23802 | 23804))
        .count()
}
pub(super) async fn submitted(input: &Input, copied_ack: bool) -> FinishOwnership {
    submitted_with_role_change(input, copied_ack, false).await
}

#[tokio::test]
async fn read21_ack_persistence_delay_keeps_original_mutation_and_completes_once() {
    for action in [ActionKind::Assignment, ActionKind::DiamondRefresh30] {
        let input = input_scenario(Entry::Manual, Fault::None, action, ResourceFault::None).await;
        let mut owner = submitted(&input, false).await;
        owner.observe_after_ack_persistence(|_| std::thread::sleep(Duration::from_millis(10_050)));
        let from = input.commands.lock().unwrap().len();
        let report = input.session.finish_dispatch_settled_attempt(owner).await.unwrap();
        assert!(report.failure().is_none(), "{action:?}: {}", report.evidence());
        assert!(report.confirmed(), "{action:?}: {}", report.evidence());
        assert_eq!(mutation_count(&input), 1);
        assert_eq!(&input.commands.lock().unwrap()[from..],
            &[1199, 23800, 1199, 10500, 1199, 10300]);
        assert_eq!(stored(&input).0, "confirmed");
        input.close().await;
    }
}

#[tokio::test]
async fn read21_delayed_ack_source_generation_or_invalid_clock_never_gets_a_repair_read() {
    for fault in ["source", "generation", "invalid-clock"] {
        let input = input_scenario(Entry::Manual, Fault::None,
            ActionKind::Assignment, ResourceFault::None).await;
        let mut owner = submitted(&input, false).await;
        let path = input.source.path().join("task_params.json");
        let generation = input.authority.generation.clone();
        owner.observe_after_ack_persistence(move |actor| {
            std::thread::sleep(Duration::from_millis(10_050));
            match fault {
                "source" => {
                    let mut raw = std::fs::read(&path).unwrap();
                    raw.push(b' ');
                    std::fs::write(path, raw).unwrap();
                }
                "generation" => { generation.fetch_add(1, Ordering::SeqCst); }
                _ => { actor.native_clock = None; }
            }
        });
        let from = input.commands.lock().unwrap().len();
        let report = input.session.finish_dispatch_settled_attempt(owner).await.unwrap();
        assert!(report.failure().is_some(), "{fault}");
        assert_eq!(report.evidence()["ackSaved"], true, "{fault}");
        assert_eq!(report.evidence()["independentListSaved"], false, "{fault}");
        assert_eq!(input.commands.lock().unwrap().len(), from, "{fault}");
        assert_eq!(mutation_count(&input), 1);
        assert_eq!(stored(&input).0, "attempted");
        input.close().await;
    }
}
async fn submitted_with_role_change(
    input: &Input,
    copied_ack: bool,
    changed_before_wire: bool,
) -> FinishOwnership {
    let before = input.before().await.unwrap();
    let (draft, binding) = input.prepared_assignment(&before).await;
    let execution = Execution::from_actor(&before, &input.session, &draft, &binding).unwrap();
    let mut permit = Journal::new(&journal(input))
        .reserve_dispatch_mutation(execution)
        .unwrap();
    let money = if draft.kind() == ActionKind::DiamondRefresh30 {
        Some(permit.reserve_diamonds(&input.session).unwrap())
    } else {
        None
    };
    permit.prepare().unwrap();
    let handoff = match &money {
        Some(money) => money.handoff(&mut permit).unwrap(),
        None => permit.handoff().unwrap(),
    };
    assert!(matches!(
        input
            .session
            .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel,)
            .await
            .unwrap(),
        AttemptPreparation::Ready(_)
    ));
    if changed_before_wire {
        let mut role = before.context.read_anchors()[0].data.clone().unwrap();
        role["rid"] = json!(99);
        let bytes = fixture::frame(Codec::bundled().unwrap(), 10301, &role);
        let (written, ready) = std::sync::mpsc::channel();
        input.pushed.send((bytes, written)).unwrap();
        tokio::task::spawn_blocking(move || ready.recv_timeout(Duration::from_secs(3)).unwrap())
            .await
            .unwrap();
        input
            .session
            .request_raw(
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(3),
                },
                Vec::new(),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
    }
    let assets = input.session.latest_assets().await;
    let cursor = input.session.cached().await.last().unwrap().sequence;
    binding
        .guard()
        .record_wire_assets(cursor, assets.as_ref())
        .unwrap();
    let command = draft.kind().command();
    let mut ack = input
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
    if copied_ack {
        ack.body = ack.body.to_vec().into();
    }
    FinishOwnership::capture(
        &before,
        &draft,
        &binding,
        &ack,
        permit,
        money,
        input.rules.clone(),
    )
    .unwrap()
}

#[tokio::test]
async fn dispatch_finish_four_native_actions_save_ack_and_independent_list_without_false_completion(
) {
    for action in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        let input = input_scenario(Entry::Manual, Fault::None, action, ResourceFault::None).await;
        let owner = submitted(&input, false).await;
        let from = input.commands.lock().unwrap().len();
        let report = input.session.finish_dispatch_attempt(owner).await.unwrap();
        assert!(
            report.failure().is_none(),
            "{action:?}: {}",
            report.evidence()
        );
        let proof = report.evidence();
        assert_eq!(proof["ackSaved"], true);
        assert_eq!(proof["independentListSaved"], true);
        assert_eq!(
            proof["paidDebitSaved"],
            action == ActionKind::DiamondRefresh30
        );
        assert_eq!(
            proof["nativeKnowledge"]["assignmentCount"],
            u32::from(action == ActionKind::Assignment)
        );
        assert_eq!(proof["resources"]["protocolCompleteBag"], false);
        assert_eq!(proof["receiptConfirmed"], false);
        assert_eq!(proof["statisticsCommitted"], false);
        assert_eq!(
            &input.commands.lock().unwrap()[from..],
            &[23800, 1199, 10500, 1199, 10300]
        );
        let (state, after) = stored(&input);
        assert_eq!(state, "attempted");
        assert!(after.unwrap()["list"].is_object());
        assert_eq!(mutation_count(&input), 1);
        if action == ActionKind::DiamondRefresh30 {
            let db =
                rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3"))
                    .unwrap();
            let money: (String, i64) = db
                .query_row("SELECT state,spent FROM entries", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .unwrap();
            assert_eq!(money, ("confirmed".into(), 30));
        }
        assert!(!input
            .destination
            .path()
            .join("run-history-v1.sqlite3")
            .exists());
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_finish_abandoned_receiver_cannot_discard_known_list_or_paid_charge() {
    let input = input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    )
    .await;
    let owner = submitted(&input, false).await;
    let from = input.commands.lock().unwrap().len();
    let (reply, received) = oneshot::channel();
    drop(received);
    input
        .session
        .messages
        .send(Message::DispatchRead(Box::new(DispatchReadMessage {
            query: ReadQuery::Finish(Box::new(owner)),
            cancel: CancellationToken::new(),
            reply,
        })))
        .await
        .unwrap();
    // A queued read is also a barrier: it must not interleave with finalization reads.
    input
        .session
        .request_raw(
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(3),
            },
            Vec::new(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        &input.commands.lock().unwrap()[from..],
        &[23800, 1199, 10500, 1199, 10300, 1199]
    );
    assert!(stored(&input).1.unwrap()["list"].is_object());
    let db =
        rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT spent FROM entries WHERE state='confirmed'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        30
    );
    assert_eq!(mutation_count(&input), 1);
    input.close().await;
}

#[tokio::test]
async fn dispatch_finish_cancel_source_and_generation_drift_preserve_the_already_received_ack_only()
{
    for fault in ["cancel", "source", "generation"] {
        let input = input(Entry::Manual, Fault::None).await;
        let owner = submitted(&input, false).await;
        let commands = input.commands.lock().unwrap().clone();
        match fault {
            "cancel" => input.authority.cancel.cancel(),
            "generation" => {
                input.authority.generation.fetch_add(1, Ordering::SeqCst);
            }
            _ => {
                let path = input.source.path().join("task_params.json");
                let mut raw = std::fs::read(&path).unwrap();
                raw.push(b' ');
                std::fs::write(path, raw).unwrap();
            }
        }
        let report = input.session.finish_dispatch_attempt(owner).await.unwrap();
        assert!(report.failure().is_some(), "{fault}");
        assert_eq!(report.evidence()["ackSaved"], true);
        assert_eq!(report.evidence()["independentListSaved"], false);
        let (state, after) = stored(&input);
        assert_eq!(state, "attempted");
        let after = after.unwrap();
        assert!(after["ack"].is_object());
        assert!(after["list"].is_null());
        assert_eq!(*input.commands.lock().unwrap(), commands, "{fault}");
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_finish_resource_failure_keeps_the_independently_verified_list_pending() {
    for (action, fault) in [
        (ActionKind::Assignment, ResourceFault::WrongEnergy),
        (ActionKind::DiamondRefresh30, ResourceFault::WrongDiamonds),
        (ActionKind::TicketRefresh, ResourceFault::MissingTicketDelta),
    ] {
        let input = input_scenario(Entry::Manual, Fault::None, action, fault).await;
        let owner = submitted(&input, false).await;
        let report = input.session.finish_dispatch_attempt(owner).await.unwrap();
        assert!(report.failure().is_some());
        assert_eq!(report.evidence()["independentListSaved"], true);
        assert_eq!(report.evidence()["paidDebitSaved"], false);
        assert_eq!(stored(&input).0, "attempted");
        assert!(stored(&input).1.unwrap()["list"].is_object());
        assert_eq!(mutation_count(&input), 1);
        if action == ActionKind::DiamondRefresh30 {
            let db =
                rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3"))
                    .unwrap();
            assert_eq!(
                db.query_row("SELECT state FROM entries", [], |r| r.get::<_, String>(0))
                    .unwrap(),
                "pending"
            );
        }
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_finish_reencoded_original_ack_cannot_create_durable_native_custody() {
    let input = input(Entry::Manual, Fault::None).await;
    let owner = submitted(&input, true).await;
    let commands = input.commands.lock().unwrap().clone();
    assert!(input.session.finish_dispatch_attempt(owner).await.is_err());
    assert!(stored(&input).1.is_none());
    assert_eq!(stored(&input).0, "attempted");
    assert_eq!(*input.commands.lock().unwrap(), commands);
    input.close().await;
}

#[tokio::test]
async fn dispatch_finish_a_different_actual_actor_cannot_save_the_original_owners_ack() {
    let first = input(Entry::Manual, Fault::None).await;
    let second = input(Entry::Manual, Fault::None).await;
    let owner = submitted(&first, false).await;
    let commands = second.commands.lock().unwrap().clone();
    assert!(second.session.finish_dispatch_attempt(owner).await.is_err());
    assert!(stored(&first).1.is_none());
    assert_eq!(*second.commands.lock().unwrap(), commands);
    first.close().await;
    second.close().await;
}

#[tokio::test]
async fn dispatch_finish_original_storage_failure_stops_before_any_further_read_or_write() {
    let input = input(Entry::Manual, Fault::None).await;
    let owner = submitted(&input, false).await;
    let commands = input.commands.lock().unwrap().clone();
    rusqlite::Connection::open(journal(&input))
        .unwrap()
        .execute("UPDATE dispatch_claim_receipts_v1 SET state='broken'", [])
        .unwrap();
    let report = input.session.finish_dispatch_attempt(owner).await.unwrap();
    assert!(report.fatal());
    assert_eq!(report.evidence()["ackSaved"], false);
    assert_eq!(stored(&input).0, "broken");
    assert!(stored(&input).1.is_none());
    assert_eq!(*input.commands.lock().unwrap(), commands);
    assert_eq!(mutation_count(&input), 1);
    input.close().await;
}

#[tokio::test]
async fn dispatch_finish_changed_role_before_actual_wire_cannot_be_recorded_as_the_old_roles_ack() {
    let input = input(Entry::Manual, Fault::None).await;
    let owner = submitted_with_role_change(&input, false, true).await;
    let commands = input.commands.lock().unwrap().clone();
    assert!(input.session.finish_dispatch_attempt(owner).await.is_err());
    assert!(stored(&input).1.is_none());
    assert_eq!(stored(&input).0, "attempted");
    assert_eq!(mutation_count(&input), 1);
    assert_eq!(*input.commands.lock().unwrap(), commands);
    input.close().await;
}
