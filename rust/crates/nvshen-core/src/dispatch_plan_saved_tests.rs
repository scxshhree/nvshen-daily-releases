use super::*;

fn role() -> RoleBinding {
    RoleBinding::new("fixture", "gjx", 7, "ns_300").unwrap()
}

fn origin() -> Provenance {
    Provenance::new(
        "a".repeat(64),
        "b".repeat(64),
        BTreeMap::from([
            ("task_params.json".into(), Some("c".repeat(64))),
            ("unattended_settings.json".into(), Some("d".repeat(64))),
        ]),
        role(),
    )
    .unwrap()
}

fn saved(row: &Value, care: &Value, entry: Entry) -> Result<Plan> {
    match entry {
        Entry::Maintenance => Plan::capture_caretaker(Some(row), Some(row), care, origin()),
        _ => Plan::capture_imported(Some(row), Some(row), care, origin(), entry, None),
    }
}

fn role_profile(care: &Value) -> Value {
    let mut profile = care.clone();
    profile.as_object_mut().unwrap().remove("roles");
    profile
}

#[test]
fn ordinary_manual_row_and_caretaker_invocation_remain_separate() {
    let settings = crate::care::defaults();
    let row = json!({
        "max_orders":0,"only_diamond":false,"quality_min":5,
        "want_ids":[999999],"block_ids":[10205],"prefer":"power_desc",
        "claim_first":false,"refresh_max":0,"opaque":{"saved":[false,0,null]}
    });
    let manual = saved(&row, &settings, Entry::Manual).unwrap();
    let maintenance = saved(&row, &settings, Entry::Maintenance).unwrap();
    assert!(Plan::capture_imported(
        Some(&row), Some(&row), &settings, origin(), Entry::Maintenance, None,
    )
    .is_err());
    assert_eq!(manual.options().maximum, 0);
    assert_eq!(manual.options().refresh_maximum, 0);
    assert!(!manual.phases().assign);
    assert_eq!(maintenance.entry(), Entry::Maintenance);
    assert_eq!(maintenance.mode(), Mode::Maintenance);
    assert_eq!(maintenance.remaining().assignments(), 100);
    assert_eq!(maintenance.remaining().refreshes(), 16);
    assert_eq!(maintenance.remaining().gold(), None);
    assert!(maintenance.phases().claim);
    assert_eq!(maintenance.effective_minimum(), 2);
    assert!(maintenance.effective_only_diamond());
    assert_eq!(maintenance.effective_preference(), Preference::PowerAsc);
    assert_eq!(maintenance.original_row(), Some(&row));
    assert_eq!(manual.original_row(), Some(&row));
    assert_eq!(maintenance.evidence()["row"], row);
    assert!(row.get("maintenance").is_none() && row.get("options").is_none());
}

#[test]
fn role_false_and_explicit_zero_limits_never_merge_from_global() {
    let mut settings = crate::care::defaults();
    let mut selected = role_profile(&settings);
    selected["dispatch"]["enabled"] = json!(false);
    selected["dispatch"]["idle_enabled"] = json!(false);
    selected["dispatch"]["diamond_refresh"] = json!(false);
    selected["dispatch"]["unlimited"] = json!(false);
    for field in ["cycle_gold", "day_gold", "max_orders", "max_refresh", "idle_headroom"] {
        selected["dispatch"][field] = json!(0);
    }
    selected["spending"]["reserve"] = json!(0);
    selected["spending"]["categories"]["dispatch"] = json!(0);
    settings["roles"][role().identity()] = selected.clone();
    let row = json!({"max_orders":100,"stop_on_coin":false,"unlimited":true});
    let plan = saved(&row, &settings, Entry::Maintenance).unwrap();
    assert_eq!(plan.resolved_profile(), &selected);
    assert!(!plan.paid_refresh_allowed());
    assert_eq!(plan.remaining().assignments(), 0);
    assert_eq!(plan.remaining().refreshes(), 0);
    assert_eq!(plan.remaining().gold(), Some(0));
    assert_eq!(plan.care().idle_headroom, 0);
    assert_eq!(plan.spending().reserve, 0);
    assert_eq!(plan.spending().categories["dispatch"], 0);
    assert!(!plan.phases().assign && !plan.phases().maintenance_idle);
    assert_eq!(plan.original_row(), Some(&row));
}

