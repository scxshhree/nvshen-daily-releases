use super::*;
use crate::{accounts::Binding, care::runtime_store::Snapshot, login::Channel};

const NOW: i64 = 1794196800;

fn account(index: u32) -> Summary {
    Summary {
        id: format!("care32-id-{index}"),
        account: format!("care32-account-{index}"),
        channel: Channel::Gjx,
        note: String::new(),
        enabled: true,
        has_password: false,
        primary_role: Some(Binding {
            rid: index,
            server_id: "care32_300".into(),
            name: format!("Care32 {index}"),
        }),
    }
}

fn identity(account: &Summary) -> String {
    SelectedAccount::capture(account).unwrap().identity
}

fn settings() -> Value {
    let mut settings = care::defaults();
    for kind in ["daily", "gem", "goldtouch", "exploration"] {
        settings[kind]["enabled"] = json!(false);
    }
    settings
}

fn profile(settings: &Value) -> Value {
    let mut profile = settings.clone();
    profile.as_object_mut().unwrap().remove("roles");
    profile
}

fn snapshot(enabled: bool, roles: Value) -> Snapshot {
    Snapshot {
        revision: Some("care32-runtime-revision".into()),
        ledger: Ledger::from_value(json!({
            "schema": 1,
            "enabled": enabled,
            "roles": roles,
        }))
        .unwrap(),
        pending_id: None,
    }
}

#[test]
fn care32_timer_disabled_or_pending_never_validates_or_activates_sources() {
    let mut invalid = account(1);
    invalid.primary_role = None;
    let disabled = snapshot(false, json!({}));
    assert!(!disabled.is_enabled());
    assert!(!disabled.has_pending());
    assert_eq!(
        disabled
            .maintenance_wake(std::slice::from_ref(&invalid), &Value::Null)
            .unwrap(),
        None
    );
    let mut pending = snapshot(true, json!({}));
    pending.pending_id = Some("original-pending".into());
    assert!(pending.is_enabled());
    assert!(pending.has_pending());
    assert_eq!(
        pending.maintenance_wake(&[invalid], &Value::Null).unwrap(),
        None
    );
    assert_eq!(pending.pending_id.as_deref(), Some("original-pending"));
    assert_eq!(pending.ledger.value()["roles"], json!({}));
}

#[test]
fn care32_timer_no_selected_or_enabled_maintenance_has_no_wakeup() {
    let snapshot = snapshot(true, json!({}));
    assert_eq!(snapshot.maintenance_wake(&[], &settings()).unwrap(), None);
    let mut disabled = account(1);
    disabled.enabled = false;
    disabled.primary_role = None;
    assert_eq!(
        snapshot
            .maintenance_wake(std::slice::from_ref(&disabled), &settings())
            .unwrap(),
        None
    );
    assert!(validate_maintenance_only_profiles(&[disabled], &settings()).is_ok());
    let mut settings = settings();
    settings["dispatch"]["enabled"] = json!(false);
    settings["dispatch"]["idle_enabled"] = json!(false);
    assert_eq!(
        snapshot.maintenance_wake(&[account(1)], &settings).unwrap(),
        None
    );
}

#[test]
fn care32_timer_wakeup_matches_first_integer_native_due_and_is_read_only() {
    let accounts = vec![account(1), account(2), account(3)];
    let roles = json!({
        (identity(&accounts[0])): {"next_at": NOW as f64 + 1.25},
        (identity(&accounts[1])): {"next_at": NOW + 7},
        (identity(&accounts[2])): {"next_at": NOW as f64 + 2.75},
    });
    let snapshot = snapshot(true, roles);
    let original = snapshot.ledger.value().clone();
    let settings = settings();
    let original_settings = settings.clone();
    assert_eq!(
        snapshot.maintenance_wake(&accounts, &settings).unwrap(),
        Some(NOW + 2)
    );
    assert!(snapshot
        .plan(&accounts, &settings, NOW + 1)
        .unwrap()
        .is_none());
    let plan = snapshot
        .plan(&accounts, &settings, NOW + 2)
        .unwrap()
        .unwrap();
    assert_eq!(plan.kind(), "maintenance");
    assert_eq!(plan.account_ids(), vec![accounts[0].id.clone()]);
    assert_eq!(snapshot.ledger.value(), &original);
    assert_eq!(settings, original_settings);
    assert_eq!(
        snapshot.revision.as_deref(),
        Some("care32-runtime-revision")
    );
    assert!(!snapshot.has_pending());
}

