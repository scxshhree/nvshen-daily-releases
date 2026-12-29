//! Private scheduling conclusions. These never settle gameplay receipts or authorize sends.
use super::*;
#[path="finish_exploration.rs"]
mod exploration;
#[path="finish_daily190.rs"]
mod daily190;
#[path="finish_daily_v8.rs"]
mod complete_v8;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::care) struct Completion {
    binding: String,
    at: i64,
    roles: BTreeMap<String, RoleReport>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RoleReport {
    reason: String,
    result: ResultKind,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum ResultKind {
    NotStarted,
    Daily(Daily),
    Maintenance(Maintenance),
    Gem(Gem),
    Task(Task),
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Task {
    ok: bool,
    skipped: bool,
    retryable: bool,
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    key: Option<String>,
    ok: Option<bool>,
    retryable: bool,
    deferred: bool,
    finalization: bool,
    detail: Option<String>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Daily {
    steps: Vec<Step>,
    control_retryable: bool,
    errors: bool,
    complete: bool,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", content = "amount", rename_all = "snake_case")]
enum Spent {
    Known(u64),
    Invalid,
}
#[derive(Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Observation {
    energy: Option<u64>,
    capacity: Option<u64>,
    pending_energy: Option<u64>,
    next_order_at: Option<i64>,
    server_now: Option<i64>,
}
impl Observation {
    pub(in crate::care) fn checked_monitor(
        energy: u32,
        capacity: u32,
        pending: u32,
        next: Option<i64>,
        now: i64,
    ) -> Result<Self> {
        Moment::from_server(now)?;
        if capacity == 0 || energy > capacity || next.is_some_and(|at| at <= now) {
            return Err(invalid());
        }
        Ok(Self {
            energy: Some(u64::from(energy)),
            capacity: Some(u64::from(capacity)),
            pending_energy: Some(u64::from(pending)),
            next_order_at: next,
            server_now: Some(now),
        })
    }
    pub(in crate::care) fn apply_read_check(&self, row: &mut Value, profile: &Value) -> Result<()> {
        let now = self.server_now.ok_or_else(invalid)?;
        Moment::from_server(now)?;
        let (energy, capacity, pending) = (
            self.energy.ok_or_else(invalid)?,
            self.capacity.ok_or_else(invalid)?,
            self.pending_energy.ok_or_else(invalid)?,
        );
        if capacity == 0 || energy > capacity {
            return Err(invalid());
        }
        let interval = profile["dispatch"]["interval_min"]
            .as_u64()
            .ok_or_else(invalid)?
            * 60;
        let maximum = profile["monitor"]["max_interval_min"]
            .as_u64()
            .ok_or_else(invalid)?
            * 60;
        row["maintenance_state"] = json!("done");
        row.as_object_mut()
            .ok_or_else(invalid)?
            .remove("maintenance_read_check_required");
        row["maintenance_observed_at"] = json!(now as f64);
        row["maintenance_success_at"] = json!(now as f64);
        row["maintenance_reason"] = json!("已确认操作的末态已只读核实");
        row["next_at"] = after(
            now,
            if profile["monitor"]["adaptive"] == true {
                schedule_delay(self, maximum)
            } else {
                interval
            },
        )?;
        row["energy"] = json!(energy);
        row["maintenance_snapshot"] = json!({"energy":energy,"capacity":capacity,
            "pending_energy":pending,"next_order_at":self.next_order_at});
        Ok(())
    }
    pub(crate) fn recorded_at(&self) -> Option<i64> {
        self.server_now
    }
    pub(crate) fn from_monitor(
        snapshot: &crate::transport::dispatch_actor_read::MonitorSnapshot,
        session: &crate::transport::Session,
    ) -> Result<Self> {
        let (energy, capacity, pending, next, now) = snapshot.caretaker_facts(session)?;
        Ok(Self {
            energy: Some(u64::from(energy)),
            capacity: Some(u64::from(capacity)),
            pending_energy: Some(pending),
            next_order_at: next,
            server_now: Some(now),
        })
    }
    pub(crate) fn next_check_delay(&self, maximum: u64) -> Result<u64> {
        if !(60..=86_400).contains(&maximum) {
            return Err(invalid());
        }
        Ok(schedule_delay(self, maximum))
    }
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Maintenance {
    ok: bool,
    retryable: bool,
    spent: Spent,
    observed: Observation,
    evidence: Value,
    #[serde(default, skip_serializing_if = "is_false")]
    read_check_required: bool,
}
fn is_false(value: &bool) -> bool {
    !value
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Gem {
    ok: bool,
    retryable: bool,
    occupied: bool,
    end_time: i64,
    snapshot: Value,
}

fn binding(plan: &Plan) -> Result<String> {
    digest(&json!({"plan":plan.evidence(),"ledger":plan.ledger_digest,
        "witness":plan.witness()?}))
}
fn after(now: i64, seconds: u64) -> Result<Value> {
    let seconds = i64::try_from(seconds).map_err(|_| invalid())?;
    Ok(json!(now.checked_add(seconds).ok_or_else(invalid)? as f64))
}
fn tomorrow(plan: &Plan, section: &str, now: i64) -> Result<Value> {
    let moment = DateTime::from_timestamp(now, 0)
        .ok_or_else(invalid)?
        .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap());
    let time = plan.settings[section]["time"]
        .as_str()
        .ok_or_else(invalid)?
        .as_bytes();
    let hour = u32::from((time[0] - b'0') * 10 + time[1] - b'0');
    let minute = u32::from((time[3] - b'0') * 10 + time[4] - b'0');
    let date = moment.date_naive().succ_opt().ok_or_else(invalid)?;
    let next = date
        .and_hms_opt(hour, minute, 0)
        .ok_or_else(invalid)?
        .and_local_timezone(*moment.offset())
        .single()
        .ok_or_else(invalid)?;
    Ok(json!(next.timestamp() as f64))
}
fn interval(plan: &Plan, section: &str, field: &str) -> u64 {
    plan.settings[section][field]
        .as_u64()
        .expect("validated caretaker settings")
        * 60
}
fn schedule_delay(observed: &Observation, maximum: u64) -> u64 {
    let mut delay = maximum;
    if let (Some(now), Some(finish)) = (observed.server_now, observed.next_order_at) {
        if let Some(remaining) = finish.checked_sub(now).filter(|v| *v > 0) {
            delay = delay.min((remaining as u64).max(60));
        }
    }
    if let (Some(energy), Some(capacity)) = (observed.energy, observed.capacity) {
        let pending = observed.pending_energy.unwrap_or(0);
        if capacity > 0
            && (u128::from(energy) + u128::from(pending)) * 10 >= u128::from(capacity) * 9
        {
            delay = delay.min(60);
        }
    }
    delay.max(60)
}

impl Completion {
    pub(in crate::care) fn history_role(&self, plan: &Plan, identity: &str) -> Result<(i64, &'static str, &str)> {
        let role = self.roles.get(identity).ok_or_else(invalid)?;
        let state = match &role.result {
            ResultKind::NotStarted => "notStarted",
            ResultKind::Daily(value) if value.complete => "confirmed",
            ResultKind::Maintenance(value) if value.ok && matches!(value.spent,
                Spent::Known(amount) if plan.gold_budget.is_none_or(|limit| amount <= limit)) => "confirmed",
            ResultKind::Gem(value) if value.ok => "confirmed",
            ResultKind::Task(value) if value.ok && (!value.skipped || plan.kind == "goldtouch") => "confirmed",
            _ => "incomplete",
        };
        Ok((self.at, state, &role.reason))
    }

    pub(in crate::care) fn read_check_identities(&self) -> Result<Vec<String>> {
        let mut identities = Vec::new();
        for (identity, role) in &self.roles {
            if let ResultKind::Maintenance(result) = &role.result {
                if result.read_check_required {
                    if result.ok || result.retryable || !matches!(result.spent, Spent::Known(_)) {
                        return Err(invalid());
                    }
                    identities.push(identity.clone());
                }
            }
        }
        Ok(identities)
    }
    pub(in crate::care) fn from_native_maintenance<'a>(
        plan: &Plan,
        reports: impl Iterator<Item = &'a crate::care::runtime_store::execution::results::ReportData>,
    ) -> Result<Self> {
        use crate::care::runtime_store::execution::results::Disposition;
        let mut at = plan.captured_at();
        let mut roles = BTreeMap::new();
        for report in reports {
            at = at.max(report.at);
            let (reason, result) = match report.disposition {
                Disposition::NotStarted => ("未开始业务任务", ResultKind::NotStarted),
                disposition => {
                    let complete = matches!(disposition, Disposition::Confirmed);
                    let read = matches!(disposition, Disposition::ReadCheckRequired);
                    (
                        if complete {
                            "维护结果已确认"
                        } else if read {
                            "已确认操作保留，末态需只读核查"
                        } else {
                            "维护结果未完整确认，自动写入阻断"
                        },
                        ResultKind::Maintenance(Maintenance {
                            ok: complete,
                            retryable: false,
                            spent: Spent::Known(report.spent),
                            observed: report.observed.clone(),
                            evidence: report.evidence.clone(),
                            read_check_required: read,
                        }),
                    )
                }
            };
            if roles
                .insert(
                    report.identity.clone(),
                    RoleReport {
                        reason: reason.into(),
                        result,
                    },
                )
                .is_some()
            {
                return Err(invalid());
            }
        }
        let completion = Self {
            binding: binding(plan)?,
            at,
            roles,
        };
        if completion.roles.keys().cloned().collect::<BTreeSet<_>>()
            != plan.maintenance_identities()?.into_iter().collect()
        {
            return Err(invalid());
        }
        Ok(completion)
    }
    pub(in crate::care) fn apply(&self, reserved: &Ledger, plan: &Plan) -> Result<Ledger> {
        if self.binding != binding(plan)?
            || self.at < plan.at
            || self.roles.len() != plan.accounts.len()
        {
            return Err("托管结算不属于原预约批次".into());
        }
        Moment::from_server(self.at)?;
        let mut next = reserved.value.clone();
        for account in &plan.accounts {
            let report = self.roles.get(&account.identity).ok_or_else(invalid)?;
            if report.reason.chars().count() > 2000 {
                return Err(invalid());
            }
            let row = next["roles"]
                .get_mut(&account.identity)
                .ok_or_else(invalid)?;
            if text(row, &format!("{}_state", plan.kind)) != "reserved" {
                return Err(invalid());
            }
            row[format!("{}_last_at", plan.kind)] = json!(self.at as f64);
            row[format!("{}_observed_at", plan.kind)] = json!(self.at as f64);
            row[format!("{}_reason", plan.kind)] = json!(report.reason);
            if matches!(report.result, ResultKind::NotStarted) {
                self.not_started(row, plan)?;
                continue;
            }
            match (&*plan.kind, &report.result) {
                ("daily", ResultKind::Daily(result)) => self.daily(row, plan, account, result)?,
                ("maintenance", ResultKind::Maintenance(result)) => {
                    self.maintenance(row, plan, result)?
                }
                ("gem", ResultKind::Gem(result)) => self.gem(row, plan, result)?,
                ("goldtouch" | "interstellar" | "labyrinth", ResultKind::Task(result)) => {
                    self.task(row, plan, result)?
                }
                _ => return Err(invalid()),
            }
        }
        Ledger::from_value(next)
    }

    fn not_started(&self, row: &mut Value, plan: &Plan) -> Result<()> {
        let section = match &*plan.kind {
            "interstellar" | "labyrinth" => "exploration",
            "maintenance" | "daily" => "dispatch",
            kind => kind,
        };
        let next = after(self.at, interval(plan, section, "interval_min"))?;
        if plan.kind == "daily" {
            row["daily_state"] = json!("");
            row["daily_day"] = json!("");
            row["daily_next_at"] = next.clone();
            if row
                .as_object_mut()
                .unwrap()
                .remove("daily_owns_maintenance")
                == Some(json!(true))
            {
                row["maintenance_state"] = json!("done");
                row["next_at"] = next;
            }
        } else {
            row[format!("{}_state", plan.kind)] = json!("done");
            row[due_field(&plan.kind)] = next;
        }
        Ok(())
    }
    fn task(&self, row: &mut Value, plan: &Plan, result: &Task) -> Result<()> {
        let is_gold = plan.kind == "goldtouch";
        let safe = result.ok && (is_gold || !result.skipped);
        let done = safe || !is_gold && result.retryable;
        row[format!("{}_state", plan.kind)] = json!(if done { "done" } else { "blocked" });
        let section = if is_gold { "goldtouch" } else { "exploration" };
        row[due_field(&plan.kind)] = after(self.at, interval(plan, section, "interval_min"))?;
        if safe {
            row[format!("{}_success_at", plan.kind)] = json!(self.at as f64);
            if !is_gold {
                row[format!("{}_day", plan.kind)] = json!(plan.day);
                row[due_field(&plan.kind)] = tomorrow(plan, "exploration", self.at)?;
            }
        }
        Ok(())
    }
    fn gem(&self, row: &mut Value, plan: &Plan, result: &Gem) -> Result<()> {
        row["gem_snapshot"] = result.snapshot.clone();
        row["gem_state"] = json!(if result.ok || result.retryable {
            "done"
        } else {
            "blocked"
        });
        row["gem_next_at"] = after(self.at, interval(plan, "gem", "interval_min"))?;
        if result.ok {
            row["gem_success_at"] = json!(self.at as f64);
            if result.occupied
                && plan.settings["gem"]["assassinate"] != true
                && plan.settings["monitor"]["adaptive"] == true
            {
                if let Some(remaining) = result.end_time.checked_sub(self.at).filter(|v| *v > 0) {
                    let maximum = interval(plan, "monitor", "max_interval_min");
                    row["gem_next_at"] = after(self.at, maximum.min((remaining as u64).max(60)))?;
                }
            }
        }
        Ok(())
    }
    fn daily(
        &self,
        row: &mut Value,
        plan: &Plan,
        account: &SelectedAccount,
        result: &Daily,
    ) -> Result<()> {
        if result.steps.len() > 1000
            || result.steps.iter().any(|step| {
                step.key
                    .as_ref()
                    .is_some_and(|key| !DAILY_KEYS.contains(&key.as_str()))
            })
        {
            return Err(invalid());
        }
        let mut pending = Vec::new();
        for step in &result.steps {
            if (step.ok == Some(false) && step.retryable || step.deferred) && step.key.is_some() {
                let key = step.key.as_ref().unwrap();
                if !pending.contains(key) {
                    pending.push(key.clone());
                }
            }
        }
        if result.control_retryable {
            pending = plan
                .daily_retry
                .get(&account.account)
                .and_then(|v| v.clone())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DAILY_KEYS.iter().map(|key| (*key).into()).collect());
        }
        let mut blocked = row
            .get("daily_blocked")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if result.errors
            || result
                .steps
                .iter()
                .any(|step| step.finalization && step.ok == Some(false))
        {
            row["daily_finalization_blocked"] = json!(true);
        }
        for step in &result.steps {
            if let Some(key) = &step.key {
                if step.ok == Some(false) && !step.retryable {
                    blocked
                        .as_object_mut()
                        .ok_or_else(invalid)?
                        .entry(key.clone())
                        .or_insert_with(|| json!(step.detail.as_deref().unwrap_or("结果未确认")));
                }
            }
        }
        let excluded = plan
            .daily_excluded
            .get(&account.account)
            .ok_or_else(invalid)?;
        pending.retain(|key| blocked.get(key).is_none() && !excluded.contains(key));
        let attempts = if text(row, "daily_attempt_day") == plan.day {
            count(row, "daily_attempts")
        } else {
            0
        };
        row["daily_state"] = json!("done");
        row["daily_retry"] = json!(pending);
        row["daily_blocked"] = blocked;
        row["daily_attempts"] = json!(attempts.checked_add(1).ok_or_else(invalid)?);
        row["daily_attempt_day"] = json!(plan.day);
        row["daily_next_at"] = if pending.is_empty()
            || attempts + 1 > plan.settings["daily"]["max_retries"].as_u64().unwrap()
        {
            tomorrow(plan, "daily", self.at)?
        } else {
            after(self.at, interval(plan, "daily", "retry_min"))?
        };
        if result.steps.is_empty() && !result.control_retryable {
            row["daily_state"] = json!("blocked");
        }
        if result.complete {
            row["daily_success_at"] = json!(self.at as f64);
        }
        let protected: Vec<_> = result
            .steps
            .iter()
            .filter(|step| {
                step.key
                    .as_deref()
                    .is_some_and(|key| ["dispatch", "hangji"].contains(&key))
            })
            .collect();
        let seen: BTreeSet<&str> = protected
            .iter()
            .filter_map(|step| step.key.as_deref())
            .collect();
        let expected: BTreeSet<&str> = row["daily_maintenance_keys"]
            .as_array()
            .ok_or_else(invalid)?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let safe = result.control_retryable
            || seen == expected
                && protected
                    .iter()
                    .all(|step| step.ok == Some(true) || step.retryable);
        if row
            .as_object_mut()
            .unwrap()
            .remove("daily_owns_maintenance")
            == Some(json!(true))
        {
            row["maintenance_state"] = json!(if safe { "done" } else { "blocked" });
            row["next_at"] = if safe {
                json!(0)
            } else {
                after(self.at, interval(plan, "dispatch", "interval_min"))?
            };
        }
        Ok(())
    }
    fn maintenance(&self, row: &mut Value, plan: &Plan, result: &Maintenance) -> Result<()> {
        row["maintenance_evidence"] = result.evidence.clone();
        let (spent, valid) = match result.spent {
            Spent::Known(value) if plan.gold_budget.is_none_or(|limit| value <= limit) => {
                (value, true)
            }
            _ => (plan.gold_budget.unwrap_or(0), false),
        };
        let safe = result.ok && valid;
        let retryable = result.retryable && valid;
        let previous = if text(row, "spend_day") == plan.day {
            count(row, "spent")
        } else {
            0
        };
        row["spend_day"] = json!(plan.day);
        row["spent"] = json!(previous.checked_add(spent).ok_or_else(invalid)?);
        row["maintenance_state"] = json!(if safe || retryable { "done" } else { "blocked" });
        if result.read_check_required {
            row["maintenance_read_check_required"] = json!(true);
        } else if safe {
            row.as_object_mut()
                .ok_or_else(invalid)?
                .remove("maintenance_read_check_required");
        }
        row["next_at"] = after(self.at, interval(plan, "dispatch", "interval_min"))?;
        if safe {
            row["maintenance_success_at"] = json!(self.at as f64);
            if plan.settings["monitor"]["adaptive"] == true && result.observed.server_now.is_some()
            {
                row["next_at"] = after(
                    self.at,
                    schedule_delay(
                        &result.observed,
                        interval(plan, "monitor", "max_interval_min"),
                    ),
                )?;
            }
        }
        row["energy"] = json!(result.observed.energy);
        row["maintenance_snapshot"] = json!({"energy":result.observed.energy,
            "capacity":result.observed.capacity,"pending_energy":result.observed.pending_energy,
            "next_order_at":result.observed.next_order_at});
        Ok(())
    }
}

#[cfg(test)]
#[path = "finish_tests.rs"]
pub(in crate::care) mod tests;
