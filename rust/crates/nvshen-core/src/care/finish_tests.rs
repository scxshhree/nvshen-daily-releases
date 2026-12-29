use super::*;
use crate::accounts::{Binding, Summary};

pub(in crate::care) fn fixture_plan(case: &Value) -> (Ledger, Plan, Ledger) {
    let mut before = case["ledger"].clone();
    let accounts: Vec<Summary> = case["plan"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, row)| Summary {
            id: format!("finish-fixture-{index}"),
            account: row["account"].as_str().unwrap().into(),
            channel: serde_json::from_value(row["channel"].clone()).unwrap(),
            note: String::new(),
            enabled: true,
            has_password: false,
            primary_role: Some(Binding {
                rid: row["primary_role"]["rid"].as_u64().unwrap() as u32,
                server_id: row["primary_role"]["srv_id"].as_str().unwrap().into(),
                name: row["primary_role"]["name"].as_str().unwrap().into(),
            }),
        })
        .collect();
    for account in &accounts {
        let selected = SelectedAccount::capture(account).unwrap();
        let row = before["roles"]
            .as_object_mut()
            .unwrap()
            .entry(selected.identity)
            .or_insert_with(|| json!({}));
        row.as_object_mut()
            .unwrap()
            .extend(case["beforePatch"].as_object().unwrap().clone());
    }
    let before = Ledger::from_value(before).unwrap();
    let at = case["plan"]["at"].as_f64().unwrap() as i64;
    let plan = before
        .plan(&accounts, &case["plan"]["settings"], at)
        .unwrap()
        .unwrap();
    let reserved = before.reserve(&plan).unwrap();
    assert_eq!(reserved.value(), &case["reserved"], "{}", case["name"]);
    (before, plan, reserved)
}

fn task(raw: &Value) -> Task {
    Task {
        ok: raw["ok"] == true,
        skipped: raw["skipped"] == true,
        retryable: raw["retryable"] == true,
    }
}
pub(in crate::care) fn fixture_completion(plan: &Plan, raw: &Value, at: i64) -> Completion {
    let reason = raw["detail"]
        .as_str()
        .filter(|v| !v.is_empty())
        .or_else(|| raw["state"].as_str().filter(|v| !v.is_empty()))
        .unwrap_or("未返回结果")
        .chars()
        .take(2000)
        .collect::<String>();
    let no_gameplay = raw["taskResults"] == json!({})
        && raw["daily"].is_null()
        && raw["state"]
            .as_str()
            .is_some_and(|text| text.starts_with("❌ 登录失败") || text.starts_with("❌ 进服失败"));
    let result = if no_gameplay {
        ResultKind::NotStarted
    } else {
        match &*plan.kind {
            "daily" => {
                let daily = &raw["daily"];
                let steps = daily["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| Step {
                        key: row["key"].as_str().map(str::to_owned),
                        ok: row["ok"].as_bool(),
                        retryable: row["retryable"] == true,
                        deferred: row["deferred"] == true,
                        finalization: row["phase"] == "daily_finalization",
                        detail: row["detail"].as_str().map(str::to_owned),
                    })
                    .collect();
                ResultKind::Daily(Daily {
                    steps,
                    control_retryable: daily["control"]["retryable"] == true,
                    errors: daily["errors"]
                        .as_array()
                        .is_some_and(|rows| !rows.is_empty()),
                    complete: daily["outcome"] == "complete",
                })
            }
            "maintenance" => {
                let operation = if raw["maintenance"].is_object() {
                    raw["maintenance"].clone()
                } else {
                    json!({})
                };
                let spent = match operation.get("gold") {
                    None => Spent::Known(0),
                    Some(value) => value.as_u64().map(Spent::Known).unwrap_or(Spent::Invalid),
                };
                ResultKind::Maintenance(Maintenance {
                    ok: operation["ok"] == true,
                    retryable: operation["retryable"] == true,
                    spent,
                    observed: Observation {
                        energy: operation["energy"].as_u64(),
                        capacity: operation["capacity"].as_u64(),
                        pending_energy: operation["pending_energy"].as_u64(),
                        next_order_at: operation["next_order_at"].as_i64(),
                        server_now: operation["server_now"].as_i64(),
                    },
                    evidence: operation,
                    read_check_required:false,
                })
            }
            "gem" => {
                let operation = &raw["gemcare"];
                let snapshot = operation.get("state").cloned().unwrap_or_else(|| json!({}));
                ResultKind::Gem(Gem {
                    ok: operation["ok"] == true,
                    retryable: operation["retryable"] == true,
                    occupied: snapshot["occupy_page_id"].as_u64().is_some_and(|v| v > 0),
                    end_time: snapshot["end_time"].as_i64().unwrap_or(0),
                    snapshot,
                })
            }
            kind => ResultKind::Task(task(&raw["taskResults"][kind])),
        }
    };
    Completion {
        binding: binding(plan).unwrap(),
        at,
        roles: plan
            .accounts
            .iter()
            .map(|account| {
                (
                    account.identity.clone(),
                    RoleReport {
                        reason: reason.clone(),
                        result: result.clone(),
                    },
                )
            })
            .collect(),
    }
}
pub(in crate::care) fn fixtures() -> Value {
    serde_json::from_str(include_str!("../../../../data/care-finish-fixtures.json")).unwrap()
}

