use super::*;
use crate::accounts::{AccountGuard, Binding, EditAccount, NewAccount, Store};
use crate::economic_callers::dispatch_plan::read_admission::PreparedRead;
use fixture::{input_scenario_with_account_guard, AccountServerHook};

#[derive(Clone)]
struct AccountEdit {
    store: Store,
    revision: String,
    id: String,
}

impl AccountEdit {
    fn apply(&self) {
        self.try_apply().unwrap();
    }

    fn try_apply(&self) -> Result<(), crate::accounts::Error> {
        self.store
            .edit(
                Some(&self.revision),
                &self.id,
                EditAccount {
                    account: "account".into(),
                    channel: Channel::Gjx,
                    note: "Changed during the original native operation".into(),
                    enabled: true,
                    password: None,
                    clear_binding: false,
                },
            )
            .map(|_| ())
    }
}

struct Accounts {
    _folder: tempfile::TempDir,
    edit: AccountEdit,
    guard: AccountGuard,
}

impl Accounts {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("accounts.json"));
        let native = crate::dispatch_execute::tests::Fixture::assignment(0);
        let role = native.context.role();
        let mut account =
            NewAccount::temporary("account".into(), "fixture-password".into(), Channel::Gjx);
        account.binding = Some(Binding::from(role));
        let saved = store.add(None, account).unwrap();
        let id = saved.accounts[0].id.clone();
        let selected = store
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        Self {
            _folder: folder,
            edit: AccountEdit {
                store,
                revision: saved.revision.unwrap(),
                id,
            },
            guard,
        }
    }
}

async fn selected(
    accounts: &Accounts,
    action: ActionKind,
    fault: ResourceFault,
    options: Option<Value>,
    hook: Option<AccountServerHook>,
) -> (Input, PreparedRead) {
    Box::pin(input_scenario_with_account_guard(
        Entry::Manual,
        action,
        fault,
        options,
        None,
        accounts.guard.clone(),
        hook,
    ))
    .await
}

fn all_writes(input: &Input) -> Vec<u16> {
    input
        .commands
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|command| matches!(*command, 13018 | 23806 | 23802 | 23804))
        .collect()
}

fn records(input: &Input) -> Vec<(String, String, Option<String>)> {
    let db = rusqlite::Connection::open(journal(input)).unwrap();
    let mut statement = db
        .prepare(
            "SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1 ORDER BY rowid",
        )
        .unwrap();
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows
}

fn money_rows(input: &Input) -> Vec<(String, Option<i64>)> {
    let db =
        rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    let mut statement = db
        .prepare("SELECT state,spent FROM entries ORDER BY rowid")
        .unwrap();
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows
}