#[test]
fn ordinary_manual_paid_looking_fields_cannot_override_caretaker() {
    let mut settings = crate::care::defaults();
    settings["dispatch"]["diamond_refresh"] = json!(false);
    settings["dispatch"]["unlimited"] = json!(false);
    settings["dispatch"]["cycle_gold"] = json!(30);
    settings["dispatch"]["day_gold"] = json!(60);
    let row = json!({
        "max_orders":100,"stop_on_coin":false,"unlimited":true,
        "diamond_refresh":true,"gold_budget":null,
        "options":crate::care::defaults()["dispatch"]
    });
    let plan = saved(&row, &settings, Entry::Maintenance).unwrap();
    assert!(!plan.paid_refresh_allowed());
    assert_eq!(plan.remaining().gold(), Some(30));
    assert_eq!(plan.original_row(), Some(&row));
    assert_eq!(plan.care(), saved(&json!({}), &settings, Entry::Maintenance).unwrap().care());
}

#[test]
fn limited_budget_uses_saved_cycle_and_day_without_truthy_fallback() {
    for (cycle, day, expected) in [(60, 30, 30), (0, 600, 0), (120, 0, 0)] {
        let mut settings = crate::care::defaults();
        settings["dispatch"]["unlimited"] = json!(false);
        settings["dispatch"]["cycle_gold"] = json!(cycle);
        settings["dispatch"]["day_gold"] = json!(day);
        let plan = saved(&json!({"max_orders":0}), &settings, Entry::Maintenance).unwrap();
        assert_eq!(plan.remaining().gold(), Some(expected));
    }
}

#[test]
fn legacy_explicit_maintenance_keeps_its_own_zero_and_narrower_permission() {
    let settings = crate::care::defaults();
    let row = json!({
        "maintenance":true,"options":settings["dispatch"],
        "gold_budget":0,"diamond_refresh":false,"opaque":[false,0]
    });
    let plan = saved(&row, &settings, Entry::Maintenance).unwrap();
    assert_eq!(plan.original_row(), Some(&row));
    assert_eq!(plan.remaining().gold(), Some(0));
    assert!(!plan.paid_refresh_allowed());
    assert!(saved(&row, &settings, Entry::Manual).is_err());
    let mut mismatch = row.clone();
    mismatch["options"]["max_orders"] = json!(0);
    assert!(saved(&mismatch, &settings, Entry::Maintenance).is_err());
}

#[test]
fn missing_original_row_stays_absent_while_actual_importer_default_is_planned() {
    let settings = crate::care::defaults();
    let protected = json!({
        "max_orders":3,"quality_min":0,"claim_only":false,"dry_run":false,
        "auto_refresh":false,"stop_on_coin":true,"unlimited":false
    });
    let plan = Plan::capture_imported(
        None, Some(&protected), &settings, origin(), Entry::Manual, None,
    )
    .unwrap();
    assert!(plan.original_row().is_none());
    assert_eq!(plan.options().minimum, 0);
    assert_eq!(plan.options().maximum, 3);
    assert_eq!(plan.evidence()["row"], Value::Null);
    let maintenance = Plan::capture_caretaker(
        None, Some(&protected), &settings, origin(),
    )
    .unwrap();
    assert!(maintenance.original_row().is_none());
    assert_eq!(maintenance.remaining().gold(), None);
    assert_eq!(maintenance.remaining().assignments(), 100);
}

