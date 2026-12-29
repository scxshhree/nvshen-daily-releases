use super::*;
use crate::login::service::{ManualDailyPhase, ManualDailyStep};
use std::sync::Mutex;

fn keys(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}
struct ObservedStep {
    event: ManualDailyStep,
    writes: Vec<u16>,
}
fn observe_steps(input: &mut Input) -> Arc<Mutex<Vec<ObservedStep>>> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = events.clone();
    let commands = input.commands.clone();
    input.execution = input.execution.clone().observe_manual_daily(move |step| {
        let writes = commands.lock().unwrap().iter().copied()
            .filter(|command| matches!(*command, 13018 | 23806 | 23802 | 23804))
            .collect();
        output.lock().unwrap().push(ObservedStep { event: step, writes });
    });
    events
}
fn assert_step_history(input: &Input, saved: &Value, events: &[ObservedStep]) {
    let role = input.authority.admission.role();
    assert!(!events.is_empty());
    assert!(events.iter().map(|item| &item.event).all(|step| {
        (step.rid, &step.server_id, &step.role_name) == (role.rid, &role.server_id, &role.name)
    }));
    assert_eq!(saved["rows"][0]["stepSource"], "selectedTasks");
    assert_eq!(
        saved["rows"][0]["steps"],
        json!(events.iter().map(|item| &item.event).map(|step| json!({
            "task": step.task, "phase": step.phase, "detail": step.detail,
        })).collect::<Vec<_>>())
    );
}
fn assert_progress_order(events: &[ObservedStep], expected: &[(ManualDailyPhase, &[u16], &str)]) {
    let mut steps = events.iter().filter(|item| item.event.task == "dispatch");
    for (phase, writes, detail) in expected {
        assert!(
            steps.any(|step| step.event.phase == *phase && step.writes.as_slice() == *writes
                && step.event.detail.contains(*detail)),
            "missing dispatch {phase:?} {detail:?} at writes {writes:?}: {}",
            json!(events.iter().map(|item| (&item.event, &item.writes)).collect::<Vec<_>>()),
        );
    }
}
fn history(input: &Input) -> Value {
    serde_json::to_value(
        crate::history::Store::new(&input.destination.path().join("run-history-v1.sqlite3"))
            .list(&crate::history::Query {
                limit: 20,
                ..Default::default()
            })
            .unwrap(),
    )
    .unwrap()
}
fn enable_idle(input: &mut Input) {
    let store = crate::settings::Store::new(input.destination.path().join("settings.protected"));
    let current = store.snapshot().unwrap();
    let saved = store
        .save_task(
            current.revision.as_deref(),
            "hangji",
            json!({"dry_run":false}),
        )
        .unwrap();
    input.execution = crate::economic_callers::ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &input.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
}