#[test]
fn finish22_all_original_python_completion_transitions_match_without_releasing_receipts() {
    let fixtures = fixtures();
    assert_eq!(fixtures["caseCount"], 41);
    assert_eq!(fixtures["originalMethod"], "CareState.finish");
    assert_eq!(fixtures["commitIntercepted"], true);
    for case in fixtures["cases"].as_array().unwrap() {
        let (_, plan, reserved) = fixture_plan(case);
        let at = DateTime::parse_from_rfc3339(case["at"].as_str().unwrap())
            .unwrap()
            .timestamp();
        let report = fixture_completion(&plan, &case["result"], at);
        let after = report.apply(&reserved, &plan).unwrap();
        assert_eq!(after.value(), &case["expected"], "{}", case["name"]);
        assert_eq!(reserved.value(), &case["reserved"], "{}", case["name"]);
        assert!(report.apply(&after, &plan).is_err(), "{}", case["name"]);
    }
}

#[test]
fn finish22_foreign_role_plan_time_or_result_kind_cannot_complete_original_reservation() {
    let cases = fixtures();
    let case = &cases["cases"][0];
    let (_, plan, reserved) = fixture_plan(case);
    let original = fixture_completion(&plan, &case["result"], plan.at);
    for fault in ["binding", "role", "extra-role", "time", "mode"] {
        let mut report = original.clone();
        match fault {
            "binding" => report.binding = "foreign".into(),
            "role" => {
                let first = report.roles.pop_first().unwrap();
                report.roles.insert("foreign".into(), first.1);
            }
            "extra-role" => {
                report.roles.insert(
                    "foreign".into(),
                    report.roles.values().next().unwrap().clone(),
                );
            }
            "time" => report.at -= 1,
            _ => {
                report.roles.values_mut().next().unwrap().result = ResultKind::Task(Task::default())
            }
        }
        assert!(report.apply(&reserved, &plan).is_err(), "{fault}");
        assert_eq!(reserved.value(), &case["reserved"], "{fault}");
    }
}

#[test]
fn finish22_adaptive_delay_uses_exact_integer_thresholds_and_keeps_a_one_minute_floor() {
    let mut observed = Observation {
        server_now: Some(100),
        energy: Some(899),
        capacity: Some(1000),
        pending_energy: Some(0),
        next_order_at: Some(2000),
    };
    assert_eq!(schedule_delay(&observed, 1800), 1800);
    observed.energy = Some(900);
    assert_eq!(schedule_delay(&observed, 1800), 60);
    observed.energy = Some(1);
    observed.pending_energy = Some(899);
    assert_eq!(schedule_delay(&observed, 1800), 60);
    observed.pending_energy = None;
    observed.next_order_at = Some(110);
    assert_eq!(schedule_delay(&observed, 1800), 60);
    observed.next_order_at = Some(250);
    assert_eq!(schedule_delay(&observed, 1800), 150);
    observed.energy = Some(u64::MAX);
    observed.capacity = Some(u64::MAX);
    observed.pending_energy = Some(u64::MAX);
    assert_eq!(schedule_delay(&observed, 1800), 60);
}

#[test]
fn finish22_stopping_during_a_run_does_not_restart_scheduling_after_known_completion() {
    let cases = fixtures();
    let case = &cases["cases"][0];
    let (_, plan, reserved) = fixture_plan(case);
    let mut stopped = reserved.value().clone();
    stopped["enabled"] = json!(false);
    stopped["retainedUnknown"] = json!({"receipt":"untouched"});
    let stopped = Ledger::from_value(stopped).unwrap();
    let report = fixture_completion(&plan, &case["result"], plan.at);
    let finished = report.apply(&stopped, &plan).unwrap();
    assert_eq!(finished.value()["enabled"], false);
    assert_eq!(
        finished.value()["retainedUnknown"],
        stopped.value()["retainedUnknown"]
    );
}