#[tokio::test]
async fn accounts30_unchanged_origin_composes_idle_claim_and_assignments_with_original_receipts() {
    let accounts = Accounts::new();
    let (input, prepared) = Box::pin(selected(
        &accounts,
        ActionKind::Assignment,
        ResourceFault::ComposeRewards,
        Some(
            json!({"max_orders":2,"claim_first":true,"auto_refresh":true,
            "refresh_max":2,"stop_on_coin":false,"unlimited":true}),
        ),
        None,
    ))
    .await;
    let (input, result) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
    assert_eq!(
        result.summary.kind,
        crate::free_rewards::Kind::Completed,
        "{}",
        json!(result.summary)
    );
    assert_eq!(result.summary.done, 2);
    assert_eq!(all_writes(&input), vec![13018, 23806, 23802, 23802]);
    let rows = records(&input);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|(state, _, _)| state == "confirmed"));
    let db = rusqlite::Connection::open(journal(&input)).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT state FROM free_reward_receipts WHERE task='hangji'",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap(),
        "confirmed"
    );
    accounts.guard.recheck().unwrap();
    input.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accounts30_claim_and_idle_known_ack_settle_original_receipts_after_account_edit() {
    for command in [13018, 23806] {
        let accounts = Accounts::new();
        let changed = accounts.edit.clone();
        let reached = Arc::new(AtomicBool::new(false));
        let observed = reached.clone();
        let options = if command == 23806 {
            json!({"claim_only":true})
        } else {
            json!({"max_orders":2,"claim_first":true})
        };
        let (input, prepared) = Box::pin(selected(
            &accounts,
            ActionKind::Assignment,
            ResourceFault::ComposeRewards,
            Some(options),
            Some(AccountServerHook {
                command,
                occurrence: 1,
                callback: Box::new(move |_, _| {
                    let deadline = std::time::Instant::now() + Duration::from_secs(2);
                    loop {
                        match changed.try_apply() {
                            Ok(()) => break,
                            Err(crate::accounts::Error::Busy)
                                if std::time::Instant::now() < deadline =>
                            {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            Err(error) => {
                                panic!("Original account edit before ACK failed: {error}")
                            }
                        }
                    }
                    observed.store(true, Ordering::SeqCst);
                }),
            }),
        ))
        .await;
        let (input, result) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
        assert!(reached.load(Ordering::SeqCst));
        assert_eq!(all_writes(&input), vec![command]);
        assert_eq!(
            result.summary.kind,
            crate::free_rewards::Kind::Failed,
            "{}",
            json!(result.summary)
        );
        let db = rusqlite::Connection::open(journal(&input)).unwrap();
        let table = if command == 13018 {
            "free_reward_receipts"
        } else {
            "dispatch_claim_receipts_v1"
        };
        let state: String = db
            .query_row(&format!("SELECT state FROM {table}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(state, "confirmed");
        assert!(accounts.guard.recheck().is_err());
        input.close().await;
    }
}

#[tokio::test]
async fn accounts30_all_four_actions_refuse_edited_source_at_each_original_wire_boundary() {
    for action in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        for point in [Point::Reserved, Point::BeforeWire, Point::BeforeFirstPoll] {
            let accounts = Accounts::new();
            let (input, prepared) =
                Box::pin(selected(&accounts, action, ResourceFault::None, None, None)).await;
            assert!(prepared.account_guard().unwrap().same(&accounts.guard));
            let changed = accounts.edit.clone();
            let report = Box::pin(run(
                &input,
                Some(Hook::once(point, move |_, _| changed.apply())),
            ))
            .await;
            assert_eq!(
                report.failure().unwrap().outcome,
                Outcome::NotSent,
                "{action:?}: {}",
                report.evidence()
            );
            assert!(!report.wire_started);
            assert!(report.not_sent_saved, "{}", report.evidence());
            assert!(!report.receipt_pending);
            assert!(all_writes(&input).is_empty());
            let rows = records(&input);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].0, "not_sent");
            assert!(rows[0].2.is_some());
            if action == ActionKind::DiamondRefresh30 {
                assert_eq!(money_rows(&input), vec![("cancelled".into(), None)]);
            } else {
                assert!(!input
                    .source
                    .path()
                    .join("diamond_spending.sqlite3")
                    .exists());
            }
            assert_eq!(
                accounts.guard.recheck(),
                Err(crate::accounts::Error::Changed)
            );
            accounts
                .guard
                .require_original("account", "gjx", input.authority.admission.role())
                .unwrap();
            input.close().await;
        }
    }
}

