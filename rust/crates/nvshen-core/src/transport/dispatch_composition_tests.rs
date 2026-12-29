use super::*;
use crate::{dispatch_execute::ActionKind, free_rewards::Kind};
use fixture::{input_scenario_with_settings, Input, ResourceFault};

#[path = "dispatch_saved_claim_tests.rs"]
mod saved_receipts;
#[path = "dispatch_public_entry_tests.rs"]
mod public_entry;
#[path = "dispatch_execution_facts_tests.rs"]
mod execution_facts;
#[path = "dispatch_reserved_budget_tests.rs"]
mod reserved_budget;

fn row() -> Value {
    json!({"max_orders":2,"claim_first":true,"auto_refresh":true,
    "refresh_max":2,"stop_on_coin":false,"unlimited":true})
}
fn care(maximum: u32, enabled: bool, idle: bool) -> Value {
    let mut value = crate::care::defaults();
    value["dispatch"]["max_orders"] = json!(maximum);
    value["dispatch"]["enabled"] = json!(enabled);
    value["dispatch"]["idle_enabled"] = json!(idle);
    value
}
async fn scenario(entry: Entry, fault: ResourceFault, row: Value, care: Option<Value>) -> Input {
    Box::pin(input_scenario_with_settings(
        entry,
        Fault::None,
        ActionKind::Assignment,
        fault,
        Some(row),
        care,
    ))
    .await
}
fn writes(input: &Input) -> Vec<u16> {
    input
        .commands
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|cmd| matches!(*cmd, 13018 | 23806 | 23802 | 23804))
        .collect()
}
fn receipt_states(input: &Input) -> Vec<(String, String)> {
    let db = rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3"))
        .unwrap();
    let mut query = db
        .prepare("SELECT state,before_json FROM dispatch_claim_receipts_v1 ORDER BY rowid")
        .unwrap();
    query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[tokio::test]
async fn compose_manual_original_service_orders_idle_claim_then_bounded_assignments() {
    let input = Box::pin(scenario(
        Entry::Manual,
        ResourceFault::ComposeRewards,
        row(),
        None,
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(result.done, 2);
    assert_eq!(writes(&input), vec![13018, 23806, 23802, 23802]);
    let receipts = receipt_states(&input);
    assert_eq!(receipts.len(), 3);
    assert!(receipts.iter().all(|(state, _)| state == "confirmed"));
    let claim: Value = serde_json::from_str(&receipts[0].1).unwrap();
    assert_eq!(claim["kind"], "dispatch-claim-original");
    assert_eq!(claim["admission"]["entry"], "SavedPlanPart");
    assert_eq!(
        claim["admission"]["originalRow"]["savedPlan"]["entry"],
        "Manual"
    );
    input.close().await;
}

#[tokio::test]
async fn compose_maintenance_drains_before_idle_and_continues_without_replenishing_budget() {
    let input = Box::pin(scenario(
        Entry::Maintenance,
        ResourceFault::ComposeRewards,
        row(),
        Some(care(2, true, true)),
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Maintenance)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(result.done, 2);
    assert_eq!(writes(&input), vec![23806, 23802, 23802, 13018]);
    let loops = result
        .evidence
        .iter()
        .filter(|phase| phase["result"]["kind"] == "dispatch-original-actor-consuming-action-loop")
        .collect::<Vec<_>>();
    assert_eq!(loops.len(), 2);
    assert_eq!(loops[0]["result"]["remaining"]["assignments"], 0);
    assert_eq!(loops[1]["result"]["assignments"], 0);
    let monitor=result.evidence.last().unwrap();
    assert_eq!(monitor["phase"],"maintenance-monitor");
    assert_eq!(monitor["result"]["pendingEnergy"],0);
    assert_eq!(monitor["result"]["orders"]["order_list"].as_array().unwrap()
        .iter().filter(|row|row["status"]==2).count(),2);
    assert!(monitor["result"]["nextOrderAt"].as_i64().unwrap()>monitor["result"]["serverNow"].as_i64().unwrap());
    {
        let commands=input.commands.lock().unwrap();
        assert_eq!(&commands[commands.len()-5..],&[1199,10300,23800,13017,1199]);
    }
    let receipts = receipt_states(&input);
    let claim: Value = serde_json::from_str(&receipts[0].1).unwrap();
    assert_eq!(
        claim["admission"]["originalRow"]["savedPlan"]["entry"],
        "Maintenance"
    );
    input.close().await;
}

#[tokio::test]
async fn compose_disabled_dispatch_with_enabled_idle_never_claims_or_assigns_orders() {
    let input = Box::pin(scenario(
        Entry::Maintenance,
        ResourceFault::ComposeRewards,
        row(),
        Some(care(2, false, true)),
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Maintenance)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(result.done, 0);
    assert_eq!(writes(&input), vec![13018]);
    input.close().await;
}

#[tokio::test]
async fn compose_claim_only_preserves_original_switch_and_never_collects_idle_or_assigns() {
    let input = Box::pin(scenario(
        Entry::Manual,
        ResourceFault::ComposeRewards,
        json!({"claim_only":true}),
        None,
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(writes(&input), vec![23806]);
    assert_eq!(receipt_states(&input).len(), 1);
    input.close().await;
}

#[tokio::test]
async fn compose_zero_and_dry_preserve_no_consumption_and_do_not_create_native_receipts() {
    for dry in [false, true] {
        let options = if dry {
            json!({"dry_run":true,"max_orders":2})
        } else {
            json!({"max_orders":0})
        };
        let input = Box::pin(scenario(
            Entry::Manual,
            ResourceFault::ComposeRewards,
            options,
            None,
        ))
        .await;
        let before = input.commands.lock().unwrap().clone();
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        assert_eq!(
            result.kind,
            if dry { Kind::Queried } else { Kind::Skipped },
            "{}",
            json!(result)
        );
        assert!(writes(&input).is_empty());
        assert!(!input
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
        assert!(!input.source.path().join("unattended.lock").exists());
        assert!(!input.source.path().join("idle_reward_receipts").exists());
        if !dry {
            assert_eq!(*input.commands.lock().unwrap(), before);
        }
        input.close().await;
    }
}

#[tokio::test]
async fn compose_idle_or_claim_unknown_stops_without_replaying_or_starting_assignments() {
    for fault in [
        ResourceFault::ComposeIdleUnknown,
        ResourceFault::ComposeClaimUnknown,
    ] {
        let input = Box::pin(scenario(Entry::Manual, fault, row(), None)).await;
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
        assert_eq!(
            writes(&input),
            if fault == ResourceFault::ComposeIdleUnknown {
                vec![13018]
            } else {
                vec![13018, 23806]
            }
        );
        assert_eq!(result.done, 0);
        if fault == ResourceFault::ComposeClaimUnknown {
            assert_eq!(receipt_states(&input)[0].0, "attempted");
        }
        let lock = idle_path(&input).with_extension("lock");
        assert_eq!(lock.exists(), fault == ResourceFault::ComposeIdleUnknown);
        if lock.exists() {
            let before = std::fs::read(&lock).unwrap();
            let role = input.authority.admission.role();
            let journal = crate::receipts::Journal::new(
                &input.destination.path().join("free-rewards-v1.sqlite3"));
            assert!(crate::legacy_idle::Guard::acquire(
                input.source.path(), role.rid, &role.server_id, journal, &identity(&input)).is_err());
            assert_eq!(std::fs::read(lock).unwrap(), before);
        }
        input.close().await;
    }
}

#[tokio::test]
async fn compose_headroom_deferral_preserves_idle_pool_but_can_dispatch_current_intelligence() {
    let input = Box::pin(scenario(
        Entry::Manual,
        ResourceFault::ComposeHeadroom,
        row(),
        None,
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(result.done, 2);
    assert_eq!(writes(&input), vec![23806, 23802, 23802]);
    assert_eq!(result.evidence[1]["result"]["kind"], "deferred");
    input.close().await;
}

#[tokio::test]
async fn compose_source_changed_after_claim_never_reloads_parameters_or_starts_assignments() {
    let input = Box::pin(scenario(
        Entry::Manual,
        ResourceFault::ComposeSourceAtClaim,
        row(),
        None,
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
    assert_eq!(writes(&input), vec![13018, 23806]);
    assert_eq!(receipt_states(&input)[0].0, "attempted");
    input.close().await;
}

#[tokio::test]
async fn compose_source_changed_during_idle_read_stops_original_engine_before_any_write() {
    let input = Box::pin(scenario(
        Entry::Manual,
        ResourceFault::ComposeSourceAtIdle,
        row(),
        None,
    ))
    .await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
    assert!(writes(&input).is_empty());
    assert!(!input
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
    input.close().await;
}

#[tokio::test]
async fn compose_daily_multi_step_snapshots_cannot_restore_budget_or_regress_after_continuation() {
    for fault in [
        ResourceFault::ComposeDailyStale,
        ResourceFault::ComposeDailyIncreasing,
        ResourceFault::ComposeDailyRegress,
        ResourceFault::ComposeDailyTarget,
    ] {
        let input = Box::pin(scenario(
            Entry::Daily,
            fault,
            json!({"max_orders":3,"claim_first":false}),
            None,
        ))
        .await;
        let (input, result) = Box::pin(input.composed(Entry::Daily)).await;
        let (kind, done) = match fault {
            ResourceFault::ComposeDailyRegress => (Kind::Failed, 2),
            ResourceFault::ComposeDailyTarget => (Kind::Failed, 1),
            _ => (Kind::Completed, 3),
        };
        assert_eq!(result.kind, kind, "{}", json!(result));
        assert_eq!(result.done, done, "{}", json!(result));
        assert_eq!(writes(&input), vec![23802; done]);
        let receipts = receipt_states(&input);
        assert_eq!(receipts.len(), done);
        for (_, raw) in receipts {
            let before: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(
                before["selection"]["plan"]["daily"]["progress"][0]["value"],
                1
            );
        }
        input.close().await;
    }
}

fn identity(input: &Input) -> String {
    let role = input.authority.admission.role();
    crate::spending::identity("account", "gjx", role.rid, &role.server_id).unwrap()
}
fn idle_path(input: &Input) -> std::path::PathBuf {
    let role = input.authority.admission.role();
    let raw = format!("[{}, {}]", role.rid, serde_json::to_string(&role.server_id).unwrap());
    let hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(raw.as_bytes()));
    input.source.path().join("idle_reward_receipts").join(format!("{hash}.json"))
}
fn write_fence(input: &Input, row: Value) -> Vec<u8> {
    let raw = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(identity(input)):row}})).unwrap();
    std::fs::write(input.source.path().join("unattended.json"), &raw).unwrap();
    raw
}

#[tokio::test]
async fn compose_legacy_dispatch_and_idle_keys_are_checked_without_claim_first() {
    for row in [
        json!({"daily_blocked":{"dispatch":"unknown"}}),
        json!({"daily_blocked":{"hangji":"unknown"}}),
        json!({"maintenance_state":"blocked"}),
        json!({"maintenance_state":"reserved"}),
        json!({"daily_state":"reserved"}),
    ] {
        let input = scenario(Entry::Manual, ResourceFault::ComposeRewards,
            json!({"max_orders":2,"claim_first":false}), None).await;
        let raw = write_fence(&input, row);
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
        assert!(writes(&input).is_empty());
        assert_eq!(std::fs::read(input.source.path().join("unattended.json")).unwrap(), raw);
        assert!(!input.destination.path().join("free-rewards-v1.sqlite3").exists());
        input.close().await;
    }
}

#[tokio::test]
async fn compose_existing_idle_pending_and_existence_lock_are_not_removed_or_bypassed() {
    for locked in [false, true] {
        let input = scenario(Entry::Manual, ResourceFault::ComposeRewards, row(), None).await;
        let receipt = idle_path(&input);
        std::fs::create_dir_all(receipt.parent().unwrap()).unwrap();
        let role = input.authority.admission.role();
        let raw = serde_json::to_vec(&json!({"version":1,"role":[role.rid,role.server_id],
            "pending":{"command":13018,"day":1,"pool":{"hook_time":600,"list":[{"bid":7,"num":1}]}}})).unwrap();
        let path = if locked { receipt.with_extension("lock") } else { receipt };
        std::fs::write(&path, &raw).unwrap();
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
        assert!(writes(&input).is_empty());
        assert_eq!(std::fs::read(path).unwrap(), raw);
        assert!(!input.destination.path().join("free-rewards-v1.sqlite3").exists());
        input.close().await;
    }
}

#[tokio::test]
async fn compose_holds_both_original_os_locks_through_idle_claim_and_settlement() {
    let input = scenario(Entry::Manual, ResourceFault::ComposeLegacyProbe, row(), None).await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Completed, "{}", json!(result));
    assert_eq!(writes(&input), vec![13018,23806,23802,23802]);
    assert!(!idle_path(&input).with_extension("lock").exists());
    assert!(!idle_path(&input).exists());
    input.close().await;
}

#[tokio::test]
async fn compose_running_legacy_changes_stop_engine_and_original_actor_before_writes() {
    for fault in [
        ResourceFault::ComposeLegacyAtIdle, ResourceFault::ComposeLegacyAtAction,
        ResourceFault::ComposeIdleReceiptAtRead, ResourceFault::ComposeIdleLockAtRead,
    ] {
        let input = scenario(Entry::Manual, fault, json!({"max_orders":2,"claim_first":false}), None).await;
        let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
        assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
        assert!(writes(&input).is_empty());
        assert!(!input.destination.path().join("free-rewards-v1.sqlite3").exists());
        if fault == ResourceFault::ComposeIdleLockAtRead {
            assert_eq!(std::fs::read(idle_path(&input).with_extension("lock")).unwrap(), b"foreign-owner");
        }
        input.close().await;
    }
}

#[tokio::test]
async fn compose_legacy_change_after_native_assignment_preserves_pending_and_never_repeats() {
    let input = scenario(Entry::Manual, ResourceFault::ComposeLegacyAfterWrite,
        json!({"max_orders":2,"claim_first":false}), None).await;
    let (input, result) = Box::pin(input.composed(Entry::Manual)).await;
    assert_eq!(result.kind, Kind::Failed, "{}", json!(result));
    assert_eq!(writes(&input), vec![23802]);
    assert_eq!(receipt_states(&input)[0].0, "attempted");
    input.close().await;
}

#[tokio::test]
async fn compose_disabled_maintenance_creates_no_legacy_execution_locks() {
    let input = scenario(Entry::Maintenance, ResourceFault::ComposeRewards,
        row(), Some(care(2,false,false))).await;
    let before = input.commands.lock().unwrap().clone();
    let (input, result) = Box::pin(input.composed(Entry::Maintenance)).await;
    assert_eq!(result.kind, Kind::Skipped, "{}", json!(result));
    assert_eq!(*input.commands.lock().unwrap(), before);
    assert!(!input.source.path().join("unattended.lock").exists());
    assert!(!input.source.path().join("idle_reward_receipts").exists());
    input.close().await;
}

#[tokio::test]
async fn compose_claim_aliases_and_idle_only_maintenance_keep_separate_legacy_keys() {
    for (entry, options, profile, blocked, allowed) in [
        (Entry::Manual, json!({"claim_only":true}), None, "guildbox", false),
        (Entry::Manual, json!({"claim_only":true}), None, "hangji", true),
        (Entry::Maintenance, row(), Some(care(2,false,true)), "dispatch", true),
        (Entry::Maintenance, row(), Some(care(2,false,true)), "hangji", false),
    ] {
        let input = scenario(entry, ResourceFault::ComposeRewards, options, profile).await;
        write_fence(&input, json!({"daily_blocked":{blocked:"unknown"}}));
        let (input, result) = Box::pin(input.composed(entry)).await;
        assert_eq!(result.kind, if allowed { Kind::Completed } else { Kind::Failed }, "{}",json!(result));
        assert_eq!(writes(&input), if allowed { vec![if entry==Entry::Manual {23806} else {13018}] } else {vec![]});
        input.close().await;
    }
}

#[tokio::test]
async fn compose_native_idle_handoff_rechecks_held_legacy_after_preparing_sendguard() {
    for change_lock in [false, true] {
        let input = scenario(Entry::Manual, ResourceFault::ComposeRewards, row(), None).await;
        let invocation = Box::pin(input.session.begin_dispatch_invocation(
            input.authority.admission.clone(), input.rules.clone(), &input.authority.cancel))
            .await.unwrap().hold_legacy().unwrap();
        let constraints = crate::run_scope::Constraints::role_day();
        constraints.hold_dispatch_phase(Arc::new(invocation.phase_guard().unwrap())).unwrap();
        let guard = input.scope.prepare(&input.session, &constraints, &input.authority.cancel).await.unwrap();
        if change_lock {
            std::fs::write(idle_path(&input).with_extension("lock"), b"replaced-at-handoff").unwrap();
        } else {
            write_fence(&input, json!({"maintenance_state":"blocked"}));
        }
        let error = input.session.request_guarded(Codec::bundled().unwrap(),
            RequestSpec { command:13018,expected:13018,effect:Effect::Mutation,timeout:Duration::from_secs(6) },
            &json!({}), &guard, &input.authority.cancel).await.unwrap_err();
        assert_eq!(error.outcome, Outcome::NotSent);
        assert!(writes(&input).is_empty());
        drop(guard);
        drop(constraints);
        drop(invocation);
        input.close().await;
    }
}

#[path="dispatch_complete_joint_native_tests.rs"]
mod complete_joint;
