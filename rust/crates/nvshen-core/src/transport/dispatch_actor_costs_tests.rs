use super::*;
use crate::{
    dispatch_execute::{
        receipt_binding::{costs::StoredCosts, StoredDraft},
        ActionKind,
    },
    receipts::{
        dispatch_claim::mutations::{Execution, MutationPermit},
        Journal,
    },
};
use fixture::{input_scenario, Input, ResourceFault};

fn journal(input: &Input) -> std::path::PathBuf {
    input.destination.path().join("free-rewards-v1.sqlite3")
}
fn progress(input: &Input) -> (String, Value) {
    rusqlite::Connection::open(journal(input))
        .unwrap()
        .query_row(
            "SELECT state,after_json FROM dispatch_claim_receipts_v1",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    serde_json::from_str(&r.get::<_, String>(1)?).unwrap(),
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
async fn execute(input: &Input) -> Value {
    let report = input
        .session
        .run_dispatch_action(
            input.authority.admission.clone(),
            input.rules.clone(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    assert!(report.failure().is_none(), "{}", report.evidence());
    report.evidence()
}

// This helper obtains real loopback packets; it does not construct a native cost fact from JSON.
async fn observed(input: &Input) -> (MutationPermit, NativeResources) {
    let before = Box::pin(input.before()).await.unwrap();
    let (draft, binding) = Box::pin(input.prepared_assignment(&before)).await;
    let execution = Execution::from_actor(&before, &input.session, &draft, &binding).unwrap();
    let mut permit = Journal::new(&journal(input))
        .reserve_dispatch_mutation(execution)
        .unwrap();
    permit.prepare().unwrap();
    let handoff = permit.handoff().unwrap();
    assert!(matches!(
        input
            .session
            .prepare_dispatch_attempt(&before, &draft, &binding, handoff, &input.authority.cancel,)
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
                timeout: Duration::from_secs(3),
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
            &before,
            &draft,
            &binding,
            &ack,
            input.rules.clone(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    let resources = input
        .session
        .capture_dispatch_resources(&after, &input.authority.cancel)
        .await
        .unwrap();
    permit
        .record_original_ack(OriginalActorAck {
            saved: before.saved.clone(),
            draft,
            binding,
            wire_cursor: cursor,
            packet: ack,
        })
        .unwrap();
    permit.record_original_list(&after).unwrap();
    (permit, resources)
}

#[tokio::test]
async fn costs_four_actions_persist_exact_touched_resource_proofs_without_global_bag_or_terminal_claim(
) {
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
        let proof = Box::pin(execute(&input)).await;
        assert_eq!(proof["postAck"]["actionCostsSaved"], true);
        assert_eq!(proof["postAck"]["resources"]["protocolCompleteBag"], false);
        assert_eq!(proof["operationConfirmed"], false);
        assert_eq!(proof["statisticsCommitted"], false);
        let (state, stored) = progress(&input);
        assert_eq!(state, "attempted");
        assert_eq!(stored["costs"]["kind"], "dispatch-action-costs-v1");
        assert_eq!(stored["costs"]["list"], stored["list"]);
        assert_eq!(
            stored["costs"]["totals"]["diamonds"],
            if action == ActionKind::DiamondRefresh30 {
                30
            } else {
                0
            }
        );
        assert_eq!(
            stored["costs"]["totals"]["tickets"],
            u32::from(action == ActionKind::TicketRefresh)
        );
        assert_eq!(
            stored["costs"]["totals"]["intelligence"],
            if action == ActionKind::Assignment {
                proof["draft"]["selection"]["intelligence"].clone()
            } else {
                json!(0)
            }
        );
        assert_eq!(writes(&input), 1);
        assert!(!input
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|cmd| matches!(*cmd, 10504 | 10505)));
        assert!(!input
            .destination
            .path()
            .join("run-history-v1.sqlite3")
            .exists());
        input.close().await;
    }
}

#[tokio::test]
async fn costs_replayed_corruption_is_rejected_and_never_cleared_or_replayed_on_restart() {
    let input = Box::pin(input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::DiamondRefresh30,
        ResourceFault::None,
    ))
    .await;
    Box::pin(execute(&input)).await;
    let (state, original) = progress(&input);
    assert_eq!(state, "attempted");
    let before: String = rusqlite::Connection::open(journal(&input))
        .unwrap()
        .query_row(
            "SELECT before_json FROM dispatch_claim_receipts_v1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let before: Value = serde_json::from_str(&before).unwrap();
    let native: StoredDraft = serde_json::from_value(before["native"].clone()).unwrap();
    let settings = &before["selection"]["settings"];
    serde_json::from_value::<StoredCosts>(original["costs"].clone())
        .unwrap()
        .validate(&native, settings)
        .unwrap();
    for fault in [
        "intelligence",
        "diamonds",
        "tickets",
        "instance",
        "bag",
        "before-bag",
        "full",
        "day",
        "gap",
        "list",
        "foreign-body",
        "extra-field",
    ] {
        let mut changed = original.clone();
        match fault {
            "intelligence" => changed["costs"]["totals"]["intelligence"] = json!(1),
            "diamonds" => changed["costs"]["totals"]["diamonds"] = json!(29),
            "tickets" => changed["costs"]["totals"]["tickets"] = json!(1),
            "instance" => changed["costs"]["totals"]["changed_ticket"] = json!(900),
            "bag" => changed["costs"]["bag_request"] = json!(0),
            "before-bag" => changed["costs"]["before_bag_end"] = json!(0),
            "full" => changed["costs"]["full_assets"] = json!(1),
            "day" => {
                let time = changed["costs"]["native_time"].as_i64().unwrap();
                changed["costs"]["native_time"] = json!(time + 86400);
            }
            "gap" => {
                changed["costs"]["history"]
                    .as_array_mut()
                    .unwrap()
                    .remove(1);
            }
            "list" => changed["costs"]["list"]["after_cursor"] = json!(1),
            "foreign-body" => {
                let frames = changed["costs"]["history"].as_array_mut().unwrap();
                let full = frames
                    .iter_mut()
                    .rev()
                    .find(|frame| frame["command"] == 10302)
                    .unwrap();
                full["body"] = json!([0, 0, 0, 0]);
            }
            _ => changed["costs"]["protocolCompleteBag"] = json!(true),
        }
        // A structural replay may reject JSON before the table check. Neither path repairs it.
        let rejected = match serde_json::from_value::<StoredCosts>(changed["costs"].clone()) {
            Ok(costs) => costs.validate(&native, settings).is_err(),
            Err(_) => true,
        };
        assert!(
            rejected,
            "Corrupt cost proof was structurally accepted: {fault}"
        );
        let raw = serde_json::to_string(&changed).unwrap();
        let db = rusqlite::Connection::open(journal(&input)).unwrap();
        db.execute("UPDATE dispatch_claim_receipts_v1 SET after_json=?", [&raw])
            .unwrap();
        let report = input
            .session
            .run_dispatch_action(
                input.authority.admission.clone(),
                input.rules.clone(),
                &input.authority.cancel,
            )
            .await
            .unwrap();
        assert!(report.failure().is_some(), "{fault}: {}", report.evidence());
        assert_eq!(report.evidence()["wireStarted"], false);
        assert_eq!(writes(&input), 1);
        let retained: String = db
            .query_row(
                "SELECT after_json FROM dispatch_claim_receipts_v1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, raw, "{fault}");
    }
    input.close().await;
}

#[tokio::test]
async fn costs_original_resource_owner_retains_both_os_locks_without_reviving_released_lease() {
    use crate::login::{lease::Lease, Channel};
    for account in [false, true] {
        let mut input = Box::pin(input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::Assignment,
            ResourceFault::None,
        ))
        .await;
        let (mut permit, resources) = Box::pin(observed(&input)).await;
        let fact = resources.original_costs().unwrap();
        let root = input._lease_root.path().to_owned();
        let role = input.authority.admission.role().clone();
        if account {
            input.authority.account_lease.take();
        } else {
            input.authority.role_lease.take();
        }
        assert!(input.authority.admission.recheck().is_err());
        let acquire = || {
            if account {
                Lease::account(&root, "account", Channel::Gjx)
            } else {
                Lease::role(&root, role.rid, &role.server_id)
            }
        };
        assert!(acquire().is_err());
        permit.record_original_costs(fact).unwrap();
        assert!(progress(&input).1["costs"].is_object());
        assert!(
            acquire().is_err(),
            "The resource owner released a lock during persistence"
        );
        drop(resources);
        assert!(acquire().is_ok());
        assert!(input.authority.admission.recheck().is_err());
        input.close().await;
    }
}

#[tokio::test]
async fn costs_known_original_fact_remains_savable_after_source_cancel_or_generation_drift() {
    for fault in ["source", "cancel", "generation"] {
        let input = Box::pin(input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::Assignment,
            ResourceFault::None,
        ))
        .await;
        let (mut permit, resources) = Box::pin(observed(&input)).await;
        let fact = resources.original_costs().unwrap();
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
        assert!(resources.check_current(&input.session).is_err());
        permit.record_original_costs(fact).unwrap();
        assert!(progress(&input).1["costs"].is_object());
        assert_eq!(progress(&input).0, "attempted");
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}

#[tokio::test]
async fn costs_foreign_original_actor_and_repeated_fact_cannot_modify_the_receipt() {
    let first = Box::pin(input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::None,
    ))
    .await;
    let second = Box::pin(input_scenario(
        Entry::Manual,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::None,
    ))
    .await;
    let (mut one, resources_one) = Box::pin(observed(&first)).await;
    let (mut two, resources_two) = Box::pin(observed(&second)).await;
    assert!(one
        .record_original_costs(resources_two.original_costs().unwrap())
        .is_err());
    assert!(progress(&first).1.get("costs").is_none());
    one.record_original_costs(resources_one.original_costs().unwrap())
        .unwrap();
    let original = progress(&first);
    assert!(one
        .record_original_costs(resources_one.original_costs().unwrap())
        .is_err());
    assert_eq!(progress(&first), original);
    two.record_original_costs(resources_two.original_costs().unwrap())
        .unwrap();
    assert!(progress(&second).1["costs"].is_object());
    assert_eq!(writes(&first), 1);
    assert_eq!(writes(&second), 1);
    first.close().await;
    second.close().await;
}

#[tokio::test]
async fn costs_missing_or_offset_resource_evidence_preserves_only_the_native_list() {
    for (action, fault) in [
        (ActionKind::Assignment, ResourceFault::EnergyOffset),
        (ActionKind::DiamondRefresh30, ResourceFault::DiamondOffset),
        (ActionKind::TicketRefresh, ResourceFault::MissingTicketDelta),
        (ActionKind::FreeRefresh, ResourceFault::ExtraItem),
        (ActionKind::Assignment, ResourceFault::PartialBag),
        (ActionKind::Assignment, ResourceFault::LateAssets),
    ] {
        let input = Box::pin(input_scenario(Entry::Manual, Fault::None, action, fault)).await;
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
            report.failure().is_some(),
            "{action:?}: {}",
            report.evidence()
        );
        assert_eq!(report.evidence()["postAck"]["independentListSaved"], true);
        assert_eq!(report.evidence()["postAck"]["actionCostsSaved"], false);
        assert_eq!(progress(&input).0, "attempted");
        assert!(progress(&input).1["list"].is_object());
        assert!(progress(&input).1.get("costs").is_none());
        assert_eq!(writes(&input), 1);
        input.close().await;
    }
}
