//! Settings edits stop new work, not custody of an already received native ACK.
use super::*;
use crate::accounts::{AccountGuard, Binding, NewAccount, Store};
use fixture::input_scenario_with_account_guard;

struct Accounts {
    _folder: tempfile::TempDir,
    guard: AccountGuard,
}

#[tokio::test]
async fn settings31_care_only_import_keeps_original_absent_task_file_and_confirms_native_claim() {
    let accounts = Accounts::new();
    let (input, prepared) = Box::pin(input_scenario_with_account_guard(
        Entry::Manual,
        ActionKind::Assignment,
        ResourceFault::CareOnlyRewards,
        None, None, accounts.guard.clone(), None,
    )).await;
    assert!(!input.source.path().join("task_params.json").exists());
    prepare_reward_statistics(&input);
    let (input, run) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
    assert_eq!(run.summary.kind, crate::free_rewards::Kind::Completed, "{}", json!(run.summary));
    assert!(!run.facts.unresolved());
    assert_eq!(consuming_commands(&input).iter().filter(|command| **command == 23806).count(), 1);
    let receipt = phase_receipt_at(input.destination.path(), 23806);
    assert_eq!(receipt.2, "confirmed");
    let proof: Value = serde_json::from_str(receipt.4.as_ref().unwrap()).unwrap();
    assert_eq!(proof["claimed"], json!([90]));
    assert_eq!(proof["ack"]["flag"], 1);
    assert!(!input.source.path().join("task_params.json").exists());
    let db = rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    assert_eq!(db.query_row("SELECT COUNT(*) FROM dispatch_rewards WHERE state='confirmed'",
        [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    accounts.guard.recheck().unwrap();
    input.close().await;
}

#[tokio::test]
async fn settings31_result_bounds_reject_consuming_wire_with_or_without_phase_and_foreign_owner() {
    for composed in [false, true] {
        let input = Box::pin(scenario(ActionKind::Assignment, ResourceFault::None)).await;
        let invocation = Box::pin(input.session.begin_dispatch_invocation(
            input.authority.admission.clone(), input.rules.clone(), &input.authority.cancel,
        )).await.unwrap();
        let phase = invocation.phase_guard().unwrap();
        let constraints = Constraints::role_day();
        let derived = if composed {
            constraints.hold_dispatch_phase(Arc::new(phase)).unwrap();
            let bound = invocation.phase_guard().unwrap();
            constraints.for_dispatch_result(Some(Arc::new(bound.result_reader().unwrap()))).unwrap()
        } else {
            constraints.for_dispatch_result(None).unwrap()
        };
        assert!(derived.for_dispatch_result(None).is_err());
        let guard = input.scope.prepare(&input.session, &derived, &input.authority.cancel)
            .await.unwrap();
        assert!(guard.account_send_permit().is_err());
        let commands = input.commands.lock().unwrap().clone();
        let rejected = input.session.request_guarded(
            Codec::bundled().unwrap(),
            RequestSpec { command:13018, expected:13018, effect:Effect::Mutation,
                timeout:Duration::from_secs(2) },
            &json!({}), &guard, &input.authority.cancel,
        ).await;
        assert!(rejected.is_err());
        assert_eq!(*input.commands.lock().unwrap(), commands);
        assert!(consuming_commands(&input).is_empty());
        let foreign = Box::pin(scenario(ActionKind::Assignment, ResourceFault::None)).await;
        let foreign_invocation = Box::pin(foreign.session.begin_dispatch_invocation(
            foreign.authority.admission.clone(), foreign.rules.clone(), &foreign.authority.cancel,
        )).await.unwrap();
        let foreign_phase = foreign_invocation.phase_guard().unwrap().result_reader().unwrap();
        assert!(constraints.for_dispatch_result(Some(Arc::new(foreign_phase))).is_err());
        foreign.close().await;
        input.close().await;
    }
}

impl Accounts {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("accounts.json"));
        let native = crate::dispatch_execute::tests::Fixture::assignment(0);
        let mut account =
            NewAccount::temporary("account".into(), "fixture-password".into(), Channel::Gjx);
        account.binding = Some(Binding::from(native.context.role()));
        let saved = store.add(None, account).unwrap();
        let id = saved.accounts[0].id.clone();
        let selection = store
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap();
        Self {
            _folder: folder,
            guard: selection.guard_for(&id).unwrap().unwrap(),
        }
    }
}

type Receipt = (String, String, String, String, Option<String>);

fn receipts(input: &Input) -> Vec<Receipt> {
    receipts_at(&journal(input))
}

fn receipts_at(path: &std::path::Path) -> Vec<Receipt> {
    let db = rusqlite::Connection::open(path).unwrap();
    let mut statement = db
        .prepare(
            "SELECT id,identity,state,before_json,after_json
             FROM dispatch_claim_receipts_v1 ORDER BY rowid",
        )
        .unwrap();
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    rows
}

fn consuming_commands(input: &Input) -> Vec<u16> {
    input
        .commands
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|command| matches!(*command, 13018 | 23806 | 23802 | 23804))
        .collect()
}

