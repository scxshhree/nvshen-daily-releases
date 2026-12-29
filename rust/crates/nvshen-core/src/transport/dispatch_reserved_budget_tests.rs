use super::*;
#[path = "dispatch_native_results_tests.rs"]
mod native_results;
use crate::{
    accounts::{Binding, Summary},
    care::{
        planner::Ledger,
        runtime_store::{execution::Execution, Reservation, Store},
    },
    economic_callers::dispatch_plan::read_admission::PreparedRead,
    login::Channel,
};

fn settings(limit: u64, unlimited: bool) -> Value {
    let mut value = care(2, true, false);
    value["daily"]["enabled"] = json!(false);
    value["gem"]["enabled"] = json!(false);
    value["goldtouch"]["enabled"] = json!(false);
    value["exploration"]["enabled"] = json!(false);
    value["dispatch"]["unlimited"] = json!(unlimited);
    value["dispatch"]["cycle_gold"] = json!(limit);
    value["dispatch"]["day_gold"] = json!(limit);
    value["dispatch"]["diamond_refresh"] = json!(true);
    value["dispatch"]["max_refresh"] = json!(8);
    value
}
fn summary(input: &Input) -> Summary {
    let role = input.authority.admission.role();
    Summary {
        id: "reserved-fixture".into(),
        account: "account".into(),
        channel: Channel::Gjx,
        note: String::new(),
        enabled: true,
        has_password: false,
        primary_role: Some(Binding {
            rid: role.rid,
            server_id: role.server_id.clone(),
            name: role.name.clone(),
        }),
    }
}
fn revision(input: &Input) -> String {
    crate::settings::Store::new(input.destination.path().join("settings.protected"))
        .snapshot()
        .unwrap()
        .revision
        .unwrap()
}
fn reserve(
    input: &Input,
    spent: u64,
    day: &str,
) -> (Store, Reservation, Execution, crate::care::planner::Plan) {
    let ledger = json!({"schema":1,"enabled":true,"roles":{(identity(input)):{
        "spent":spent,"spend_day":day
    }}});
    reserve_ledger(input, ledger, &[summary(input)])
}
fn reserve_ledger(
    input: &Input,
    ledger: Value,
    accounts: &[Summary],
) -> (Store, Reservation, Execution, crate::care::planner::Plan) {
    let settings: Value = serde_json::from_slice(
        &std::fs::read(input.source.path().join("unattended_settings.json")).unwrap(),
    )
    .unwrap();
    let plan = Ledger::from_value(ledger.clone())
        .unwrap()
        .plan(accounts, &settings, crate::dispatch_execute::tests::NOW)
        .unwrap()
        .unwrap();
    assert_eq!(plan.evidence()["kind"], "maintenance");
    let path = input.destination.path().join("caretaker.protected");
    std::fs::write(
        &path,
        crate::credentials::protect(
            &serde_json::to_vec(&json!({
                "schema":1,"state":ledger,"pending":null
            }))
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let store = Store::new(path).unwrap();
    let state = store.snapshot().unwrap();
    let reservation = store.reserve(state.revision.as_deref(), &plan).unwrap();
    let execution = store
        .bind_maintenance(&reservation, &plan, &revision(input))
        .unwrap();
    (store, reservation, execution, plan)
}
fn prepared(input: &Input, execution: &Execution) -> PreparedRead {
    let role = input.authority.admission.role();
    input
        .execution
        .preflight_dispatch_read("account", "gjx", role, Entry::Maintenance)
        .unwrap()
        .bind_caretaker(execution.select("account", "gjx", role).unwrap())
        .unwrap()
}
fn day() -> String {
    chrono::DateTime::from_timestamp(crate::dispatch_execute::tests::NOW, 0)
        .unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
        .format("%Y-%m-%d")
        .to_string()
}
async fn refresh_input(settings: Value) -> Input {
    Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshChain,
        Some(
            json!({"max_orders":2,"claim_first":false,"auto_refresh":true,
            "refresh_max":8,"stop_on_coin":false,"unlimited":true}),
        ),
        Some(settings),
    ))
    .await
}
fn archive(input: &Input) -> Value {
    let db = rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3"))
        .unwrap();
    let raw: String = db
        .query_row(
            "SELECT before_json FROM dispatch_claim_receipts_v1 ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    serde_json::from_str::<Value>(&raw).unwrap()["selection"].clone()
}

#[tokio::test]
async fn budget25_prior_daily_spend_caps_original_native_loop_and_replays_after_stop() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let (store, reservation, execution, _) = reserve(&input, 90, &day());
    let prepared = prepared(&input, &execution);
    assert_eq!(prepared.preflight_plan().remaining().gold(), Some(30));
    assert!(prepared.preflight_plan().evidence()["caretakerReservation"].is_object());
    let (input, run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(prepared)))).await;
    assert!(run.facts.completed(), "{}", json!(run.summary));
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (0, 4, 30));
    assert_eq!(writes(&input), vec![23804; 4]);
    let selection = archive(&input);
    let replay = crate::dispatch_plan::receipt_replay::replay_saved(
        &selection["settings"],
        &selection["plan"],
    )
    .unwrap();
    assert_eq!(replay.remaining().gold(), Some(30));
    store
        .set_enabled(Some(reservation.revision()), false)
        .unwrap();
    assert!(run.facts.saved().unwrap().recheck().is_ok());
    assert!(crate::dispatch_plan::receipt_replay::replay_saved(
        &selection["settings"],
        &selection["plan"]
    )
    .is_ok());
    let mut changed = selection["plan"].clone();
    changed["remaining"]["gold"] = json!(120);
    assert!(
        crate::dispatch_plan::receipt_replay::replay_saved(&selection["settings"], &changed)
            .is_err()
    );
    input.close().await;
}

