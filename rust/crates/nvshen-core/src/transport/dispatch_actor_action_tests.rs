use super::*;
use super::super::fixture;
use crate::login::{lease::Lease, Channel};
use fixture::{input_scenario, Fault, Input, ResourceFault};

#[path = "accounts30_native_tests.rs"]
mod accounts30;

#[path = "settings31_native_tests.rs"]
mod settings31;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Point {
    Reserved,
    BeforeWire,
    BeforeFirstPoll,
    AfterNativeReturn,
}

type Callback = Box<dyn FnOnce(&mut Actor, &CancellationToken) + Send>;
pub(super) struct Hook {
    point: Point,
    callback: Option<Callback>,
}
impl Hook {
    fn once(
        point: Point,
        callback: impl FnOnce(&mut Actor, &CancellationToken) + Send + 'static,
    ) -> Self {
        Self {
            point,
            callback: Some(Box::new(callback)),
        }
    }
}
pub(super) fn checkpoint(
    actor: &mut Actor,
    input: &mut ActionInput,
    point: Point,
    cancel: &CancellationToken,
) {
    if let Some(hook) = &mut input.hook {
        if hook.point == point {
            if let Some(callback) = hook.callback.take() {
                callback(actor, cancel);
            }
        }
    }
}
fn scenario(
    action: ActionKind,
    fault: ResourceFault,
) -> std::pin::Pin<Box<impl std::future::Future<Output = Input>>> {
    Box::pin(input_scenario(Entry::Manual, Fault::None, action, fault))
}
fn journal(input: &Input) -> std::path::PathBuf {
    input.destination.path().join("free-rewards-v1.sqlite3")
}
fn stored(input: &Input) -> (String, Option<Value>) {
    rusqlite::Connection::open(journal(input))
        .unwrap()
        .query_row(
            "SELECT state,after_json FROM dispatch_claim_receipts_v1 ORDER BY created DESC LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, Option<String>>(1)?
                        .map(|raw| serde_json::from_str(&raw).unwrap()),
                ))
            },
        )
        .unwrap()
}
fn writes(input: &Input) -> usize {
    input
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|cmd| matches!(**cmd, 23802 | 23804))
        .count()
}
fn financial_state(input: &Input) -> (String, Option<i64>) {
    rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3"))
        .unwrap()
        .query_row("SELECT state,spent FROM entries", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
}
fn run(
    input: &Input,
    hook: Option<Hook>,
) -> std::pin::Pin<Box<impl std::future::Future<Output = ActionReport> + '_>> {
    Box::pin(async move {
        let mut action = ActionInput::capture(
            &input.session,
            input.authority.admission.clone(),
            input.rules.clone(),
        )
        .unwrap();
        action.hook = hook;
        match input
            .session
            .dispatch_read_message(ReadQuery::Action(Box::new(action)), &input.authority.cancel)
            .await
            .unwrap()
        {
            ReadReply::Action(report) => *report,
            _ => panic!("Expected the original Actor action report"),
        }
    })
}