#[tokio::test]
async fn settings31_saved_edit_after_native_ack_settles_original_assignment_and_paid_refresh() {
    for action in [ActionKind::Assignment, ActionKind::DiamondRefresh30] {
        let accounts = Accounts::new();
        let (input, prepared) = Box::pin(input_scenario_with_account_guard(
            Entry::Manual,
            action,
            if action == ActionKind::Assignment {
                ResourceFault::MultiAssignment
            } else {
                ResourceFault::None
            },
            None,
            None,
            accounts.guard.clone(),
            None,
        ))
        .await;
        assert!(prepared.account_guard().unwrap().same(&accounts.guard));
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
        let settings_path = input.destination.path().join("settings.protected");
        let store = crate::settings::Store::new(settings_path.clone());
        let original_settings = store.snapshot().unwrap();
        let revision = original_settings.revision.unwrap();
        let journal_path = journal(&input);
        let edited = Arc::new(std::sync::Mutex::new(None));
        let observed = edited.clone();
        let mut operation = ActionInput::capture(
            &input.session,
            input.authority.admission.clone(),
            input.rules.clone(),
        )
        .unwrap();
        operation.settle = true;
        operation.hook = Some(Hook::once(Point::AfterNativeReturn, move |actor, _| {
            assert!(actor
                .dispatch_reads
                .history
                .iter()
                .any(|row| row.packet.command == action.command()));
            let rows = receipts_at(&journal_path);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].2, "attempted");
            assert!(rows[0].4.is_none());
            let saved = store
                .save_task(Some(&revision), "dispatch", json!({"max_orders":0}))
                .unwrap();
            assert_ne!(saved.revision.as_deref(), Some(revision.as_str()));
            assert_eq!(saved.params["dispatch"]["max_orders"], 0);
            let raw = std::fs::read(&settings_path).unwrap();
            assert!(observed.lock().unwrap().replace((rows, raw)).is_none());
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
        let (before, changed_settings) = edited
            .lock()
            .unwrap()
            .take()
            .expect("The native ACK boundary was not reached");
        assert!(report.failure().is_some(), "{}", report.evidence());
        assert_eq!(consuming_commands(&input), vec![action.command()]);
        let evidence = report.evidence();
        assert_eq!(evidence["actions"].as_array().unwrap().len(), 1);
        assert_eq!(evidence["actions"][0]["operationConfirmed"], true);
        assert_eq!(evidence["actions"][0]["postAck"]["ackSaved"], true);
        assert_eq!(
            evidence["actions"][0]["postAck"]["independentListSaved"],
            true
        );
        assert_eq!(evidence["actions"][0]["postAck"]["actionCostsSaved"], true);
        let rows = receipts(&input);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, before[0].0);
        assert_eq!(rows[0].1, before[0].1);
        assert_eq!(rows[0].2, "confirmed");
        assert_eq!(rows[0].3, before[0].3);
        let after: Value = serde_json::from_str(rows[0].4.as_ref().unwrap()).unwrap();
        assert_eq!(after["kind"], "dispatch-original-action-completed-v1");
        assert!(after["progress"]["ack"].is_object());
        assert!(after["progress"]["list"].is_object());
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
                    |row| row.get::<_, i64>(0),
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
            assert_eq!(financial_state(&input), ("confirmed".into(), Some(30)));
        }
        let original_rows = receipts(&input);
        assert!(prepared.recheck().is_err());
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
        assert_eq!(receipts(&input), original_rows);
        assert_eq!(consuming_commands(&input), vec![action.command()]);
        assert_eq!(
            std::fs::read(input.destination.path().join("settings.protected")).unwrap(),
            changed_settings
        );
        accounts.guard.recheck().unwrap();
        input.close().await;
    }
}