#[test]
fn public_dispatch_registry_preserves_prior_entries_and_original_admission_requirement() {
    assert_eq!(crate::tasks::ENABLED.get(40),Some(&"dispatch"));
    assert_eq!(crate::tasks::ENABLED.get(41),Some(&"stonedun"));
    assert_eq!(crate::tasks::ENABLED.get(42),Some(&"arena"));
    assert_eq!(crate::tasks::ENABLED.get(43), Some(&"usegift"));
    assert_eq!(crate::tasks::ENABLED.get(44), Some(&"guildboss"));
    assert_eq!(crate::tasks::ENABLED.get(45), Some(&"guildbox"));
    assert_eq!(crate::tasks::ENABLED.get(46), Some(&"crossarena"));
    assert_eq!(crate::tasks::ENABLED.get(47), Some(&"interstellar"));
    assert_eq!(crate::tasks::ENABLED.get(48), Some(&"labyrinth"));
    assert_eq!(crate::tasks::ENABLED.get(49), Some(&"crossladder"));
    assert_eq!(crate::tasks::ENABLED.get(50), Some(&"stargodup"));
    assert_eq!(crate::tasks::ENABLED.get(51), Some(&"wish"));
    assert_eq!(crate::tasks::ENABLED.get(52), Some(&"trial"));
    assert_eq!(crate::tasks::ENABLED.get(53), Some(&"training"));
    assert_eq!(crate::tasks::ENABLED.get(54), Some(&"exchange"));
    assert_eq!(crate::tasks::ENABLED.get(55), Some(&"mallbuy"));
    assert_eq!(crate::tasks::ENABLED.get(56), Some(&"mallbuy_daily"));
    assert_eq!(crate::tasks::ENABLED.get(57), Some(&"arenateam"));
    assert_eq!(crate::tasks::ENABLED.get(58), Some(&"arenamany"));
    assert_eq!(crate::tasks::ENABLED.get(59), Some(&"practise"));
    assert_eq!(crate::tasks::ENABLED.get(60), Some(&"primus"));
    assert_eq!(crate::tasks::ENABLED.get(61), Some(&"heaven"));
    assert_eq!(crate::tasks::ENABLED.get(62), Some(&"element"));
    assert_eq!(crate::tasks::ENABLED.get(63), Some(&"bossrealm"));
    assert_eq!(crate::tasks::ENABLED.get(64), Some(&"helper"));
    assert_eq!(crate::tasks::ENABLED.get(65), Some(&"blackshop"));
    assert_eq!(crate::tasks::ENABLED.get(66), Some(&"guildsecret"));
    assert_eq!(crate::tasks::ENABLED.get(67), Some(&"gemrealm"));
    assert_eq!(crate::tasks::ENABLED.get(68), Some(&"elitematch"));
    assert_eq!(crate::status().unwrap().executable_tasks,97);
    assert_eq!(crate::status().unwrap().tasks,97);
    for key in ["battlepass","date","fastcombat","equipmake","tower","hangji"] {
        assert!(crate::plan(&keys(&[key,"dispatch","resources"])).unwrap().runnable);
    }
    assert!(crate::plan(&keys(&["dispatch","dispatch"])).is_err());
    assert!(crate::tasks::RewardOptions::from_saved("dispatch",&json!({"dry_run":false})).is_err());
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["recruit","guildrace","guildwar"] {
        assert!(crate::plan(&keys(&["dispatch",key])).unwrap().runnable);
    }
}

#[tokio::test]
async fn public_dispatch_runs_full_original_composition_and_persists_real_batch_history() {
    let mut input = scenario(Entry::Manual, ResourceFault::ComposeRewards, row(), None).await;
    let events = observe_steps(&mut input);
    let (input, result) = Box::pin(input.public(keys(&["dispatch", "resources"]))).await;
    let batch = result.unwrap();
    assert!(batch.stop_reason.is_none(), "{:?}", batch.stop_reason);
    assert_eq!(batch.results[0].task, "dispatch");
    assert_eq!(batch.results[0].kind, Kind::Completed);
    assert_eq!(batch.results[0].done, 2);
    assert!(batch.resources.is_some());
    assert_eq!(batch.results.len(),1);
    assert!(batch.remaining.is_empty());
    assert_eq!(writes(&input), vec![13018, 23806, 23802, 23802]);
    let saved = history(&input);
    assert_eq!(saved["total"], 1);
    assert_eq!(saved["rows"][0]["results"][0]["done"], 2);
    assert_eq!(saved["rows"][0]["id"].as_str(), batch.history_id.as_deref());
    let events = events.lock().unwrap();
    assert_step_history(&input, &saved, &events);
    let indexed = events.iter().map(|item| &item.event)
        .filter_map(|step| step.task_index.map(|index| (index, step.task.as_str(), step.phase)))
        .collect::<Vec<_>>();
    assert_eq!(indexed.len(), 4);
    assert_eq!(indexed[0], (0, "dispatch", ManualDailyPhase::Started));
    assert_eq!((indexed[1].0, indexed[1].1), (0, "dispatch"));
    assert_ne!(indexed[1].2, ManualDailyPhase::Started);
    assert_eq!(indexed[2], (1, "resources", ManualDailyPhase::Started));
    assert_eq!(indexed[3], (1, "resources", ManualDailyPhase::Completed));
    assert_progress_order(&events, &[
        (ManualDailyPhase::Started, &[], "开始核对派遣状态"),
        (ManualDailyPhase::Started, &[], "开始检查挂机奖励"),
        (ManualDailyPhase::Completed, &[13018], "派遣挂机"),
        (ManualDailyPhase::Started, &[13018], "开始领取派遣奖励"),
        (ManualDailyPhase::Completed, &[13018, 23806], "派遣领奖"),
        (ManualDailyPhase::Started, &[13018, 23806], "开始派单"),
        (ManualDailyPhase::Completed, &[13018, 23806, 23802], "派单 1 单"),
        (ManualDailyPhase::Started, &[13018, 23806, 23802], "开始派单"),
        (ManualDailyPhase::Completed, &[13018, 23806, 23802, 23802], "派单 1 单"),
    ]);
    drop(events);
    input.close().await;
}