#[tokio::test]
async fn budget25_zero_remaining_preserves_free_and_ticket_refreshes_without_paid_wire() {
    let input = refresh_input(settings(120, false)).await;
    let (_, _, execution, _) = reserve(&input, 120, &day());
    let prepared = prepared(&input, &execution);
    assert_eq!(prepared.preflight_plan().remaining().gold(), Some(0));
    let (input, run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(prepared)))).await;
    assert!(run.facts.completed(), "{}", json!(run.summary));
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (0, 3, 0));
    assert_eq!(writes(&input), vec![23804; 3]);
    assert!(!input
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
    input.close().await;
}

#[tokio::test]
async fn budget25_stop_and_resume_never_revive_an_old_selected_binding() {
    let input = refresh_input(settings(120, false)).await;
    let (store, reservation, execution, plan) = reserve(&input, 90, &day());
    let prepared = prepared(&input, &execution);
    assert!(store
        .bind_maintenance(&reservation, &plan, &revision(&input))
        .is_err());
    assert!(
        Store::new(input.destination.path().join("caretaker.protected"))
            .unwrap()
            .bind_maintenance(&reservation, &plan, &revision(&input))
            .is_err()
    );
    let stopped = store
        .set_enabled(Some(reservation.revision()), false)
        .unwrap();
    let resumed = store
        .set_enabled(stopped.revision.as_deref(), true)
        .unwrap();
    assert_eq!(resumed.pending_id.as_deref(), Some(reservation.id()));
    assert!(prepared.recheck().is_err());
    let before = input.commands.lock().unwrap().clone();
    let (input, run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(prepared)))).await;
    assert!(!run.facts.completed());
    assert_eq!(*input.commands.lock().unwrap(), before);
    assert!(writes(&input).is_empty());
    input.close().await;
}