#[derive(Clone, Copy, Debug)]
enum SavedChange {
    Task,
    Care,
}

#[derive(Clone)]
struct SavedEdit {
    path: std::path::PathBuf,
    revision: String,
    change: SavedChange,
    after: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

impl SavedEdit {
    fn new(input: &Input, change: SavedChange) -> Self {
        Self::at(input.destination.path(), change)
    }

    fn at(destination: &std::path::Path, change: SavedChange) -> Self {
        let path = destination.join("settings.protected");
        let store = crate::settings::Store::new(path.clone());
        Self {
            path,
            revision: store.snapshot().unwrap().revision.unwrap(),
            change,
            after: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    fn apply(&self) {
        let store = crate::settings::Store::new(self.path.clone());
        store.inject_external_change_for_test(Some(&self.revision),|document|match self.change{SavedChange::Task=>document["params"]["dispatch"]["max_orders"]=json!(0),SavedChange::Care=>{let enabled=document["care"]["dispatch"]["idle_enabled"].as_bool().unwrap();document["care"]["dispatch"]["idle_enabled"]=json!(!enabled);}}).unwrap();
        let saved=store.snapshot().unwrap();
        assert_ne!(saved.revision.as_deref(), Some(self.revision.as_str()));
        assert!(self
            .after
            .lock()
            .unwrap()
            .replace(std::fs::read(&self.path).unwrap())
            .is_none());
    }

    fn preserved(&self) {
        let saved = self.after.lock().unwrap();
        assert_eq!(
            &std::fs::read(&self.path).unwrap(),
            saved.as_ref().expect("The saved-settings edit did not run")
        );
    }
}

fn prepare_reward_statistics(input: &Input) {
    rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE dispatch_rewards (
             identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,
             diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));",
        )
        .unwrap();
}

fn phase_receipt_at(destination: &std::path::Path, command: u16) -> Receipt {
    let db = rusqlite::Connection::open(destination.join("free-rewards-v1.sqlite3")).unwrap();
    let sql = match command {
        13018 => {
            "SELECT id,identity,state,before_json,after_json
             FROM free_reward_receipts WHERE task='hangji'"
        }
        23806 => {
            "SELECT id,identity,state,before_json,after_json
             FROM dispatch_claim_receipts_v1
             WHERE json_extract(before_json,'$.kind')='dispatch-claim-original'"
        }
        _ => unreachable!(),
    };
    db.query_row(sql, [], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })
    .unwrap()
}

fn options_for_phase(command: u16) -> Value {
    match command {
        13018 => json!({"max_orders":2,"claim_first":true}),
        23806 => json!({"claim_only":true}),
        _ => unreachable!(),
    }
}