#[tokio::test]
async fn public_dispatch_unknown_stops_mixed_batch_and_preserves_pending_without_retry() {
    let mut input = scenario(
        Entry::Manual,
        ResourceFault::ComposeClaimUnknown,
        row(),
        None,
    )
    .await;
    let events = observe_steps(&mut input);
    let (input, result) = Box::pin(input.public(keys(&["dispatch", "resources"]))).await;
    let batch = result.unwrap();
    assert!(batch.stop_reason.is_some());
    assert_eq!(batch.results.len(), 1);
    assert_eq!(batch.results[0].kind, Kind::Failed);
    assert_eq!(batch.remaining, keys(&["resources"]));
    assert_eq!(writes(&input), vec![13018, 23806]);
    assert_eq!(receipt_states(&input)[0].0, "attempted");
    let saved = history(&input);
    assert_eq!(saved["rows"][0]["remaining"], json!(["resources"]));
    assert_eq!(saved["rows"][0]["verification"][0]["writeResultUnknown"], true);
    let events = events.lock().unwrap();
    assert_step_history(&input, &saved, &events);
    assert!(events.iter().all(|step| step.event.task == "dispatch"));
    assert_progress_order(&events, &[
        (ManualDailyPhase::Started, &[13018], "开始领取派遣奖励"),
        (ManualDailyPhase::Pending, &[13018, 23806], "派遣领奖"),
    ]);
    drop(events);
    input.close().await;
}

#[tokio::test]
async fn public_dispatch_second_unknown_preserves_confirmed_first_assignment_in_live_history() {
    let mut input = scenario(
        Entry::Manual,
        ResourceFault::SecondWriteWrongEnergy,
        json!({"max_orders":3,"claim_first":false,"auto_refresh":false}),
        None,
    )
    .await;
    let events = observe_steps(&mut input);
    let (input, result) = Box::pin(input.public(keys(&["dispatch", "resources"]))).await;
    let batch = result.unwrap();
    assert!(batch.stop_reason.is_some());
    assert_eq!(batch.results.len(), 1);
    assert_eq!(batch.results[0].done, 1);
    assert_eq!(batch.remaining, keys(&["resources"]));
    assert_eq!(writes(&input), vec![23802, 23802]);
    assert_eq!(
        receipt_states(&input).iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
        vec!["confirmed", "attempted"]
    );

    let saved = history(&input);
    assert_eq!(saved["rows"][0]["id"].as_str(), batch.history_id.as_deref());
    assert_eq!(saved["rows"][0]["results"][0]["done"], 1);
    assert_eq!(saved["rows"][0]["verification"][0]["writeResultUnknown"], true);
    let events = events.lock().unwrap();
    assert_step_history(&input, &saved, &events);
    assert!(events.iter().all(|step| step.event.task == "dispatch"));
    assert_progress_order(&events, &[
        (ManualDailyPhase::Started, &[], "开始派单"),
        (ManualDailyPhase::Completed, &[23802], "派单 1 单"),
        (ManualDailyPhase::Started, &[23802], "开始派单"),
        (ManualDailyPhase::Pending, &[23802, 23802], "派单结果待核实"),
    ]);
    drop(events);
    input.close().await;
}

