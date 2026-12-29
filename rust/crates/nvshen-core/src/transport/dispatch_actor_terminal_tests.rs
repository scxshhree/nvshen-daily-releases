use super::*;
use crate::dispatch_execute::ActionKind;
use fixture::{input_scenario, Input, ResourceFault};

fn journal(input: &Input) -> std::path::PathBuf {
    input.destination.path().join("free-rewards-v1.sqlite3")
}
fn stored(input: &Input) -> (String, Value) {
    rusqlite::Connection::open(journal(input))
        .unwrap()
        .query_row(
            "SELECT state,after_json FROM dispatch_claim_receipts_v1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    serde_json::from_str(&row.get::<_, String>(1)?).unwrap(),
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
fn statistics_db(input: &Input) -> rusqlite::Connection {
    let db =
        rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TABLE dispatch_rewards (
        identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,
        diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));
        CREATE TABLE untouched (value TEXT);
        INSERT INTO untouched VALUES ('original');",
    )
    .unwrap();
    db
}
async fn settled(input: &Input) -> Value {
    let report = Box::pin(input.session.run_dispatch_settled_action(
        input.authority.admission.clone(),
        input.rules.clone(),
        &input.authority.cancel,
    ))
    .await
    .unwrap();
    assert!(report.failure().is_none(), "{}", report.evidence());
    assert_eq!(report.evidence()["receiptPending"], false);
    assert_eq!(report.evidence()["operationConfirmed"], true);
    report.evidence()
}

#[tokio::test]
async fn terminal_four_actions_settle_exact_costs_and_only_original_paired_thirty_diamond_debit() {
    for action in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        let input = Box::pin(input_scenario(
            Entry::Manual,
            Fault::None,
            action,
            ResourceFault::None,
        ))
        .await;
        let db = if action == ActionKind::Assignment {
            Some(statistics_db(&input))
        } else {
            None
        };
        let proof = Box::pin(settled(&input)).await;
        let (state, raw) = stored(&input);
        assert_eq!(state, "confirmed");
        assert_eq!(raw["kind"], "dispatch-original-action-completed-v1");
        assert!(raw["progress"]["costs"].is_object());
        assert_eq!(proof["postAck"]["resources"]["protocolCompleteBag"], false);
        assert_eq!(
            raw["debit"].is_object(),
            action == ActionKind::DiamondRefresh30
        );
        if action == ActionKind::DiamondRefresh30 {
            assert_eq!(raw["debit"]["row"]["state"], "confirmed");
            assert_eq!(raw["debit"]["row"]["spent"], 30);
            assert_eq!(raw["debit"]["row"]["id"], raw["receipt_id"]);
        }
        if let Some(db) = db {
            assert_eq!(raw["statistics"]["kind"], "Recorded");
            assert_eq!(proof["statisticsCommitted"], true);
            assert_eq!(
                db.query_row("SELECT state FROM dispatch_rewards", [], |row| row
                    .get::<_, String>(0))
                    .unwrap(),
                "assigned"
            );
            assert_eq!(
                db.query_row("SELECT value FROM untouched", [], |row| row
                    .get::<_, String>(0))
                    .unwrap(),
                "original"
            );
        } else {
            assert_eq!(raw["statistics"]["kind"], "NotApplicable");
        }
        assert_eq!(writes(&input), 1);
        assert!(!input
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|cmd| matches!(*cmd, 10504 | 10505)));
        input.close().await;
    }
}

#[tokio::test]
async fn terminal_statistics_failure_is_a_warning_and_never_replays_a_confirmed_assignment() {
    for fault in ["missing", "schema", "trigger"] {
        let input = Box::pin(input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::Assignment,
            ResourceFault::None,
        ))
        .await;
        if fault != "missing" {
            let db = statistics_db(&input);
            if fault == "schema" {
                db.execute_batch("ALTER TABLE dispatch_rewards ADD COLUMN foreign_column TEXT")
                    .unwrap();
            } else {
                db.execute_batch(
                    "CREATE TRIGGER reject_reward BEFORE INSERT ON dispatch_rewards
                    BEGIN SELECT RAISE(ABORT,'injected'); END",
                )
                .unwrap();
            }
        }
        let proof = Box::pin(settled(&input)).await;
        assert_eq!(stored(&input).1["statistics"]["kind"], "Warning", "{fault}");
        assert_eq!(proof["postAck"]["terminal"]["statisticsWarning"], true);
        let next = Box::pin(input.session.run_dispatch_settled_action(
            input.authority.admission.clone(),
            input.rules.clone(),
            &input.authority.cancel,
        ))
        .await
        .unwrap();
        assert!(next.failure().is_none(), "{}", next.evidence());
        assert_eq!(writes(&input), 1);
        assert_eq!(stored(&input).0, "confirmed");
        input.close().await;
    }
}