#[tokio::test]
async fn accounts30_edit_after_native_ack_settles_original_costs_and_statistics_once_then_stops() {
    for action in [ActionKind::Assignment, ActionKind::DiamondRefresh30] {
        let accounts = Accounts::new();
        let (input, _) = Box::pin(selected(
            &accounts,
            action,
            if action == ActionKind::Assignment {
                ResourceFault::MultiAssignment
            } else {
                ResourceFault::None
            },
            None,
            None,
        ))
        .await;
        if action == ActionKind::Assignment {
            rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3"))
                .unwrap()
                .execute_batch(
                    "CREATE TABLE dispatch_rewards (
                    identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,
                    diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));",
                )
                .unwrap();
        }
        let changed = accounts.edit.clone();
        let mut operation = ActionInput::capture(
            &input.session,
            input.authority.admission.clone(),
            input.rules.clone(),
        )
        .unwrap();
        operation.settle = true;
        operation.hook = Some(Hook::once(Point::AfterNativeReturn, move |_, _| {
            changed.apply()
        }));
        let report = match Box::pin(input.session.dispatch_read_message(
            ReadQuery::Loop(Box::new(operation)),
            &input.authority.cancel,
        ))
        .await
        .unwrap()
        {
            ReadReply::Loop(report) => report,
            _ => panic!("Expected the original settled loop report"),
        };
        assert!(report.failure().is_some(), "{}", report.evidence());
        assert_eq!(all_writes(&input), vec![action.command()]);
        let evidence = report.evidence();
        assert_eq!(evidence["actions"][0]["operationConfirmed"], true);
        assert_eq!(evidence["actions"][0]["postAck"]["ackSaved"], true);
        assert_eq!(
            evidence["actions"][0]["postAck"]["independentListSaved"],
            true
        );
        assert_eq!(evidence["actions"][0]["postAck"]["actionCostsSaved"], true);
        let rows = records(&input);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "confirmed");
        let after: Value = serde_json::from_str(rows[0].2.as_ref().unwrap()).unwrap();
        assert_eq!(after["kind"], "dispatch-original-action-completed-v1");
        assert!(after["progress"]["costs"].is_object());
        if action == ActionKind::Assignment {
            assert_eq!(evidence["assignments"], 1);
            assert_eq!(evidence["refreshes"], 0);
            assert_eq!(evidence["actions"][0]["statisticsCommitted"], true);
            assert_eq!(after["statistics"]["kind"], "Recorded");
            assert!(
                after["progress"]["costs"]["totals"]["intelligence"]
                    .as_u64()
                    .unwrap()
                    > 0
            );
            let db =
                rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3"))
                    .unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM dispatch_rewards WHERE state='assigned'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                1
            );
        } else {
            assert_eq!(evidence["refreshes"], 1);
            assert_eq!(evidence["diamondsSpent"], 30);
            assert_eq!(after["progress"]["costs"]["totals"]["diamonds"], 30);
            assert_eq!(after["debit"]["row"]["state"], "confirmed");
            assert_eq!(after["debit"]["row"]["spent"], 30);
            assert_eq!(money_rows(&input), vec![("confirmed".into(), Some(30))]);
        }
        let original_rows = records(&input);
        let blocked = Box::pin(input.session.run_dispatch_action_loop(
            input.authority.admission.clone(),
            input.rules.clone(),
            &input.authority.cancel,
        ))
        .await;
        assert!(match blocked {
            Err(_) => true,
            Ok(report) => report.failure().is_some(),
        });
        assert_eq!(records(&input), original_rows);
        assert_eq!(all_writes(&input), vec![action.command()]);
        input.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accounts30_shared_send_lock_is_released_before_ack_wait_and_original_paid_settlement() {
    let accounts = Accounts::new();
    let changed = accounts.edit.clone();
    let reached = Arc::new(AtomicBool::new(false));
    let observed = reached.clone();
    let (input, _) = Box::pin(selected(
        &accounts,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
        None,
        Some(AccountServerHook {
            command: 23804,
            occurrence: 1,
            callback: Box::new(move |_, _| {
                // The loopback peer has read the frame and has not written its ACK yet.
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                loop {
                    match changed.try_apply() {
                        Ok(()) => break,
                        Err(crate::accounts::Error::Busy)
                            if std::time::Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        Err(error) => panic!("Account save before the pending ACK failed: {error}"),
                    }
                }
                observed.store(true, Ordering::SeqCst);
            }),
        }),
    ))
    .await;
    let report = Box::pin(input.session.run_dispatch_action_loop(
        input.authority.admission.clone(),
        input.rules.clone(),
        &input.authority.cancel,
    ))
    .await
    .unwrap();
    assert!(reached.load(Ordering::SeqCst));
    assert!(report.failure().is_some(), "{}", report.evidence());
    assert_eq!(report.evidence()["refreshes"], 1);
    assert_eq!(report.evidence()["diamondsSpent"], 30);
    assert_eq!(all_writes(&input), vec![23804]);
    let rows = records(&input);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "confirmed");
    let after: Value = serde_json::from_str(rows[0].2.as_ref().unwrap()).unwrap();
    assert_eq!(after["debit"]["row"]["spent"], 30);
    assert_eq!(money_rows(&input), vec![("confirmed".into(), Some(30))]);
    input.close().await;
}