#[tokio::test]
async fn budget25_duplicate_foreign_role_revision_and_profile_cannot_replace_reservation() {
    let input = refresh_input(settings(120, false)).await;
    let (_, _, execution, _) = reserve(&input, 90, &day());
    let role = input.authority.admission.role();
    let mut foreign = role.clone();
    foreign.name.push_str("-other");
    assert!(execution.select("account", "gjx", &foreign).is_err());
    assert!(execution.select("other", "gjx", role).is_err());
    let bound = execution.select("account", "gjx", role).unwrap();
    bound
        .check_server_time(crate::dispatch_execute::tests::NOW)
        .unwrap();
    assert!(bound
        .check_server_time(crate::dispatch_execute::tests::NOW - 1)
        .is_err());
    assert!(bound
        .check_server_time(crate::dispatch_execute::tests::NOW + 86400)
        .is_err());
    let evidence = serde_json::to_value(bound.evidence()).unwrap();
    let selected = input
        .execution
        .preflight_dispatch_read("account", "gjx", role, Entry::Maintenance)
        .unwrap();
    let mut different = selected.preflight_plan().resolved_profile().clone();
    different["dispatch"]["max_orders"] = json!(1);
    assert!(bound
        .recheck(&identity(&input), &revision(&input), &different)
        .is_err());
    assert!(bound
        .recheck(
            &identity(&input),
            &"a".repeat(64),
            selected.preflight_plan().resolved_profile()
        )
        .is_err());
    let original_selection = selected.clone();
    let selected = selected.bind_caretaker(bound).unwrap();
    assert!(!selected.same(&original_selection));
    assert!(execution.select("account", "gjx", role).is_err());
    selected.start_caretaker().unwrap();
    assert!(selected.clone().start_caretaker().is_err());
    for field in ["pending_digest", "settings_revision", "batch"] {
        let mut changed = evidence.clone();
        changed[field] = json!("invalid");
        let changed =
            serde_json::from_value::<crate::care::runtime_store::execution::Evidence>(changed)
                .unwrap();
        assert!(
            changed
                .budget(
                    &identity(&input),
                    &revision(&input),
                    selected.preflight_plan().resolved_profile()
                )
                .is_err(),
            "{field}"
        );
    }
    assert!(writes(&input).is_empty());
    input.close().await;
}

#[tokio::test]
async fn budget25_previous_day_and_unlimited_preferences_preserve_original_meaning() {
    for unlimited in [false, true] {
        let input = refresh_input(settings(120, unlimited)).await;
        let (_, _, execution, _) = reserve(&input, 120, "2026-01-01");
        let selected = prepared(&input, &execution);
        assert_eq!(
            selected.preflight_plan().remaining().gold(),
            if unlimited { None } else { Some(120) }
        );
        assert_eq!(selected.preflight_plan().remaining().assignments(), 2);
        assert_eq!(selected.preflight_plan().remaining().refreshes(), 8);
        assert!(writes(&input).is_empty());
        input.close().await;
    }
}

#[tokio::test]
async fn budget25_selected_subgroup_does_not_bind_an_unselected_first_witness_role() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let mut other = summary(&input);
    other.id = "unselected-first".into();
    other.account = "other-account".into();
    other.primary_role.as_mut().unwrap().rid = 88;
    let identity =
        crate::spending::identity(&other.account, other.channel.id(), 88, "ns_300").unwrap();
    let ledger =
        json!({"schema":1,"enabled":true,"roles":{(identity):{"maintenance_state":"blocked"}}});
    let (_, _, execution, plan) = reserve_ledger(&input, ledger, &[other, summary(&input)]);
    assert_eq!(plan.evidence()["accountIds"], json!(["reserved-fixture"]));
    let prepared = prepared(&input, &execution);
    assert_eq!(prepared.preflight_plan().remaining().gold(), Some(120));
    assert!(writes(&input).is_empty());
    input.close().await;
}

