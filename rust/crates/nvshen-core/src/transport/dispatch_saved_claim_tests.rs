//! Reload the real composition's stored claim, not a handwritten receipt surrogate.
use super::*;
use crate::receipts::dispatch_claim::{self, terminal_fixture::validate_existing, Boundary};
use rusqlite::{params, Connection};
use std::path::Path;

fn database(input: &Input) -> std::path::PathBuf {
    input.destination.path().join("free-rewards-v1.sqlite3")
}
fn claim(path: &Path) -> (String, String, String, String, String) {
    Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT id,role_key,state,before_json,after_json FROM dispatch_claim_receipts_v1
         WHERE json_extract(before_json,'$.kind')='dispatch-claim-original'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap()
}
fn replace(path: &Path, id: &str, state: &str, value: &Value) -> Vec<u8> {
    Connection::open(path)
        .unwrap()
        .execute(
            "UPDATE dispatch_claim_receipts_v1 SET state=?,after_json=? WHERE id=?",
            params![state, serde_json::to_string(value).unwrap(), id],
        )
        .unwrap();
    std::fs::read(path).unwrap()
}
async fn settled() -> Input {
    let input = scenario(
        Entry::Manual,
        ResourceFault::ComposeRewards,
        json!({"claim_only":true}),
        None,
    )
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(writes(&input), vec![23806]);
    let path = database(&input);
    let (_, role, state, before, _) = claim(&path);
    assert_eq!(state, "confirmed");
    let value: Value = serde_json::from_str(&before).unwrap();
    assert_eq!(value["admission"]["entry"], "SavedPlanPart");
    validate_existing(&path, &role).unwrap();
    input
}