#[test]
fn explicit_null_malformed_and_different_saved_rows_remain_invalid() {
    let settings = crate::care::defaults();
    for row in [
        Value::Null,
        json!(false),
        json!(0),
        json!({"max_orders":true}),
        json!({"auto_speedup":true}),
        json!({"maintenance":false}),
        json!({"claim_first":null}),
    ] {
        assert!(saved(&row, &settings, Entry::Maintenance).is_err(), "{row}");
    }
    assert!(Plan::capture_imported(
        Some(&json!({"max_orders":0})),
        Some(&json!({"max_orders":3})),
        &settings, origin(), Entry::Manual, None,
    )
    .is_err());
    assert!(Plan::capture_imported(
        Some(&json!({})), None, &settings, origin(), Entry::Manual, None,
    )
    .is_err());
}

#[test]
fn derived_invocation_does_not_drop_original_hidden_fields_from_plan_binding() {
    let settings = crate::care::defaults();
    let first = saved(&json!({"max_orders":0,"opaque":false}), &settings, Entry::Maintenance).unwrap();
    let other = saved(&json!({"max_orders":0,"opaque":0}), &settings, Entry::Maintenance).unwrap();
    assert_eq!(first.care(), other.care());
    assert_eq!(first.remaining().assignments(), other.remaining().assignments());
    assert!(!first.owns_remaining(&other.remaining()));
    assert_ne!(first, other);
    let absent = Plan::capture_imported(None, None, &settings, origin(), Entry::Manual, None).unwrap();
    let empty = saved(&json!({}), &settings, Entry::Manual).unwrap();
    assert!(!absent.owns_remaining(&empty.remaining()));
}

#[test]
fn source_mutation_after_construction_does_not_rewrite_plan_evidence() {
    let mut settings = crate::care::defaults();
    let mut row = json!({"max_orders":0,"opaque":{"kept":[false,0]}});
    let plan = saved(&row, &settings, Entry::Maintenance).unwrap();
    let before = plan.evidence();
    row["opaque"]["kept"] = json!([true,1]);
    settings["dispatch"]["max_orders"] = json!(0);
    assert_eq!(plan.evidence(), before);
    assert_eq!(plan.original_row().unwrap()["opaque"]["kept"], json!([false,0]));
    assert_eq!(plan.remaining().assignments(), 100);
}

#[test]
fn daily_and_maintenance_do_not_adopt_each_others_progress_or_ceiling() {
    let settings = crate::care::defaults();
    let row = json!({"max_orders":100,"refresh_max":0});
    let progress = json!({"finish":0,"progress":[{"value":2,"target":3}]});
    let daily = Plan::capture_imported(
        Some(&row), Some(&row), &settings, origin(), Entry::Daily, Some(&progress),
    )
    .unwrap();
    assert_eq!(daily.remaining().assignments(), 1);
    assert_eq!(daily.options().maximum, 100);
    assert!(Plan::capture_imported(
        Some(&row), Some(&row), &settings, origin(), Entry::Maintenance, Some(&progress),
    )
    .is_err());
    assert_eq!(saved(&row, &settings, Entry::Manual).unwrap().remaining().assignments(), 100);
    assert_eq!(saved(&row, &settings, Entry::Maintenance).unwrap().remaining().refreshes(), 16);
}

#[test]
fn selected_whole_profile_is_required_not_a_partial_gui_projection() {
    let mut settings = crate::care::defaults();
    settings["roles"][role().identity()] = json!({
        "schema":1,"dispatch":{"diamond_refresh":false,"max_orders":0}
    });
    assert!(saved(&json!({}), &settings, Entry::Maintenance).is_err());
}

#[test]
fn maintenance_idle_switch_remains_independent_of_dispatch_enabled() {
    let mut settings = crate::care::defaults();
    settings["dispatch"]["enabled"] = json!(false);
    settings["dispatch"]["idle_enabled"] = json!(true);
    settings["dispatch"]["diamond_refresh"] = json!(false);
    let plan = saved(&json!({"max_orders":100}), &settings, Entry::Maintenance).unwrap();
    assert_eq!(plan.remaining().assignments(), 0);
    assert_eq!(plan.remaining().refreshes(), 0);
    assert!(!plan.phases().assign && !plan.phases().claim);
    assert!(plan.phases().maintenance_idle);
    assert!(!plan.paid_refresh_allowed());
}