async fn phase_control(command: u16) -> Vec<u16> {
    let accounts = Accounts::new();
    let (input, prepared) = Box::pin(input_scenario_with_account_guard(
        Entry::Manual,
        ActionKind::Assignment,
        ResourceFault::ComposeRewards,
        Some(options_for_phase(command)),
        None,
        accounts.guard.clone(),
        None,
    ))
    .await;
    prepare_reward_statistics(&input);
    let (input, result) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
    assert_eq!(
        result.summary.kind,
        crate::free_rewards::Kind::Completed,
        "{}",
        json!(result.summary)
    );
    assert!(!result.facts.unresolved());
    assert_eq!(
        consuming_commands(&input),
        if command == 13018 {
            vec![13018, 23806, 23802, 23802]
        } else {
            vec![23806]
        }
    );
    assert_eq!(phase_receipt_at(input.destination.path(), command).2, "confirmed");
    let commands = input.commands.lock().unwrap().clone();
    accounts.guard.recheck().unwrap();
    input.close().await;
    commands
}

#[tokio::test]
async fn settings31_unchanged_saved_sources_complete_original_composed_idle_and_claim() {
    for command in [13018, 23806] {
        let commands = Box::pin(phase_control(command)).await;
        let sent = commands.iter().position(|entry| *entry == command).unwrap();
        assert!(commands[sent + 1..]
            .iter()
            .any(|entry| matches!(*entry, 13017 | 23800)));
    }
}