#[test]
fn care32_timer_missing_due_is_immediate_and_blocked_or_reserved_stays_protected() {
    let accounts = vec![account(1), account(2), account(3)];
    let mut snapshot = snapshot(
        true,
        json!({
            (identity(&accounts[0])): {"next_at": NOW - 10, "maintenance_state": "blocked"},
            (identity(&accounts[1])): {"next_at": NOW - 20, "maintenance_state": "reserved"},
            (identity(&accounts[2])): {"maintenance_state": "done", "historical": "retain"},
        }),
    );
    let original = snapshot.ledger.value().clone();
    assert_eq!(
        snapshot.maintenance_wake(&accounts, &settings()).unwrap(),
        Some(0)
    );
    assert_eq!(snapshot.ledger.value(), &original);
    snapshot.ledger = Ledger::from_value(json!({
        "schema": 1, "enabled": true,
        "roles": {
            (identity(&accounts[0])): {"next_at": 0, "maintenance_state": "blocked"},
            (identity(&accounts[1])): {"next_at": 0, "maintenance_state": "reserved"},
            (identity(&accounts[2])): {"next_at": NOW + 30},
        }
    }))
    .unwrap();
    assert_eq!(
        snapshot
            .maintenance_wake(&accounts[..2], &settings())
            .unwrap(),
        None
    );
    assert_eq!(
        snapshot.maintenance_wake(&accounts, &settings()).unwrap(),
        Some(NOW + 30)
    );
}

#[test]
fn care32_timer_selected_unbound_or_invalid_identity_is_rejected_before_planning() {
    let snapshot = snapshot(true, json!({}));
    let mut cases = Vec::new();
    let original = account(1);
    let mut missing = original.clone();
    missing.primary_role = None;
    cases.push(missing);
    let mut invalid_rid = original.clone();
    invalid_rid.primary_role.as_mut().unwrap().rid = 0;
    cases.push(invalid_rid);
    let mut invalid_server = original.clone();
    invalid_server.primary_role.as_mut().unwrap().server_id = "not a server".into();
    cases.push(invalid_server);
    let mut invalid_name = original.clone();
    invalid_name.primary_role.as_mut().unwrap().name = "Care\n32".into();
    cases.push(invalid_name);
    let mut invalid_id = original.clone();
    invalid_id.id.clear();
    cases.push(invalid_id);
    let mut invalid_account = original;
    invalid_account.account = " care32".into();
    cases.push(invalid_account);
    for account in cases {
        assert!(snapshot
            .maintenance_wake(std::slice::from_ref(&account), &settings())
            .is_err());
        assert!(validate_maintenance_only_profiles(&[account], &settings()).is_err());
    }
}

#[test]
fn care32_timer_every_duplicate_selection_dimension_matches_original_planner() {
    let snapshot = snapshot(true, json!({}));
    let first = account(1);
    let mut same_id = account(2);
    same_id.id = first.id.clone();
    let mut same_username = account(2);
    same_username.account = first.account.clone();
    same_username.channel = Channel::H365;
    let mut same_native_role = account(2);
    same_native_role.primary_role = first.primary_role.clone();
    same_native_role.channel = Channel::H365;
    for second in [first.clone(), same_id, same_username, same_native_role] {
        let accounts = [first.clone(), second];
        assert!(snapshot.maintenance_wake(&accounts, &settings()).is_err());
        assert!(validate_maintenance_only_profiles(&accounts, &settings()).is_err());
        assert!(snapshot.plan(&accounts, &settings(), NOW).is_err());
    }
    let mut oversized = vec![account(1); 1001];
    oversized.iter_mut().for_each(|row| row.enabled = false);
    assert!(snapshot.maintenance_wake(&oversized, &settings()).is_err());
    assert!(validate_maintenance_only_profiles(&oversized, &settings()).is_err());
}

