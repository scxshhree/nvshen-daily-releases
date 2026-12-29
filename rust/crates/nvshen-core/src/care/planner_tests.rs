use super::*;
#[path="planner_native202_tests.rs"]
mod native202;
#[path="planner_daily210_tests.rs"]
mod daily210;
use crate::{accounts::Binding, login::Channel};

fn account() -> Summary {
    Summary {
        id: "fixture-id".into(),
        account: "planner-fixture-1".into(),
        channel: Channel::Gjx,
        note: String::new(),
        enabled: true,
        has_password: false,
        primary_role: Some(Binding {
            rid: 1,
            server_id: "fixture_1".into(),
            name: "Fixture 1".into(),
        }),
    }
}
fn ledger() -> Ledger {
    Ledger::from_value(json!({"schema":1,"enabled":true,"roles":{}})).unwrap()
}
const NOW: i64 = 1794196800;

fn fixture_accounts(case: &Value) -> Result<Vec<Summary>> {
    case["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let role = &row["primary_role"];
            Ok(Summary {
                id: format!("fixture-{index}"),
                account: row["account"].as_str().ok_or_else(invalid)?.into(),
                channel: serde_json::from_value(row["channel"].clone()).map_err(|_| invalid())?,
                note: String::new(),
                enabled: row["enabled"] == true,
                has_password: false,
                primary_role: if !role.is_object() {
                    None
                } else {
                    Some(Binding {
                        rid: role["rid"]
                            .as_u64()
                            .and_then(|v| v.try_into().ok())
                            .ok_or_else(invalid)?,
                        server_id: role["srv_id"].as_str().ok_or_else(invalid)?.into(),
                        name: role["name"].as_str().ok_or_else(invalid)?.into(),
                    })
                },
            })
        })
        .collect()
}

#[test]
fn planner21_original_python_scheduling_cases_match_without_any_state_change() {
    check_original(
        include_str!("../../../../data/care-planner-fixtures.json"),
        49,
    );
}

fn check_original(raw: &str, minimum: usize) {
    let fixtures: Value = serde_json::from_str(raw).unwrap();
    assert_eq!(fixtures["originalMethod"], "CareState.plan");
    assert_eq!(fixtures["gameConnections"], 0);
    assert_eq!(fixtures["ledgerWrites"], 0);
    assert!(fixtures["cases"].as_array().unwrap().len() >= minimum);
    for case in fixtures["cases"].as_array().unwrap() {
        let original = case["state"].clone();
        let ledger = Ledger::from_value(original.clone()).unwrap();
        let accounts = fixture_accounts(case);
        let now = DateTime::parse_from_rfc3339(case["at"].as_str().unwrap())
            .unwrap()
            .timestamp();
        let result = accounts.and_then(|accounts| ledger.plan(&accounts, &case["settings"], now));
        if case["expected"].get("error").is_some() {
            assert!(
                result.is_err(),
                "{}: invalid original selection was accepted",
                case["name"]
            );
        } else {
            let actual = result.unwrap_or_else(|error| panic!("{}: {error}", case["name"]));
            let expected = &case["expected"]["plan"];
            if let Some(plan) = actual {
                let accounts = plan
                    .accounts
                    .iter()
                    .map(|selected| {
                        case["accounts"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|row| row["account"] == selected.account)
                            .unwrap()
                            .clone()
                    })
                    .collect::<Vec<_>>();
                let observed = json!({"kind":plan.kind,"accounts":accounts,"day":plan.day,
                    "at":plan.at as f64,"gold_budget":plan.gold_budget,"settings":plan.settings,
                    "daily_excluded":plan.daily_excluded,"daily_retry":plan.daily_retry});
                assert_eq!(observed, *expected, "{}", case["name"]);
            } else {
                assert!(expected.is_null(), "{}", case["name"]);
            }
        }
        assert_eq!(ledger.value(), &original, "{}", case["name"]);
    }
}

#[test]
fn planner21_seeded_twelve_role_mixed_priorities_and_budgets_match_original() {
    let raw = include_str!("../../../../data/care-planner-random-fixtures.json");
    let fixtures: Value = serde_json::from_str(raw).unwrap();
    assert_eq!(fixtures["randomSeed"], 2109);
    assert_eq!(
        fixtures["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| case["accounts"].as_array().unwrap().len())
            .max(),
        Some(12)
    );
    check_original(raw, 96);
}

#[test]
fn planner21_original_python_begin_reserves_exactly_the_selected_modules() {
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../../../data/care-reservation-fixtures.json"
    ))
    .unwrap();
    assert_eq!(fixtures["originalMethod"], "CareState.begin");
    assert_eq!(fixtures["commitIntercepted"], true);
    assert_eq!(fixtures["ledgerWrites"], 0);
    assert!(fixtures["cases"].as_array().unwrap().len() >= 30);
    for case in fixtures["cases"].as_array().unwrap() {
        let input = &case["input"];
        let original = Ledger::from_value(input["state"].clone()).unwrap();
        let accounts = fixture_accounts(input).unwrap();
        let now = DateTime::parse_from_rfc3339(input["at"].as_str().unwrap())
            .unwrap()
            .timestamp();
        let plan = original
            .plan(&accounts, &input["settings"], now)
            .unwrap()
            .unwrap();
        let reserved = original.reserve(&plan).unwrap();
        assert_eq!(original.value(), &case["before"], "{}", case["name"]);
        assert_eq!(reserved.value(), &case["after"], "{}", case["name"]);
        assert!(reserved.reserve(&plan).is_err(), "{}", case["name"]);
    }
}