#[tokio::test]
async fn settings31_composed_idle_and_claim_saved_edits_after_ack_keep_original_receipts() {
    for command in [13018, 23806] {
        let control = Box::pin(phase_control(command)).await;
        let sent = control.iter().position(|entry| *entry == command).unwrap();
        let next_read = control[sent + 1];
        assert!(matches!(next_read, 1199 | 13017 | 23800));
        let occurrence = control[..=sent + 1]
            .iter()
            .filter(|entry| **entry == next_read)
            .count();
        for change in [SavedChange::Task, SavedChange::Care] {
            let accounts = Accounts::new();
            let observed = Arc::new(std::sync::Mutex::new(None));
            let callback_result = observed.clone();
            let (input, prepared) = Box::pin(input_scenario_with_account_guard(
                Entry::Manual,
                ActionKind::Assignment,
                ResourceFault::ComposeRewards,
                Some(options_for_phase(command)),
                None,
                accounts.guard.clone(),
                Some(fixture::AccountServerHook {
                    command: next_read,
                    occurrence,
                    callback: Box::new(move |_, destination| {
                        // This first read is requested only after send_once returned its ACK.
                        let before = phase_receipt_at(destination, command);
                        assert_eq!(before.2, "attempted");
                        assert!(before.4.is_none());
                        let edit = SavedEdit::at(destination, change);
                        edit.apply();
                        assert!(callback_result.lock().unwrap().replace((before, edit)).is_none());
                    }),
                }),
            ))
            .await;
            let original_revision = crate::settings::Store::new(
                input.destination.path().join("settings.protected"),
            )
            .snapshot()
            .unwrap()
            .revision
            .unwrap();
            prepare_reward_statistics(&input);
            let (input, result) = Box::pin(input.account_composed(Entry::Manual, &prepared)).await;
            let (before, edit) = observed
                .lock()
                .unwrap()
                .take()
                .expect("The original post-ACK read was not requested");
            assert_eq!(edit.revision, original_revision);
            assert_eq!(
                result.summary.kind,
                crate::free_rewards::Kind::Failed,
                "{command}/{change:?}: {}",
                json!(result.summary)
            );
            assert_eq!(consuming_commands(&input), vec![command]);
            assert!(!result.facts.unresolved());
            assert_eq!(result.facts.rewards().len(), 1);
            assert_eq!(result.facts.rewards()[0].0, command);
            assert_eq!(result.facts.rewards()[0].1.confirmed_count(), 1);
            let after = phase_receipt_at(input.destination.path(), command);
            assert_eq!(after.0, before.0);
            assert_eq!(after.1, before.1);
            assert_eq!(after.2, "confirmed");
            assert_eq!(after.3, before.3);
            let proof: Value = serde_json::from_str(after.4.as_ref().unwrap()).unwrap();
            if command == 13018 {
                assert_eq!(proof["ack"]["code"], 1);
                assert_eq!(proof["poolResetConfirmed"], true);
                assert_eq!(proof["credit"]["energyCreditVerified"], true);
                assert_eq!(proof["after"]["hook_time"], 0);
            } else {
                assert_eq!(proof["kind"], "dispatch-batch-independent-removal");
                assert_eq!(proof["ack"]["flag"], 1);
                assert_eq!(proof["claimed"], json!([90]));
                let db = rusqlite::Connection::open(
                    input.source.path().join("diamond_spending.sqlite3"),
                )
                .unwrap();
                assert_eq!(
                    db.query_row(
                        "SELECT COUNT(*) FROM dispatch_rewards WHERE state='confirmed'",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap(),
                    1
                );
            }
            assert!(input.authority.admission.check_new_work().is_err());
            edit.preserved();
            accounts.guard.recheck().unwrap();
            input.close().await;
        }
    }
}

#[tokio::test]
async fn settings31_all_four_actions_saved_edits_before_wire_are_confirmed_unsent() {
    for action in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        for point in [Point::Reserved, Point::BeforeWire, Point::BeforeFirstPoll] {
            let accounts = Accounts::new();
            let (input, _) = Box::pin(input_scenario_with_account_guard(
                Entry::Manual,
                action,
                ResourceFault::None,
                None,
                None,
                accounts.guard.clone(),
                None,
            ))
            .await;
            let edit = SavedEdit::new(&input, SavedChange::Task);
            let changed = edit.clone();
            let report = Box::pin(run(
                &input,
                Some(Hook::once(point, move |_, _| changed.apply())),
            ))
            .await;
            assert_eq!(report.failure().unwrap().outcome, Outcome::NotSent, "{action:?}");
            assert!(!report.wire_started);
            assert!(report.not_sent_saved, "{}", report.evidence());
            assert!(!report.receipt_pending);
            assert!(consuming_commands(&input).is_empty());
            let rows = receipts(&input);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].2, "not_sent");
            assert!(rows[0].4.is_some());
            if action == ActionKind::DiamondRefresh30 {
                assert_eq!(financial_state(&input), ("cancelled".into(), None));
            } else {
                assert!(!input.source.path().join("diamond_spending.sqlite3").exists());
            }
            assert!(input.authority.admission.check_new_work().is_err());
            edit.preserved();
            accounts.guard.recheck().unwrap();
            input.close().await;
        }
    }
}