#[test]
fn care32_timer_wakeup_resolves_each_role_profile_and_retains_disabled_sources() {
    let accounts = vec![account(1), account(2), account(3)];
    let snapshot = snapshot(
        true,
        json!({
            (identity(&accounts[0])): {"next_at": NOW + 5},
            (identity(&accounts[1])): {"next_at": NOW + 15},
            (identity(&accounts[2])): {"next_at": NOW + 25},
        }),
    );
    let mut settings = settings();
    settings["dispatch"]["enabled"] = json!(false);
    let mut idle = profile(&settings);
    idle["dispatch"]["idle_enabled"] = json!(true);
    settings["roles"][identity(&accounts[1])] = idle;
    let original = settings.clone();
    assert_eq!(
        snapshot.maintenance_wake(&accounts, &settings).unwrap(),
        Some(NOW + 15)
    );
    assert!(validate_maintenance_only_profiles(&accounts, &settings).is_ok());
    let plan = snapshot
        .plan(&accounts, &settings, NOW + 20)
        .unwrap()
        .unwrap();
    assert_eq!(plan.account_ids(), vec![accounts[1].id.clone()]);
    assert_eq!(settings, original);
}

#[test]
fn care32_timer_complete_profile_admission_rejects_unsupported_even_when_not_due() {
    let accounts = vec![account(1), account(2)];
    let snapshot = snapshot(
        true,
        json!({
            (identity(&accounts[0])): {
                "next_at": NOW + 100, "daily_next_at": NOW + 1000,
                "gem_next_at": NOW + 1000, "goldtouch_next_at": NOW + 1000,
                "interstellar_next_at": NOW + 1000, "labyrinth_next_at": NOW + 1000,
            },
            (identity(&accounts[1])): {
                "next_at": NOW + 200, "daily_next_at": NOW + 1000,
                "gem_next_at": NOW + 1000, "goldtouch_next_at": NOW + 1000,
                "interstellar_next_at": NOW + 1000, "labyrinth_next_at": NOW + 1000,
            },
        }),
    );
    for kind in ["daily", "gem", "goldtouch", "interstellar", "labyrinth"] {
        let mut settings = settings();
        let mut unsupported = profile(&settings);
        if ["interstellar", "labyrinth"].contains(&kind) {
            unsupported["exploration"]["enabled"] = json!(true);
            unsupported["exploration"]["interstellar"] = json!(kind == "interstellar");
            unsupported["exploration"]["labyrinth"] = json!(kind == "labyrinth");
        } else {
            unsupported[kind]["enabled"] = json!(true);
        }
        settings["roles"][identity(&accounts[1])] = unsupported;
        let original = settings.clone();
        assert!(
            validate_maintenance_only_profiles(&accounts, &settings).is_err(),
            "{kind}"
        );
        assert!(
            snapshot.plan(&accounts, &settings, NOW).unwrap().is_none(),
            "the unsupported module need not be due to reject admission"
        );
        assert_eq!(settings, original);
    }
}

#[test]
fn care32_timer_maintenance_admission_uses_only_selected_effective_profiles() {
    let first = account(1);
    let second = account(2);
    let mut settings = care::defaults();
    settings["roles"][identity(&first)] = profile(&self::settings());
    assert!(validate_maintenance_only_profiles(std::slice::from_ref(&first), &settings).is_ok());
    assert!(
        validate_maintenance_only_profiles(&[first.clone(), second.clone()], &settings).is_err()
    );
    let mut disabled = second.clone();
    disabled.enabled = false;
    assert!(validate_maintenance_only_profiles(&[first.clone(), disabled], &settings).is_ok());

    let mut unused = profile(&self::settings());
    unused["goldtouch"]["enabled"] = json!(true);
    settings["roles"][identity(&second)] = unused;
    assert!(validate_maintenance_only_profiles(std::slice::from_ref(&first), &settings).is_ok());
    let mut idle_exploration = profile(&self::settings());
    idle_exploration["exploration"]["enabled"] = json!(true);
    idle_exploration["exploration"]["interstellar"] = json!(false);
    idle_exploration["exploration"]["labyrinth"] = json!(false);
    settings["roles"][identity(&first)] = idle_exploration;
    assert!(validate_maintenance_only_profiles(&[first], &settings).is_ok());
}