#[tokio::test]
async fn action_four_kinds_use_one_message_and_one_write_with_ordered_native_finalization() {
    for action in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        let input = scenario(action, ResourceFault::None).await;
        let report = input
            .session
            .run_dispatch_action(
                input.authority.admission.clone(),
                input.rules.clone(),
                &input.authority.cancel,
            )
            .await
            .unwrap();
        assert!(
            report.failure().is_none(),
            "{action:?}: {}",
            report.evidence()
        );
        assert!(report.wire_started);
        assert!(report.receipt_pending);
        assert!(!report.not_sent_saved);
        let evidence = report.evidence();
        assert_eq!(evidence["postAck"]["ackSaved"], true);
        assert_eq!(evidence["postAck"]["independentListSaved"], true);
        assert_eq!(
            evidence["postAck"]["paidDebitSaved"],
            action == ActionKind::DiamondRefresh30
        );
        assert_eq!(evidence["operationConfirmed"], false);
        assert_eq!(evidence["statisticsCommitted"], false);
        assert_eq!(stored(&input).0, "attempted");
        assert!(stored(&input).1.unwrap()["list"].is_object());
        assert_eq!(writes(&input), 1);
        let commands = input.commands.lock().unwrap().clone();
        let wire = commands
            .iter()
            .position(|cmd| *cmd == action.command())
            .unwrap();
        assert_eq!(&commands[wire + 1..], &[23800, 1199, 10500, 1199, 10300]);
        if action == ActionKind::DiamondRefresh30 {
            assert_eq!(financial_state(&input), ("confirmed".into(), Some(30)));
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
async fn action_reserved_and_pre_wire_cancellation_cancel_only_the_original_unused_debit() {
    for point in [Point::Reserved, Point::BeforeWire] {
        let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
        let report = run(&input, Some(Hook::once(point, |_, cancel| cancel.cancel()))).await;
        assert_eq!(report.failure().unwrap().outcome, Outcome::NotSent);
        assert!(report.not_sent_saved);
        assert!(!report.receipt_pending);
        assert!(!report.wire_started);
        assert_eq!(writes(&input), 0);
        assert_eq!(stored(&input).0, "not_sent");
        assert_eq!(financial_state(&input), ("cancelled".into(), None));
        input.close().await;
    }
}

#[tokio::test]
async fn action_reserved_and_pre_wire_source_or_generation_drift_are_persisted_unsent() {
    for point in [Point::Reserved, Point::BeforeWire] {
        for fault in ["source", "generation"] {
            let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
            let path = input.source.path().join("task_params.json");
            let generation = input.authority.generation.clone();
            let report = run(
                &input,
                Some(Hook::once(point, move |_, _| {
                    if fault == "source" {
                        let mut raw = std::fs::read(&path).unwrap();
                        raw.push(b' ');
                        std::fs::write(path, raw).unwrap();
                    } else {
                        generation.fetch_add(1, Ordering::SeqCst);
                    }
                })),
            )
            .await;
            assert!(report.failure().is_some(), "{fault}");
            assert!(report.not_sent_saved, "{fault}: {}", report.evidence());
            assert!(!report.wire_started);
            assert_eq!(stored(&input).0, "not_sent");
            assert_eq!(financial_state(&input).0, "cancelled");
            assert_eq!(writes(&input), 0);
            input.close().await;
        }
    }
}

#[tokio::test]
async fn action_retains_original_os_locks_but_released_lease_never_regains_authority() {
    for point in [Point::Reserved, Point::BeforeWire, Point::AfterNativeReturn] {
        for account in [false, true] {
            let mut input = scenario(ActionKind::Assignment, ResourceFault::None).await;
            let lease = if account {
                input.authority.account_lease.take()
            } else {
                input.authority.role_lease.take()
            }
            .unwrap();
            let root = input._lease_root.path().to_owned();
            let role = input.authority.admission.role().clone();
            let root_in_hook = root.clone();
            let role_in_hook = role.clone();
            let report = run(
                &input,
                Some(Hook::once(point, move |_, _| {
                    drop(lease);
                    let attempted = if account {
                        Lease::account(&root_in_hook, "account", Channel::Gjx)
                    } else {
                        Lease::role(&root_in_hook, role_in_hook.rid, &role_in_hook.server_id)
                    };
                    assert!(
                        attempted.is_err(),
                        "The original file lock was released before finalization"
                    );
                })),
            )
            .await;
            assert!(input.authority.admission.recheck().is_err());
            let acquired = if account {
                Lease::account(&root, "account", Channel::Gjx)
            } else {
                Lease::role(&root, role.rid, &role.server_id)
            };
            assert!(
                acquired.is_ok(),
                "The Actor did not release its held original lock"
            );
            if point == Point::AfterNativeReturn {
                assert_eq!(writes(&input), 1);
                assert!(stored(&input).1.unwrap()["ack"].is_object());
                assert!(report.post_ack.as_ref().unwrap().evidence()["ackSaved"]
                    .as_bool()
                    .unwrap());
                assert_ne!(report.failure().unwrap().outcome, Outcome::NotSent);
            } else {
                assert_eq!(writes(&input), 0);
                assert!(report.not_sent_saved);
                assert_eq!(stored(&input).0, "not_sent");
            }
            input.close().await;
        }
    }
}

#[tokio::test]
async fn action_cancel_stop_or_source_change_after_native_ack_keeps_ack_without_replaying() {
    for fault in ["cancel", "stop", "source", "generation"] {
        let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
        let path = input.source.path().join("task_params.json");
        let generation = input.authority.generation.clone();
        let report = run(
            &input,
            Some(Hook::once(
                Point::AfterNativeReturn,
                move |actor, cancel| match fault {
                    "cancel" => cancel.cancel(),
                    "stop" => actor.stop.cancel(),
                    "generation" => {
                        generation.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => {
                        let mut raw = std::fs::read(&path).unwrap();
                        raw.push(b' ');
                        std::fs::write(path, raw).unwrap();
                    }
                },
            )),
        )
        .await;
        assert_ne!(
            report.failure().unwrap().outcome,
            Outcome::NotSent,
            "{fault}"
        );
        assert!(report.wire_started);
        assert!(report.receipt_pending);
        assert!(
            report.evidence()["postAck"]["ackSaved"].as_bool().unwrap(),
            "{fault}"
        );
        assert_eq!(report.evidence()["postAck"]["independentListSaved"], false);
        let (state, after) = stored(&input);
        assert_eq!(state, "attempted");
        assert!(after.unwrap()["ack"].is_object());
        assert_eq!(financial_state(&input).0, "pending");
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}

#[tokio::test]
async fn action_dropped_actual_receiver_after_ack_still_saves_list_and_paid_debit_before_queued_read(
) {
    let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
    let (reply, receiver) = oneshot::channel();
    let mut action = ActionInput::capture(
        &input.session,
        input.authority.admission.clone(),
        input.rules.clone(),
    )
    .unwrap();
    action.hook = Some(Hook::once(Point::AfterNativeReturn, move |_, _| {
        drop(receiver)
    }));
    input
        .session
        .messages
        .send(Message::DispatchRead(Box::new(DispatchReadMessage {
            query: ReadQuery::Action(Box::new(action)),
            cancel: input.authority.cancel.clone(),
            reply,
        })))
        .await
        .unwrap();
    input
        .session
        .request_raw(
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(4),
            },
            vec![],
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let commands = input.commands.lock().unwrap().clone();
    let wire = commands.iter().position(|cmd| *cmd == 23804).unwrap();
    assert_eq!(
        &commands[wire + 1..],
        &[23800, 1199, 10500, 1199, 10300, 1199]
    );
    assert!(stored(&input).1.unwrap()["list"].is_object());
    assert_eq!(financial_state(&input), ("confirmed".into(), Some(30)));
    assert_eq!(writes(&input), 1);
    input.close().await;
}

#[tokio::test]
async fn action_resource_failure_keeps_independent_list_and_pending_finance() {
    for (action, fault) in [
        (ActionKind::Assignment, ResourceFault::WrongEnergy),
        (ActionKind::DiamondRefresh30, ResourceFault::WrongDiamonds),
        (ActionKind::TicketRefresh, ResourceFault::MissingTicketDelta),
    ] {
        let input = scenario(action, fault).await;
        let report = run(&input, None).await;
        assert_ne!(report.failure().unwrap().outcome, Outcome::NotSent);
        assert_eq!(report.evidence()["postAck"]["independentListSaved"], true);
        assert_eq!(report.evidence()["operationConfirmed"], false);
        assert!(stored(&input).1.unwrap()["list"].is_object());
        assert_eq!(writes(&input), 1);
        if action == ActionKind::DiamondRefresh30 {
            assert_eq!(financial_state(&input).0, "pending");
        }
        input.close().await;
    }
}

#[tokio::test]
async fn action_existing_native_pending_still_blocks_the_same_role_without_a_second_write() {
    let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
    let first = run(&input, None).await;
    assert!(first.failure().is_none(), "{}", first.evidence());
    let state = stored(&input);
    let second = run(&input, None).await;
    assert!(second.failure().is_some());
    assert!(!second.wire_started);
    assert_eq!(writes(&input), 1);
    assert_eq!(stored(&input), state);
    assert_eq!(financial_state(&input), ("confirmed".into(), Some(30)));
    input.close().await;
}

#[tokio::test]
async fn action_old_financial_pending_is_not_cleared_and_no_new_reservation_is_left() {
    let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
    let before = input.before().await.unwrap();
    let (draft, wire) = input.prepared_assignment(&before).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (gate, balance, _, _) = (|| -> Result<_, String> {
        let (gate, balance, unlimited) = before.spending_gate(&selection, &wire)?;
        Ok((gate, balance, unlimited, ()))
    })()
    .unwrap();
    let _old = gate
        .begin(
            "dispatch",
            30,
            u64::from(balance),
            before.clock.server_time(&input.session).unwrap(),
            crate::spending::Options {
                unlimited: true,
                allow_accounted_quickbattle: false,
                full_approval: false,
            },
        )
        .unwrap();
    let report = run(&input, None).await;
    assert!(report.failure().is_some());
    assert!(report.not_sent_saved, "{}", report.evidence());
    assert!(!report.receipt_pending);
    assert_eq!(stored(&input).0, "not_sent");
    assert_eq!(financial_state(&input), ("pending".into(), None));
    let db =
        rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(writes(&input), 0);
    input.close().await;
}

#[tokio::test]
async fn action_daily_uses_independent_original_daily_progress() {
    let input = Box::pin(input_scenario(
        Entry::Daily,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::None,
    ))
    .await;
    let report = run(&input, None).await;
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert!(input.commands.lock().unwrap().contains(&10400));
    assert_eq!(
        report.evidence()["postAck"]["nativeKnowledge"]["assignmentCount"],
        1
    );
    assert_eq!(writes(&input), 1);
    input.close().await;
}

#[tokio::test]
async fn action_initial_read_failure_never_creates_receipts_or_finance() {
    let input = Box::pin(input_scenario(
        Entry::Manual,
        Fault::SourceAtBag,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    ))
    .await;
    let report = run(&input, None).await;
    assert!(report.failure().is_some());
    assert!(!report.wire_started);
    assert!(!journal(&input).exists());
    assert!(!input
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
    assert_eq!(writes(&input), 0);
    input.close().await;
}

#[tokio::test]
async fn action_original_actor_loss_after_ack_returns_unknown_write_and_never_replays() {
    let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
    let reached = Arc::new(AtomicBool::new(false));
    let observed = reached.clone();
    let mut action = ActionInput::capture(
        &input.session,
        input.authority.admission.clone(),
        input.rules.clone(),
    )
    .unwrap();
    action.hook = Some(Hook::once(Point::AfterNativeReturn, move |actor, _| {
        assert!(actor
            .dispatch_reads
            .history
            .iter()
            .any(|row| row.packet.command == 23804));
        observed.store(true, Ordering::SeqCst);
        panic!("Intentional original Actor task loss after the parsed dispatch ACK");
    }));
    let result = Box::pin(
        input
            .session
            .dispatch_read_message(ReadQuery::Action(Box::new(action)), &input.authority.cancel),
    )
    .await;
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("The failed Actor returned a report"),
    };
    assert!(reached.load(Ordering::SeqCst));
    assert_eq!(error, Error::after(Cause::Disconnected, Effect::Mutation));
    assert_eq!(error.outcome, Outcome::UnknownWrite);
    assert_eq!(writes(&input), 1);
    assert_eq!(stored(&input), ("attempted".into(), None));
    assert_eq!(financial_state(&input), ("pending".into(), None));
    assert!(input
        .session
        .run_dispatch_action(
            input.authority.admission.clone(),
            input.rules.clone(),
            &input.authority.cancel,
        )
        .await
        .is_err());
    assert_eq!(writes(&input), 1);
    assert_eq!(stored(&input).0, "attempted");
    input.close().await;
}

#[tokio::test]
async fn action_cancel_or_stop_before_first_write_poll_is_durable_unsent_without_wire_mark() {
    for fault in ["cancel", "stop"] {
        let input = scenario(ActionKind::DiamondRefresh30, ResourceFault::None).await;
        let report = run(
            &input,
            Some(Hook::once(Point::BeforeFirstPoll, move |actor, cancel| {
                if fault == "stop" {
                    actor.stop.cancel();
                } else {
                    cancel.cancel();
                }
            })),
        )
        .await;
        assert_eq!(report.failure().unwrap(), &Error::before(Cause::Cancelled));
        assert!(!report.wire_started, "{fault}");
        assert!(report.not_sent_saved, "{fault}: {}", report.evidence());
        assert!(!report.receipt_pending);
        assert_eq!(writes(&input), 0);
        assert_eq!(stored(&input).0, "not_sent");
        assert_eq!(financial_state(&input), ("cancelled".into(), None));
        input.close().await;
    }
}

#[tokio::test]
async fn action_exhausted_saved_budget_preserves_old_charge_and_cancels_unused_new_receipt() {
    let input = Box::pin(fixture::input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
        Some(
            json!({"max_orders":3,"claim_first":false,"auto_refresh":true,
            "stop_on_coin":false,"unlimited":false}),
        ),
    ))
    .await;
    let before = Box::pin(input.before()).await.unwrap();
    let (draft, wire) = Box::pin(input.prepared_assignment(&before)).await;
    let selection = before.saved.receipt_selection(&draft).unwrap();
    let (gate, balance, unlimited) = before.spending_gate(&selection, &wire).unwrap();
    assert!(!unlimited);
    let limit = before.saved.plan().spending().categories["dispatch"];
    let mut old = gate
        .begin(
            "dispatch",
            u64::from(limit),
            u64::from(balance),
            before.clock.server_time(&input.session).unwrap(),
            crate::spending::Options {
                unlimited: false,
                allow_accounted_quickbattle: false,
                full_approval: false,
            },
        )
        .unwrap();
    old.mark_sent(before.clock.server_time(&input.session).unwrap())
        .unwrap();
    old.confirm(u64::from(limit), 0).unwrap();
    let path = input.source.path().join("diamond_spending.sqlite3");
    let original = std::fs::read(&path).unwrap();
    let report = run(&input, None).await;
    assert!(report.failure().is_some());
    assert!(report.not_sent_saved, "{}", report.evidence());
    assert!(!report.receipt_pending);
    assert!(!report.wire_started);
    assert_eq!(writes(&input), 0);
    assert_eq!(stored(&input).0, "not_sent");
    assert_eq!(
        financial_state(&input),
        ("confirmed".into(), Some(i64::from(limit)))
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let db = rusqlite::Connection::open(path).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM entries", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    input.close().await;
}