#[tokio::test]
async fn terminal_post_sql_late_or_partial_input_preserves_attempted_costs_and_paid_debit() {
    for fault in [
        "partial",
        "assets",
        "bag",
        "source",
        "generation",
        "debit",
        "receipt",
    ] {
        let input = Box::pin(input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::DiamondRefresh30,
            ResourceFault::None,
        ))
        .await;
        let mut owner = Box::pin(finish::submitted(&input, false)).await;
        let source = input.source.path().join("task_params.json");
        let money = input.source.path().join("diamond_spending.sqlite3");
        let receipt = journal(&input);
        let generation = input.authority.generation.clone();
        owner.observe_before_completion(move |actor| match fault {
            "partial" => actor.buffer.extend([0u8, 0]),
            "assets" => {
                let assets = actor.latest_assets.as_ref().unwrap().data.as_ref().unwrap();
                actor
                    .buffer
                    .extend(fixture::frame(&actor.codec, 10302, assets));
            }
            "bag" => actor.buffer.extend(fixture::frame(
                &actor.codec,
                10504,
                &json!({"item_list":[]}),
            )),
            "source" => {
                let mut raw = std::fs::read(&source).unwrap();
                raw.push(b' ');
                std::fs::write(&source, raw).unwrap();
            }
            "generation" => {
                generation.fetch_add(1, Ordering::SeqCst);
            }
            "debit" => {
                rusqlite::Connection::open(&money)
                    .unwrap()
                    .execute("UPDATE entries SET spent=29", [])
                    .unwrap();
            }
            _ => {
                rusqlite::Connection::open(&receipt)
                    .unwrap()
                    .execute("UPDATE dispatch_claim_receipts_v1 SET after_json='{}'", [])
                    .unwrap();
            }
        });
        let report = input
            .session
            .finish_dispatch_settled_attempt(owner)
            .await
            .unwrap();
        assert!(report.failure().is_some(), "{fault}: {}", report.evidence());
        assert_eq!(report.evidence()["actionCostsSaved"], true);
        assert_eq!(report.evidence()["paidDebitSaved"], true);
        assert_eq!(report.evidence()["receiptConfirmed"], false);
        assert_eq!(stored(&input).0, "attempted");
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}