#[tokio::test]
async fn budget25_stop_after_native_ack_preserves_known_receipt_and_never_starts_another_write() {
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::Assignment,
        ResourceFault::StopCaretakerAfterWrite,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
    ))
    .await;
    let (store, reservation, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    let (input, run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(!run.facts.completed());
    assert_eq!(writes(&input), vec![23802]);
    let state = store.snapshot().unwrap();
    assert_eq!(state.ledger.value()["enabled"], false);
    assert_eq!(state.pending_id.as_deref(), Some(reservation.id()));
    let db = rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3"))
        .unwrap();
    let (status, raw): (String, String) = db
        .query_row(
            "SELECT state,after_json FROM dispatch_claim_receipts_v1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let retained: Value = serde_json::from_str(&raw).unwrap();
    assert!(matches!(status.as_str(), "attempted" | "confirmed"));
    assert!(
        retained["ack"].is_object() || retained["progress"]["ack"].is_object(),
        "{raw}"
    );
    input.close().await;
}

#[tokio::test]
async fn budget25_all_twelve_selected_roles_keep_the_same_batch_and_independent_single_use() {
    let input = Box::pin(refresh_input(settings(120, false))).await;
    let accounts: Vec<_> = (0..12)
        .map(|index| {
            let mut row = summary(&input);
            row.id = format!("reserved-{index}");
            row.account = format!("fixture-{index}");
            row.primary_role.as_mut().unwrap().rid = 7 + index;
            row
        })
        .collect();
    let roles = accounts
        .iter()
        .map(|account| {
            let binding = account.primary_role.as_ref().unwrap();
            (
                account.account.clone(),
                "gjx".to_owned(),
                crate::login::gateway::Role {
                    rid: binding.rid,
                    server_id: binding.server_id.clone(),
                    name: binding.name.clone(),
                    level: 80,
                },
            )
        })
        .collect::<Vec<_>>();
    let original = input
        .execution
        .preflight_all_dispatch_reads(&roles, Entry::Maintenance)
        .unwrap();
    let ledger = json!({"schema":1,"enabled":true,"roles":{}});
    let (_, _, execution, plan) = reserve_ledger(&input, ledger, &accounts);
    assert_eq!(plan.evidence()["accountIds"].as_array().unwrap().len(), 12);
    let mut batches = std::collections::BTreeSet::new();
    for (account, channel, role) in roles {
        let bound = execution.select(&account, &channel, &role).unwrap();
        batches.insert(
            serde_json::to_value(bound.evidence()).unwrap()["batch"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
        let selected = original
            .selected(&input.execution, &account, &channel, &role)
            .unwrap()
            .bind_caretaker(bound)
            .unwrap();
        selected.start_caretaker().unwrap();
        assert!(selected.clone().start_caretaker().is_err());
        assert!(execution.select(&account, &channel, &role).is_err());
        assert_eq!(selected.preflight_plan().remaining().gold(), Some(120));
    }
    assert_eq!(batches.len(), 1);
    assert!(writes(&input).is_empty());
    input.close().await;
}

#[tokio::test]
async fn budget25_a_smaller_original_maintenance_limit_is_not_enlarged_by_the_reservation() {
    let profile = settings(120, false);
    let row = json!({"maintenance":true,"options":profile["dispatch"],
        "gold_budget":15,"diamond_refresh":true});
    let input = Box::pin(fixture::input_scenario_with_settings(
        Entry::Maintenance,
        Fault::None,
        ActionKind::FreeRefresh,
        ResourceFault::RefreshChain,
        Some(row),
        Some(profile),
    ))
    .await;
    let (_, _, execution, _) = reserve(&input, 90, &day());
    let selected = prepared(&input, &execution);
    assert_eq!(selected.preflight_plan().remaining().gold(), Some(15));
    let (input, run) =
        Box::pin(input.reserved_composed(Entry::Maintenance, Some(Box::new(selected)))).await;
    assert!(run.facts.completed(), "{}", json!(run.summary));
    assert_eq!(run.facts.confirmed_quantities().unwrap(), (0, 3, 0));
    assert_eq!(writes(&input), vec![23804; 3]);
    input.close().await;
}