#[test]
fn care32_timer_plan_typed_accessors_keep_original_order_and_saved_concurrency() {
    let accounts = (1..=12).map(account).collect::<Vec<_>>();
    let snapshot = snapshot(true, json!({}));
    for concurrency in 1..=12 {
        let mut settings = settings();
        settings["concurrency"] = json!(concurrency);
        let plan = snapshot.plan(&accounts, &settings, NOW).unwrap().unwrap();
        let expected = accounts
            .iter()
            .map(|account| account.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(plan.kind(), "maintenance");
        assert_eq!(plan.account_ids(), expected);
        assert_eq!(plan.concurrency().unwrap(), concurrency);
        assert_eq!(plan.evidence()["grantsExecution"], false);
    }
    for invalid in [json!(0), json!(13), json!(1.5), json!(true), Value::Null] {
        let mut settings = settings();
        settings["concurrency"] = invalid;
        assert!(snapshot.maintenance_wake(&accounts, &settings).is_err());
        assert!(validate_maintenance_only_profiles(&accounts, &settings).is_err());
        assert!(snapshot.plan(&accounts, &settings, NOW).is_err());
    }
}

#[test]
fn care32_timer_group_order_profiles_and_remaining_budgets_are_not_merged() {
    let accounts = vec![account(1), account(2), account(3), account(4)];
    let day = Moment::from_server(NOW).unwrap().day;
    let snapshot = snapshot(
        true,
        json!({
            (identity(&accounts[0])): {"next_at": NOW - 2, "spend_day": day, "spent": 100},
            (identity(&accounts[1])): {"next_at": NOW - 5, "spend_day": day, "spent": 250},
            (identity(&accounts[2])): {"next_at": NOW - 3, "spend_day": day, "spent": 100},
            (identity(&accounts[3])): {"next_at": NOW - 4, "spend_day": day, "spent": 100},
        }),
    );
    let mut settings = settings();
    settings["dispatch"]["unlimited"] = json!(false);
    settings["dispatch"]["cycle_gold"] = json!(120);
    settings["dispatch"]["day_gold"] = json!(300);
    let finite = profile(&settings);
    for account in &accounts {
        settings["roles"][identity(account)] = finite.clone();
    }
    settings["roles"][identity(&accounts[3])]["concurrency"] = json!(3);
    assert!(validate_maintenance_only_profiles(&accounts, &settings).is_ok());
    assert_eq!(
        snapshot.maintenance_wake(&accounts, &settings).unwrap(),
        Some(NOW - 5)
    );
    let first = snapshot.plan(&accounts, &settings, NOW).unwrap().unwrap();
    assert_eq!(first.account_ids(), vec![accounts[1].id.clone()]);
    assert_eq!(first.gold_budget, Some(50));
    assert_eq!(first.concurrency().unwrap(), 12);
    let rest = vec![
        accounts[0].clone(),
        accounts[2].clone(),
        accounts[3].clone(),
    ];
    let second = snapshot.plan(&rest, &settings, NOW).unwrap().unwrap();
    assert_eq!(second.account_ids(), vec![accounts[3].id.clone()]);
    assert_eq!(second.gold_budget, Some(120));
    assert_eq!(second.concurrency().unwrap(), 3);
    let third = snapshot.plan(&rest[..2], &settings, NOW).unwrap().unwrap();
    assert_eq!(
        third.account_ids(),
        vec![accounts[2].id.clone(), accounts[0].id.clone()]
    );
    assert_eq!(third.gold_budget, Some(120));
}

#[test]
fn care32_timer_unlimited_and_zero_budget_profiles_retain_original_finance_policy() {
    let accounts = vec![account(1), account(2)];
    let snapshot = snapshot(true, json!({}));
    let mut settings = settings();
    let mut zero = profile(&settings);
    zero["dispatch"]["unlimited"] = json!(false);
    zero["dispatch"]["cycle_gold"] = json!(0);
    zero["dispatch"]["day_gold"] = json!(0);
    zero["spending"]["reserve"] = json!(4321);
    settings["roles"][identity(&accounts[1])] = zero;
    assert!(validate_maintenance_only_profiles(&accounts, &settings).is_ok());
    let unlimited = snapshot.plan(&accounts, &settings, NOW).unwrap().unwrap();
    assert_eq!(unlimited.account_ids(), vec![accounts[0].id.clone()]);
    assert_eq!(unlimited.gold_budget, None);
    assert_eq!(unlimited.settings["spending"], settings["spending"]);
    let zero = snapshot
        .plan(&accounts[1..], &settings, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(zero.account_ids(), vec![accounts[1].id.clone()]);
    assert_eq!(zero.gold_budget, Some(0));
    assert_eq!(zero.settings["spending"]["reserve"], 4321);
}

#[test]
fn care32_timer_unrepresentable_wakeup_is_not_saturated_to_an_earlier_second() {
    let selected = account(1);
    let snapshot = snapshot(
        true,
        json!({(identity(&selected)): {"next_at": i64::MAX as f64}}),
    );
    assert!(snapshot.maintenance_wake(&[selected], &settings()).is_err());
}