#[tokio::test]
async fn terminal_missing_or_offset_costs_never_unlock_the_original_receipt() {
    for (action, fault) in [
        (ActionKind::Assignment, ResourceFault::EnergyOffset),
        (ActionKind::DiamondRefresh30, ResourceFault::DiamondOffset),
        (ActionKind::TicketRefresh, ResourceFault::MissingTicketDelta),
        (ActionKind::Assignment, ResourceFault::PartialBag),
    ] {
        let input = Box::pin(input_scenario(Entry::Manual, Fault::None, action, fault)).await;
        let report = Box::pin(input.session.run_dispatch_settled_action(
            input.authority.admission.clone(),
            input.rules.clone(),
            &input.authority.cancel,
        ))
        .await
        .unwrap();
        assert!(report.failure().is_some());
        assert_eq!(report.evidence()["operationConfirmed"], false);
        assert_eq!(stored(&input).0, "attempted");
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}

#[tokio::test]
async fn terminal_corrupt_stored_completion_is_not_accepted_as_a_new_execution_authority() {
    let input = Box::pin(input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    ))
    .await;
    Box::pin(settled(&input)).await;
    let original = stored(&input).1;
    for fault in [
        "kind",
        "receipt",
        "costs",
        "debit",
        "paid-id",
        "statistics",
        "debit-native",
        "debit-balances",
        "extra",
    ] {
        let mut changed = original.clone();
        match fault {
            "kind" => changed["kind"] = json!("other"),
            "receipt" => changed["receipt_id"] = json!("a".repeat(32)),
            "costs" => changed["progress"]["costs"]["totals"]["diamonds"] = json!(0),
            "debit" => changed["debit"] = Value::Null,
            "paid-id" => changed["debit"]["row"]["id"] = json!("b".repeat(32)),
            "debit-native" => {
                let mut proof: Value =
                    serde_json::from_str(changed["debit"]["evidence"].as_str().unwrap()).unwrap();
                proof["native"]["diamonds"]["observedDiamonds"] = json!(29);
                changed["debit"]["evidence"] = json!(serde_json::to_string(&proof).unwrap());
            }
            "debit-balances" => {
                let mut proof: Value =
                    serde_json::from_str(changed["debit"]["evidence"].as_str().unwrap()).unwrap();
                proof["native"]["diamonds"]["goldBefore"] = Value::Null;
                proof["native"]["diamonds"]["goldAfter"] = Value::Null;
                changed["debit"]["evidence"] = json!(serde_json::to_string(&proof).unwrap());
            }
            "statistics" => changed["statistics"]["kind"] = json!("Recorded"),
            _ => changed["authority"] = json!(true),
        }
        let raw = serde_json::to_string(&changed).unwrap();
        let db = rusqlite::Connection::open(journal(&input)).unwrap();
        db.execute("UPDATE dispatch_claim_receipts_v1 SET after_json=?", [&raw])
            .unwrap();
        let report = Box::pin(input.session.run_dispatch_settled_action(
            input.authority.admission.clone(),
            input.rules.clone(),
            &input.authority.cancel,
        ))
        .await
        .unwrap();
        assert!(report.failure().is_some(), "{fault}");
        assert_eq!(writes(&input), 1);
        assert_eq!(
            db.query_row(
                "SELECT after_json FROM dispatch_claim_receipts_v1",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            raw
        );
    }
    input.close().await;
}

#[tokio::test]
async fn terminal_preserves_existing_reward_days_amounts_and_assigned_or_confirmed_rows() {
    use sha2::{Digest, Sha256};
    for state in ["pending", "assigned", "confirmed"] {
        let input = Box::pin(input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::Assignment,
            ResourceFault::None,
        ))
        .await;
        let before = Box::pin(input.before()).await.unwrap();
        let (draft, _) = Box::pin(input.prepared_assignment(&before)).await;
        let selection = draft.selection().unwrap();
        let order_key = format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&(
                    selection.order_id(),
                    selection.order_bid(),
                    crate::dispatch_execute::tests::NOW as u32 + 3600
                ))
                .unwrap()
            )
        );
        let db = statistics_db(&input);
        db.execute(
            "INSERT INTO dispatch_rewards VALUES (?,?,?,NULL,?)",
            rusqlite::params![
                before.saved.identity(),
                order_key,
                before.context.service_day() - 1,
                state
            ],
        )
        .unwrap();
        Box::pin(settled(&input)).await;
        let after: (i64, Option<i64>, String) = db
            .query_row(
                "SELECT day,diamonds,state FROM dispatch_rewards",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            after,
            (
                before.context.service_day() - 1,
                None,
                if state == "pending" {
                    "assigned"
                } else {
                    state
                }
                .into()
            )
        );
        assert_eq!(
            stored(&input).1["statistics"]["after"]["diamonds"],
            Value::Null
        );
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}

#[tokio::test]
async fn terminal_manual_daily_and_maintenance_retain_the_same_original_saved_source() {
    for entry in [Entry::Manual, Entry::Daily, Entry::Maintenance] {
        let input = Box::pin(input_scenario(
            entry,
            Fault::None,
            ActionKind::Assignment,
            ResourceFault::None,
        ))
        .await;
        let _db = statistics_db(&input);
        Box::pin(settled(&input)).await;
        let raw: String = rusqlite::Connection::open(journal(&input))
            .unwrap()
            .query_row(
                "SELECT before_json FROM dispatch_claim_receipts_v1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let before: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(before["selection"]["plan"]["entry"], json!(entry));
        let recorded = std::path::Path::new(before["selection"]["source"].as_str().unwrap());
        assert_eq!(
            std::fs::canonicalize(recorded).unwrap(),
            std::fs::canonicalize(input.source.path()).unwrap()
        );
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}