#[tokio::test]
async fn accounts30_partial_native_input_after_ack_and_account_edit_keep_original_pending_rows() {
    let accounts = Accounts::new();
    let (input, _) = Box::pin(selected(
        &accounts,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
        None,
        None,
    ))
    .await;
    let changed = accounts.edit.clone();
    let report = Box::pin(run(
        &input,
        Some(Hook::once(Point::AfterNativeReturn, move |actor, _| {
            changed.apply();
            actor.buffer.extend([0u8, 0]);
        })),
    ))
    .await;
    assert_eq!(report.failure().unwrap().outcome, Outcome::UnknownWrite);
    assert!(report.wire_started);
    assert!(report.receipt_pending);
    assert!(!report.not_sent_saved);
    assert_eq!(all_writes(&input), vec![23804]);
    let original = records(&input);
    assert_eq!(original.len(), 1);
    assert_eq!(original[0].0, "attempted");
    assert_eq!(money_rows(&input), vec![("pending".into(), None)]);
    let reopened = crate::receipts::Journal::new(&journal(&input));
    let role = input.authority.admission.role();
    let identity = crate::spending::identity("account", "gjx", role.rid, &role.server_id).unwrap();
    assert!(reopened
        .dispatch_public_preflight(&identity, role.rid, &role.server_id, true)
        .is_err());
    assert_eq!(records(&input), original);
    assert_eq!(money_rows(&input), vec![("pending".into(), None)]);
    let blocked = Box::pin(input.session.run_dispatch_action(
        input.authority.admission.clone(),
        input.rules.clone(),
        &input.authority.cancel,
    ))
    .await;
    assert!(match blocked {
        Err(_) => true,
        Ok(report) => report.failure().is_some(),
    });
    assert_eq!(all_writes(&input), vec![23804]);
    assert_eq!(records(&input), original);
    input.close().await;
}

#[tokio::test]
async fn accounts30_composed_claim_refuses_account_edit_at_original_receipt_and_actor_handoff() {
    for actor in [false, true] {
        let accounts = Accounts::new();
        let (input, prepared) = Box::pin(selected(
            &accounts,
            ActionKind::Assignment,
            ResourceFault::ComposeRewards,
            Some(json!({"claim_only":true})),
            None,
        ))
        .await;
        let changed = accounts.edit.clone();
        let receipt = journal(&input);
        let change = Box::new(move || {
            let state: String = rusqlite::Connection::open(receipt)
                .unwrap()
                .query_row(
                    "SELECT state FROM dispatch_claim_receipts_v1
                    WHERE json_extract(before_json,'$.kind')='dispatch-claim-original'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(state, "attempted");
            changed.apply();
        });
        if actor {
            crate::transport::dispatch_claim::set_queue_boundary(change);
        } else {
            crate::receipts::dispatch_claim::set_boundary(
                crate::receipts::dispatch_claim::Boundary::FinalReceiptRead,
                change,
            );
        }
        let (input, observed) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
        assert_eq!(
            observed.summary.kind,
            crate::free_rewards::Kind::Failed,
            "{}",
            json!(observed.summary)
        );
        assert!(all_writes(&input).is_empty());
        let rows = records(&input);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "not_sent");
        let after: Value = serde_json::from_str(rows[0].2.as_ref().unwrap()).unwrap();
        assert_eq!(after["kind"], "dispatch-actor-confirmed-unsent");
        assert!(!input
            .source
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
        input.close().await;
    }
}

#[tokio::test]
async fn accounts30_composed_idle_refuses_source_edit_after_original_receipt_reservation() {
    let accounts = Accounts::new();
    let changed = accounts.edit.clone();
    let reached = Arc::new(AtomicBool::new(false));
    let observed = reached.clone();
    let (input, prepared) = Box::pin(selected(
        &accounts,
        ActionKind::Assignment,
        ResourceFault::ComposeRewards,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(AccountServerHook {
            command: 13017,
            occurrence: 2,
            callback: Box::new(move |_, destination| {
                let state: String =
                    rusqlite::Connection::open(destination.join("free-rewards-v1.sqlite3"))
                        .unwrap()
                        .query_row(
                            "SELECT state FROM free_reward_receipts WHERE task='hangji'",
                            [],
                            |row| row.get(0),
                        )
                        .unwrap();
                assert_eq!(state, "attempted");
                changed.apply();
                observed.store(true, Ordering::SeqCst);
            }),
        }),
    ))
    .await;
    let (input, result) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
    assert!(reached.load(Ordering::SeqCst));
    assert_eq!(
        result.summary.kind,
        crate::free_rewards::Kind::Failed,
        "{}",
        json!(result.summary)
    );
    assert!(all_writes(&input).is_empty());
    let db = rusqlite::Connection::open(journal(&input)).unwrap();
    let (state, after): (String, Option<String>) = db
        .query_row(
            "SELECT state,after_json FROM free_reward_receipts WHERE task='hangji'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "not_sent");
    assert!(after.is_some());
    assert!(!input
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
    input.close().await;
}