async fn original_finish_owner(input: &Input) -> crate::transport::dispatch_actor_read::FinishOwnership {
    use crate::receipts::{dispatch_claim::mutations::Execution, Journal};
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
            .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel)
            .await
            .unwrap(),
        AttemptPreparation::Ready(_)
    ));
    let assets = input.session.latest_assets().await;
    let cursor = input.session.cached().await.last().unwrap().sequence;
    binding
        .guard()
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
            draft.read_expected_body(Codec::bundled().unwrap()).unwrap(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    assert_eq!(ack.command, command);
    crate::transport::dispatch_actor_read::FinishOwnership::capture(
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

async fn assert_old_work_stopped(input: &Input, edit: &SavedEdit, command: u16) {
    let before = receipts(input);
    assert!(input.authority.admission.check_new_work().is_err());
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
    assert_eq!(consuming_commands(input), vec![command]);
    assert_eq!(receipts(input), before);
    edit.preserved();
}

#[tokio::test]
async fn settings31_saved_edits_after_ack_persistence_or_before_terminal_preserve_original_results() {
    for change in [SavedChange::Task, SavedChange::Care] {
        for before_terminal in [false, true] {
            for action in [ActionKind::Assignment, ActionKind::DiamondRefresh30] {
                let accounts = Accounts::new();
                let (input, _) = Box::pin(input_scenario_with_account_guard(
                    Entry::Manual,
                    action,
                    ResourceFault::None,
                    None,
                    None,
                    accounts.guard.clone(),
                    None,
                ))
                .await;
                if action == ActionKind::Assignment {
                    prepare_reward_statistics(&input);
                }
                let mut owner = Box::pin(original_finish_owner(&input)).await;
                let original = receipts(&input);
                assert_eq!(original.len(), 1);
                assert_eq!(original[0].2, "attempted");
                assert!(original[0].4.is_none());
                let edit = SavedEdit::new(&input, change);
                let changed = edit.clone();
                let original_path = journal(&input);
                let callback = move |_: &mut Actor| {
                    let current = receipts_at(&original_path);
                    assert_eq!(current.len(), 1);
                    assert_eq!(current[0].2, "attempted");
                    let progress: Value =
                        serde_json::from_str(current[0].4.as_ref().unwrap()).unwrap();
                    assert!(progress["ack"].is_object());
                    if before_terminal {
                        assert!(progress["list"].is_object());
                        assert!(progress["costs"].is_object());
                    } else {
                        assert!(progress["list"].is_null());
                        assert!(progress["costs"].is_null());
                    }
                    changed.apply();
                };
                if before_terminal {
                    owner.observe_before_completion(callback);
                } else {
                    owner.observe_after_ack_persistence(callback);
                }
                let report = Box::pin(input.session.finish_dispatch_settled_attempt(owner))
                    .await
                    .unwrap();
                let evidence = report.evidence();
                assert!(
                    report.failure().is_none(),
                    "{action:?}/{change:?}/terminal={before_terminal}: {evidence}"
                );
                assert!(report.confirmed(), "{evidence}");
                assert_eq!(evidence["ackSaved"], true);
                assert_eq!(evidence["independentListSaved"], true);
                assert_eq!(evidence["actionCostsSaved"], true);
                assert_eq!(evidence["grantsReplay"], false);
                let rows = receipts(&input);
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].0, original[0].0);
                assert_eq!(rows[0].1, original[0].1);
                assert_eq!(rows[0].2, "confirmed");
                assert_eq!(rows[0].3, original[0].3);
                let after: Value = serde_json::from_str(rows[0].4.as_ref().unwrap()).unwrap();
                assert_eq!(after["kind"], "dispatch-original-action-completed-v1");
                assert!(after["progress"]["ack"].is_object());
                assert!(after["progress"]["list"].is_object());
                assert!(after["progress"]["costs"].is_object());
                if action == ActionKind::Assignment {
                    assert_eq!(evidence["statisticsCommitted"], true);
                    assert_eq!(after["statistics"]["kind"], "Recorded");
                    let db = rusqlite::Connection::open(
                        input.source.path().join("diamond_spending.sqlite3"),
                    )
                    .unwrap();
                    assert_eq!(
                        db.query_row(
                            "SELECT COUNT(*) FROM dispatch_rewards WHERE state='assigned'",
                            [],
                            |row| row.get::<_, i64>(0),
                        )
                        .unwrap(),
                        1
                    );
                } else {
                    assert_eq!(evidence["paidDebitSaved"], true);
                    assert_eq!(after["progress"]["costs"]["totals"]["diamonds"], 30);
                    assert_eq!(after["debit"]["row"]["state"], "confirmed");
                    assert_eq!(after["debit"]["row"]["spent"], 30);
                    assert_eq!(financial_state(&input), ("confirmed".into(), Some(30)));
                }
                Box::pin(assert_old_work_stopped(&input, &edit, action.command())).await;
                if action == ActionKind::DiamondRefresh30 {
                    assert_eq!(financial_state(&input), ("confirmed".into(), Some(30)));
                }
                accounts.guard.recheck().unwrap();
                input.close().await;
            }
        }
    }
}