#[test]
fn planner21_stale_or_disabled_plan_cannot_reserve_and_history_is_preserved() {
    let account = account();
    let selected = SelectedAccount::capture(&account).unwrap();
    let raw = json!({"schema":1,"enabled":true,"opaque":{"retain":[false,0]},
        "roles":{(&selected.identity):{"historical":{"receipt":"unknown"},"spent":9}}});
    let original = Ledger::from_value(raw.clone()).unwrap();
    let plan = original
        .plan(&[account], &care::defaults(), NOW)
        .unwrap()
        .unwrap();
    let reserved = original.reserve(&plan).unwrap();
    assert_eq!(reserved.value()["opaque"], raw["opaque"]);
    assert_eq!(
        reserved.value()["roles"][&selected.identity]["historical"],
        raw["roles"][&selected.identity]["historical"]
    );
    assert_eq!(original.value(), &raw);
    let mut changed = raw;
    changed["enabled"] = json!(false);
    assert!(Ledger::from_value(changed.clone())
        .unwrap()
        .reserve(&plan)
        .is_err());
    changed["enabled"] = json!(true);
    changed["roles"][&selected.identity]["spent"] = json!(10);
    assert!(Ledger::from_value(changed).unwrap().reserve(&plan).is_err());
}

#[test]
fn planner21_invalid_or_unknown_ledger_fields_are_not_empty_defaults() {
    let account = SelectedAccount::capture(&account()).unwrap();
    for row in [
        json!({"maintenance_state":"unknown"}),
        json!({"daily_state":null}),
        json!({"next_at":true}),
        json!({"gem_next_at":-1}),
        json!({"spent":100001}),
        json!({"spent":true}),
        json!({"daily_attempts":12}),
        json!({"daily_retry":["mail","mail"]}),
        json!({"daily_retry":["missing"]}),
        json!({"daily_blocked":{"mail":false}}),
        json!({"daily_blocked":{"missing":"unknown"}}),
        json!({"daily_owns_maintenance":1}),
        json!({"daily_maintenance_keys":["sign"]}),
        json!({"interstellar_day":null}),
        json!({"daily_finalization_blocked":"true"}),
    ] {
        assert!(
            Ledger::from_value(json!({"schema":1,"enabled":true,
            "roles":{(&account.identity):row}}))
            .is_err(),
            "{row}"
        );
    }
    for root in [
        json!(null),
        json!({}),
        json!({"schema":true,"enabled":false,"roles":{}}),
        json!({"schema":1,"enabled":null,"roles":{}}),
        json!({"schema":1,"enabled":false,"roles":{"bad":{}}}),
    ] {
        assert!(Ledger::from_value(root.clone()).is_err(), "{root}");
    }
}

#[test]
fn planner21_exact_roles_channels_time_and_modules_remain_separate() {
    let original = ledger();
    let mut settings = care::defaults();
    settings["daily"]["enabled"] = json!(false);
    settings["exploration"]["enabled"] = json!(false);
    settings["gem"]["enabled"] = json!(false);
    let first = account();
    let mut second = first.clone();
    second.id = "other".into();
    second.account = "other".into();
    second.channel = Channel::H365;
    assert!(
        original
            .plan(&[first.clone(), second.clone()], &settings, NOW)
            .is_err(),
        "one native role through different logins cannot run twice"
    );
    second.primary_role.as_mut().unwrap().rid = 2;
    assert_eq!(
        original
            .plan(&[first.clone(), second], &settings, NOW)
            .unwrap()
            .unwrap()
            .accounts
            .len(),
        2
    );
    for field in ["enabled", "idle_enabled"] {
        settings["dispatch"][field] = json!(false);
    }
    assert!(original
        .plan(&[first.clone()], &settings, NOW)
        .unwrap()
        .is_none());
    for field in ["enabled", "idle_enabled"] {
        let mut next = settings.clone();
        next["dispatch"][field] = json!(true);
        let plan = original
            .plan(&[first.clone()], &next, NOW)
            .unwrap()
            .unwrap();
        assert_eq!(plan.kind, "maintenance");
        assert_eq!(plan.settings, next);
        assert_eq!(plan.evidence()["grantsExecution"], false);
    }
    assert!(original.plan(&[first.clone()], &settings, -1).is_err());
    assert!(original.plan(&[first], &settings, i64::MAX).is_err());
}

#[test]
fn planner21_disabled_scheduling_never_validates_or_activates_a_bad_roster() {
    let disabled = Ledger::from_value(json!({"schema":1,"enabled":false,"roles":{}})).unwrap();
    let mut bad = account();
    bad.primary_role = None;
    assert!(disabled
        .plan(&[bad], &Value::Null, i64::MAX)
        .unwrap()
        .is_none());
}

#[test]
fn planner21_timezone_is_server_eight_hours_not_machine_timezone() {
    let original = ledger();
    let mut settings = care::defaults();
    settings["gem"]["enabled"] = json!(false);
    settings["exploration"]["enabled"] = json!(false);
    for (utc, kind, day) in [
        ("2026-11-08T16:05:00Z", "maintenance", "2026-11-09"),
        ("2026-11-08T16:10:59Z", "daily", "2026-11-09"),
        ("2026-11-09T15:59:59Z", "daily", "2026-11-09"),
        ("2026-11-09T16:00:00Z", "maintenance", "2026-11-10"),
    ] {
        let now = DateTime::parse_from_rfc3339(utc).unwrap().timestamp();
        let plan = original
            .plan(&[account()], &settings, now)
            .unwrap()
            .unwrap();
        assert_eq!(plan.kind, kind, "{utc}");
        assert_eq!(plan.day, day, "{utc}");
    }
}