#[tokio::test]
async fn public_dispatch_refresh_progress_distinguishes_free_ticket_and_paid_settlement() {
    let mut input = Box::pin(input_scenario_with_settings(
        Entry::Manual,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshChain,
        Some(json!({"max_orders":2,"claim_first":false,"auto_refresh":true,
            "refresh_max":4,"stop_on_coin":false,"unlimited":true})),
        None,
    )).await;
    let events = observe_steps(&mut input);
    let (input, result) = Box::pin(input.public(keys(&["dispatch"]))).await;
    let batch = result.unwrap();
    assert!(batch.stop_reason.is_none(), "{:?}", batch.stop_reason);
    assert_eq!(batch.results[0].kind, Kind::Completed);
    assert_eq!(writes(&input), vec![23804; 4]);
    {
        let events = events.lock().unwrap();
        assert_step_history(&input, &history(&input), &events);
        assert_progress_order(&events, &[
            (ManualDailyPhase::Started, &[], "开始免费刷新"),
            (ManualDailyPhase::Completed, &[23804], "消耗 0 钻石（免费刷新）"),
            (ManualDailyPhase::Started, &[23804], "开始免费刷新"),
            (ManualDailyPhase::Completed, &[23804, 23804], "消耗 0 钻石（免费刷新）"),
            (ManualDailyPhase::Started, &[23804, 23804], "开始刷新券刷新"),
            (ManualDailyPhase::Completed, &[23804, 23804, 23804], "消耗 0 钻石（刷新券刷新）"),
            (ManualDailyPhase::Started, &[23804, 23804, 23804], "开始钻石刷新"),
            (ManualDailyPhase::Completed, &[23804, 23804, 23804, 23804], "消耗 30 钻石（钻石刷新）"),
        ]);
    }
    let db = rusqlite::Connection::open(input.source.path().join("diamond_spending.sqlite3")).unwrap();
    let paid: (i64, i64) = db.query_row(
        "SELECT COUNT(*),SUM(spent) FROM entries WHERE state='confirmed'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_eq!(paid, (1, 30));
    drop(db);
    input.close().await;
}

#[tokio::test]
async fn public_dispatch_and_separate_idle_task_reacquire_owned_lock_in_either_order() {
    for order in [keys(&["hangji", "dispatch"]), keys(&["dispatch", "hangji"])] {
        let mut input = scenario(Entry::Manual, ResourceFault::ComposeRewards, row(), None).await;
        enable_idle(&mut input);
        let (input, result) = Box::pin(input.public(order.clone())).await;
        let batch = result.unwrap();
        assert!(
            batch.stop_reason.is_none(),
            "{order:?}: {:?}",
            batch.stop_reason
        );
        assert_eq!(batch.results.len(), 2);
        assert!(batch
            .results
            .iter()
            .all(|summary| !matches!(summary.kind, Kind::Failed | Kind::Pending)));
        assert_eq!(writes(&input), vec![13018, 23806, 23802, 23802]);
        assert!(!idle_path(&input).with_extension("lock").exists());
        input.close().await;
    }
}

#[tokio::test]
async fn public_dispatch_saved_legacy_failure_stops_before_policy_native_io_or_history() {
    let input = scenario(Entry::Manual, ResourceFault::ComposeRewards, row(), None).await;
    write_fence(
        &input,
        json!({"daily_blocked":{"dispatch":"original unknown"}}),
    );
    let before = input.commands.lock().unwrap().clone();
    let (input, result) = Box::pin(input.public(keys(&["dispatch", "resources"]))).await;
    assert!(result.is_err());
    assert_eq!(*input.commands.lock().unwrap(), before);
    assert!(!input
        .destination
        .path()
        .join("run-history-v1.sqlite3")
        .exists());
    assert!(!input
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
    input.close().await;
}

#[tokio::test]
async fn gui20_saved_parameters_drive_public_execution_and_durable_claim_replay() {
    let mut input=scenario(Entry::Manual,ResourceFault::ComposeRewards,row(),None).await;
    let store=crate::settings::Store::new(input.destination.path().join("settings.protected"));
    let before=store.snapshot().unwrap();
    let source=std::fs::read(input.source.path().join("task_params.json")).unwrap();
    let saved=store.save_task(before.revision.as_deref(),"dispatch",
        json!({"max_orders":1,"claim_first":true,"auto_refresh":false})).unwrap();
    input.execution=crate::economic_callers::ExecutionAdmission::load(&store,
        saved.revision.as_deref(),&input.destination.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (input,result)=Box::pin(input.public(keys(&["dispatch"]))).await;
    let batch=result.unwrap();
    assert!(batch.stop_reason.is_none(),"{}",
        serde_json::to_string_pretty(&batch).unwrap());
    assert_eq!(batch.results[0].kind,Kind::Completed);
    assert_eq!(batch.results[0].done,1);
    assert_eq!(writes(&input),vec![13018,23806,23802]);
    assert_eq!(std::fs::read(input.source.path().join("task_params.json")).unwrap(),source);
    let role=input.authority.admission.role();
    let digest=crate::legacy_giftcode::role_digest(role.rid,&role.server_id).unwrap();
    crate::receipts::dispatch_claim::terminal_fixture::validate_existing(
        &input.destination.path().join("free-rewards-v1.sqlite3"),&digest).unwrap();
    let records=receipt_states(&input);
    assert_eq!(records.len(),2);
    let claim:Value=serde_json::from_str(&records[0].1).unwrap();
    assert_eq!(claim["admission"]["originalRow"]["settings"]["kind"],
        "store-captured-dispatch-saved-v2");
    input.close().await;
}