#[tokio::test]
async fn settings31_partial_native_input_after_ack_preserves_original_pending_and_no_replay() {
    for change in [SavedChange::Task, SavedChange::Care] {
        let accounts = Accounts::new();
        let (input, _) = Box::pin(input_scenario_with_account_guard(
            Entry::Manual,
            ActionKind::DiamondRefresh30,
            ResourceFault::None,
            None,
            None,
            accounts.guard.clone(),
            None,
        ))
        .await;
        let edit = SavedEdit::new(&input, change);
        let changed = edit.clone();
        let report = Box::pin(run(
            &input,
            Some(Hook::once(Point::AfterNativeReturn, move |actor, _| {
                assert!(actor
                    .dispatch_reads
                    .history
                    .iter()
                    .any(|row| row.packet.command == 23804));
                changed.apply();
                actor.buffer.extend([0u8, 0]);
            })),
        ))
        .await;
        assert_eq!(report.failure().unwrap().outcome, Outcome::UnknownWrite);
        assert!(report.wire_started);
        assert!(report.receipt_pending);
        assert!(!report.not_sent_saved);
        assert_eq!(consuming_commands(&input), vec![23804]);
        let original = receipts(&input);
        assert_eq!(original.len(), 1);
        assert_eq!(original[0].2, "attempted");
        assert_eq!(financial_state(&input), ("pending".into(), None));
        let role = input.authority.admission.role();
        let identity =
            crate::spending::identity("account", "gjx", role.rid, &role.server_id).unwrap();
        let reopened = crate::receipts::Journal::new(&journal(&input));
        assert!(reopened
            .dispatch_public_preflight(&identity, role.rid, &role.server_id, true)
            .is_err());
        Box::pin(assert_old_work_stopped(&input, &edit, 23804)).await;
        assert_eq!(receipts(&input), original);
        assert_eq!(financial_state(&input), ("pending".into(), None));
        accounts.guard.recheck().unwrap();
        input.close().await;
    }
}

#[tokio::test]
async fn settings31_contradicting_native_costs_after_saved_edit_remain_pending_without_replay() {
    let accounts = Accounts::new();
    let (input, _) = Box::pin(input_scenario_with_account_guard(
        Entry::Manual,
        ActionKind::DiamondRefresh30,
        ResourceFault::WrongDiamonds,
        None,
        None,
        accounts.guard.clone(),
        None,
    ))
    .await;
    let edit = SavedEdit::new(&input, SavedChange::Task);
    let changed = edit.clone();
    let report = Box::pin(run(
        &input,
        Some(Hook::once(Point::AfterNativeReturn, move |_, _| changed.apply())),
    ))
    .await;
    assert!(report.failure().is_some(), "{}", report.evidence());
    assert!(report.wire_started);
    assert!(report.receipt_pending);
    assert!(!report.not_sent_saved);
    assert_eq!(report.evidence()["postAck"]["ackSaved"], true);
    assert_eq!(report.evidence()["postAck"]["independentListSaved"], true);
    assert_eq!(report.evidence()["postAck"]["actionCostsSaved"], false);
    let original = receipts(&input);
    assert_eq!(original.len(), 1);
    assert_eq!(original[0].2, "attempted");
    let progress: Value = serde_json::from_str(original[0].4.as_ref().unwrap()).unwrap();
    assert!(progress["ack"].is_object());
    assert!(progress["list"].is_object());
    assert!(progress["costs"].is_null());
    assert_eq!(financial_state(&input), ("pending".into(), None));
    Box::pin(assert_old_work_stopped(&input, &edit, 23804)).await;
    assert_eq!(receipts(&input), original);
    assert_eq!(financial_state(&input), ("pending".into(), None));
    accounts.guard.recheck().unwrap();
    input.close().await;
}