#[tokio::test]
async fn saved_confirmed_claim_reload_rejects_arbitrary_terminal_object_without_repair() {
    let input = settled().await;
    let path = database(&input);
    let (id, role, _, _, _) = claim(&path);
    let bytes = replace(&path, &id, "confirmed", &json!({"terminal":true}));
    assert!(
        validate_existing(&path, &role).is_err(),
        "arbitrary JSON was accepted as independently confirmed SavedPlanPart"
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(writes(&input), vec![23806]);
    input.close().await;
}

#[tokio::test]
async fn saved_confirmed_claim_reload_recomputes_ack_subset_sequences_and_exact_remaining_state() {
    let input = settled().await;
    let path = database(&input);
    let (id, role, _, _, after) = claim(&path);
    let original: Value = serde_json::from_str(&after).unwrap();
    for fault in [
        "kind",
        "before",
        "beforeSequence",
        "ackSequence",
        "afterSequence",
        "ackFlag",
        "ackUnknown",
        "ackMissingMessage",
        "ackDuplicate",
        "ackEmpty",
        "ackForeign",
        "claimedEmpty",
        "claimedDuplicate",
        "claimedForeign",
        "claimedMismatch",
        "afterCommand",
        "afterUnknown",
        "afterCounter",
        "afterLostOrder",
        "afterChangedOrder",
        "afterRestoredClaim",
        "wallet",
        "unknown",
        "missing",
    ] {
        let mut value = original.clone();
        match fault {
            "kind" => value["kind"] = json!("other"),
            "before" => value["before"]["state"]["coin_times"] = json!(999),
            "beforeSequence" => value["before"]["sequence"] = json!(0),
            "ackSequence" => value["ackSequence"] = value["before"]["sequence"].clone(),
            "afterSequence" => value["after"]["sequence"] = value["ackSequence"].clone(),
            "ackFlag" => value["ack"]["flag"] = json!(0),
            "ackUnknown" => value["ack"]["unexpected"] = json!(true),
            "ackMissingMessage" => {
                value["ack"].as_object_mut().unwrap().remove("msg");
            }
            "ackDuplicate" => {
                let row = value["ack"]["order_list"][0].clone();
                value["ack"]["order_list"].as_array_mut().unwrap().push(row);
            }
            "ackEmpty" => value["ack"]["order_list"] = json!([]),
            "ackForeign" => value["ack"]["order_list"][0]["order_id"] = json!(999),
            "claimedEmpty" => value["claimed"] = json!([]),
            "claimedDuplicate" => value["claimed"] = json!([90, 90]),
            "claimedForeign" => value["claimed"] = json!([999]),
            "claimedMismatch" => value["claimed"] = json!([100]),
            "afterCommand" => value["after"]["command"] = json!(23801),
            "afterUnknown" => value["after"]["state"]["unexpected"] = json!(true),
            "afterCounter" => value["after"]["state"]["free_times"] = json!(99),
            "afterLostOrder" => {
                value["after"]["state"]["order_list"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }
            "afterChangedOrder" => {
                value["after"]["state"]["order_list"][0]["order_bid"] = json!(999)
            }
            "afterRestoredClaim" => {
                let restored = value["before"]["state"]["order_list"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["order_id"] == 90)
                    .unwrap()
                    .clone();
                value["after"]["state"]["order_list"]
                    .as_array_mut()
                    .unwrap()
                    .push(restored);
            }
            "wallet" => value["configuredRewardsAreWalletProof"] = json!(true),
            "unknown" => value["unexpected"] = json!(true),
            "missing" => {
                value.as_object_mut().unwrap().remove("claimed");
            }
            _ => unreachable!(),
        }
        let bytes = replace(&path, &id, "confirmed", &value);
        for lookup in [&role, &"a".repeat(64)] {
            assert!(
                validate_existing(&path, lookup).is_err(),
                "{fault}: damaged row was accepted"
            );
        }
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bytes,
            "{fault}: damaged row rewritten"
        );
        replace(&path, &id, "confirmed", &original);
        validate_existing(&path, &role).unwrap();
    }
    assert_eq!(writes(&input), vec![23806]);
    input.close().await;
}

#[tokio::test]
async fn saved_unsent_claim_reload_requires_original_terminal_kind_reason_and_scope() {
    for actor in [false, true] {
        let input = scenario(
            Entry::Manual,
            ResourceFault::ComposeRewards,
            json!({"claim_only":true}),
            None,
        )
        .await;
        let path = input.source.path().join("task_params.json");
        let change = Box::new(move || {
            let mut bytes = std::fs::read(&path).unwrap();
            bytes.push(b' ');
            std::fs::write(&path, bytes).unwrap();
        });
        if actor {
            crate::transport::dispatch_claim::set_queue_boundary(change);
        } else {
            dispatch_claim::set_boundary(Boundary::Reservation, change);
        }
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
        assert!(writes(&input).is_empty());
        let path = database(&input);
        let (id, role, state, _, raw) = claim(&path);
        assert_eq!(state, "not_sent");
        let original: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            original["kind"],
            if actor {
                "dispatch-actor-confirmed-unsent"
            } else {
                "dispatch-confirmed-unsent"
            }
        );
        validate_existing(&path, &role).unwrap();
        for fault in [
            "arbitrary",
            "wrongKind",
            "emptyReason",
            "longReason",
            "unknown",
            "foreignScope",
            "missingScope",
            "confirmedProof",
        ] {
            let mut value = original.clone();
            match fault {
                "arbitrary" => value = json!({"terminal":true}),
                "wrongKind" => value["kind"] = json!("other"),
                "emptyReason" => value["reason"] = json!(""),
                "longReason" => value["reason"] = json!("x".repeat(2049)),
                "unknown" => value["unexpected"] = json!(true),
                "foreignScope" if actor => value["scope"]["rid"] = json!(8),
                "missingScope" if actor => {
                    value.as_object_mut().unwrap().remove("scope");
                }
                "confirmedProof" => value = json!({"kind":"dispatch-batch-independent-removal"}),
                _ => continue,
            }
            let bytes = replace(&path, &id, "not_sent", &value);
            assert!(
                validate_existing(&path, &role).is_err(),
                "actor={actor}/{fault}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            replace(&path, &id, "not_sent", &original);
            validate_existing(&path, &role).unwrap();
        }
        input.close().await;
    }
}

#[tokio::test]
async fn saved_claim_cold_process_validates_long_history_and_preserves_corrupt_tail() {
    const CHILD: &str = "NVSHEN_DISPATCH17_COLD_HISTORY";
    if let Some(root) = std::env::var_os(CHILD) {
        let role = std::env::var("NVSHEN_DISPATCH17_COLD_ROLE").unwrap();
        let expected = std::env::var("NVSHEN_DISPATCH17_COLD_VALID").unwrap() == "true";
        assert_eq!(validate_existing(Path::new(&root), &role).is_ok(), expected);
        return;
    }
    let input = settled().await;
    let path = database(&input);
    let (id, role, _, _, _) = claim(&path);
    {
        let mut db = Connection::open(&path).unwrap();
        let tx = db.transaction().unwrap();
        for index in 1..=512 {
            tx.execute(
                "INSERT INTO dispatch_claim_receipts_v1
                 SELECT ?,role_key,identity,cycle,day,state,before_json,after_json,created,updated
                 FROM dispatch_claim_receipts_v1 WHERE id=?",
                params![format!("{index:032x}"), id],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    let test="transport::dispatch_actor_read::tests::composition::saved_receipts::saved_claim_cold_process_validates_long_history_and_preserves_corrupt_tail";
    for valid in [true, false] {
        if !valid {
            replace(
                &path,
                &format!("{:032x}", 512),
                "confirmed",
                &json!({"terminal":true}),
            );
        }
        let before = std::fs::read(&path).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--test-threads=1"])
            .env(CHILD, &path)
            .env("NVSHEN_DISPATCH17_COLD_ROLE", &role)
            .env("NVSHEN_DISPATCH17_COLD_VALID", valid.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    assert_eq!(writes(&input), vec![23806]);
    input.close().await;
}

#[tokio::test]
async fn saved_claim_real_sql_wait_rechecks_original_age_and_source_after_acquisition() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };
    use std::time::{Duration, Instant};
    for mode in ["stable", "source", "aged"] {
        let input = scenario(
            Entry::Manual,
            ResourceFault::ComposeRewards,
            json!({"claim_only":true}),
            None,
        )
        .await;
        let path = database(&input);
        let source = input.source.path().join("task_params.json");
        let reached = Arc::new(AtomicBool::new(false));
        let mark = reached.clone();
        let elapsed = Arc::new(Mutex::new(None));
        let duration = elapsed.clone();
        let threads = Arc::new(Mutex::new(Vec::new()));
        let handles = threads.clone();
        dispatch_claim::set_boundary(
            Boundary::FinalHandoff,
            Box::new(move || {
                if mode == "aged" {
                    std::thread::sleep(Duration::from_millis(8200));
                }
                let (locked, ready) = std::sync::mpsc::channel();
                let (busy, observed) = std::sync::mpsc::channel();
                let thread = std::thread::spawn(move || {
                    let db = Connection::open(path).unwrap();
                    db.execute_batch("BEGIN IMMEDIATE").unwrap();
                    locked.send(()).unwrap();
                    observed.recv_timeout(Duration::from_secs(10)).unwrap();
                    let at = Instant::now();
                    std::thread::sleep(Duration::from_millis(if mode == "aged" {
                        2100
                    } else {
                        250
                    }));
                    if mode == "source" {
                        let mut bytes = std::fs::read(&source).unwrap();
                        bytes.push(b' ');
                        std::fs::write(source, bytes).unwrap();
                    }
                    db.execute_batch("COMMIT").unwrap();
                    *duration.lock().unwrap() = Some(at.elapsed());
                });
                ready.recv().unwrap();
                handles.lock().unwrap().push(thread);
                dispatch_claim::schema_boundary::sql_wait_probe::observe_next_existing_open(busy)
                    .unwrap();
                dispatch_claim::set_boundary(
                    Boundary::FinalReceiptRead,
                    Box::new(move || {
                        mark.store(true, Ordering::SeqCst);
                    }),
                );
            }),
        );
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        for thread in threads.lock().unwrap().drain(..) {
            thread.join().unwrap();
        }
        assert!(
            reached.load(Ordering::SeqCst),
            "{mode}: did not acquire original SQL transaction"
        );
        assert!(
            elapsed.lock().unwrap().unwrap()
                >= Duration::from_millis(if mode == "aged" { 2100 } else { 250 })
        );
        assert_eq!(
            result.kind,
            if mode == "stable" {
                Kind::Completed
            } else {
                Kind::Failed
            },
            "{mode}: {}",
            json!(result)
        );
        assert_eq!(
            writes(&input),
            if mode == "stable" {
                vec![23806]
            } else {
                vec![]
            },
            "{mode}"
        );
        let (_, role, state, before, _) = claim(&database(&input));
        assert_eq!(
            state,
            if mode == "stable" {
                "confirmed"
            } else {
                "not_sent"
            },
            "{mode}"
        );
        let original: Value = serde_json::from_str(&before).unwrap();
        assert_eq!(original["admission"]["entry"], "SavedPlanPart");
        validate_existing(&database(&input), &role).unwrap();
        input.close().await;
    }
}

#[tokio::test]
async fn saved_refresh_first_alias_assigns_existing_eligible_order_before_any_refresh() {
    let input = scenario(
        Entry::Manual,
        ResourceFault::ComposeRewards,
        json!({"max_orders":1,"claim_first":false,"auto_refresh":false,
            "refresh_first":true,"refresh_max":2,"stop_on_coin":false,"unlimited":true}),
        None,
    )
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(result.done, 1);
    assert_eq!(writes(&input), vec![13018, 23802]);
    input.close().await;
    let input = fixture::input_scenario_with_options(
        Entry::Manual,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshToAssignment,
        Some(
            json!({"max_orders":1,"claim_first":false,"auto_refresh":false,
            "refresh_first":true,"refresh_max":1,"stop_on_coin":false,"unlimited":true}),
        ),
    )
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(result.done, 1);
    assert_eq!(writes(&input), vec![23804, 23802]);
    input.close().await;
}

#[tokio::test]
async fn saved_maintenance_monitor_failure_retains_confirmed_prefix_without_retry() {
    let input = scenario(
        Entry::Maintenance,
        ResourceFault::ComposeMonitorLostPool,
        row(),
        Some(care(2, true, true)),
    )
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Maintenance)).await;
    assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
    assert_eq!(result.done, 2);
    assert!(
        result.detail.contains("末态查询未完成"),
        "{}",
        result.detail
    );
    assert_eq!(writes(&input), vec![23806, 23802, 23802, 13018]);
    let rows = receipt_states(&input);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|(state, _)| state == "confirmed"));
    assert!(!result
        .evidence
        .iter()
        .any(|phase| phase["phase"] == "maintenance-monitor"));
    assert_eq!(
        input
            .commands
            .lock()
            .unwrap()
            .iter()
            .filter(|cmd| **cmd == 13017)
            .count(),
        4
    );
    input.close().await;
}
