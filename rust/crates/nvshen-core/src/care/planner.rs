//! Pure caretaker scheduling. A plan does not grant gameplay or receipt authority.
use crate::{accounts::Summary, care};
use chrono::{DateTime, FixedOffset, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
#[path="planner_exploration.rs"]
mod exploration;
pub(crate) use exploration::effective_options as exploration_effective_options;
#[path="planner_daily190.rs"]
mod daily190;
pub(crate) use daily190::validate_daily_maintenance190;
#[path="planner_native202.rs"]
mod native202;
#[path="planner_daily_v8.rs"]
mod complete_v8;

/// Read-only production coverage of the same native DAILY selection owner.
pub(crate) fn daily_coverage() -> (Vec<String>, Vec<String>) {
    DAILY_KEYS.iter().map(|key| (*key).to_owned())
        .partition(|key|crate::daily_complete::Coverage::capture().is_ok_and(|coverage|coverage.contains(key).unwrap_or(false)))
}

type Result<T> = std::result::Result<T, String>;

pub(super) const DAILY_KEYS: &[&str] = &[
    "hangji",
    "sign",
    "dailygift",
    "7day",
    "yueka",
    "online",
    "mail",
    "friendenergy",
    "goldtouch",
    "date",
    "recruit",
    "tower",
    "stonedun",
    "arena",
    "donate",
    "equipmake",
    "guildboss",
    "dispatch",
    "fastcombat",
    "element",
    "heaven",
    "bossrealm",
    "endless2",
    "feat",
    "orderact",
    "battlepass",
    "festival",
    "actclaim",
];
const KINDS: &[&str] = &[
    "daily",
    "maintenance",
    "gem",
    "goldtouch",
    "interstellar",
    "labyrinth",
];

fn invalid() -> String {
    "托管记录或角色资料无效，未生成执行计划".into()
}
fn digest(value: &Value) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(value).map_err(|_| invalid())?)
    ))
}
fn due_field(kind: &str) -> String {
    if kind == "maintenance" {
        "next_at".into()
    } else {
        format!("{kind}_next_at")
    }
}
fn timestamp(value: Option<&Value>) -> Result<f64> {
    value.map_or(Ok(0.0), |value| {
        value
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(invalid)
    })
}
fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}
fn protected(row: &Value, key: &str) -> bool {
    matches!(text(row, key), "reserved" | "blocked")
}
fn count(row: &Value, key: &str) -> u64 {
    row.get(key).and_then(Value::as_u64).unwrap_or(0)
}
fn names(value: &Value, allowed: &[&str], unique: bool) -> Result<()> {
    let values = value.as_array().ok_or_else(invalid)?;
    let mut seen = BTreeSet::new();
    if values.len() > 1000
        || values.iter().any(|item| {
            item.as_str()
                .is_none_or(|item| !allowed.contains(&item) || unique && !seen.insert(item))
        })
    {
        return Err(invalid());
    }
    Ok(())
}

/// Retains unknown historical fields without rewriting or clearing any fence.
#[derive(Clone)]
pub(crate) struct Ledger {
    value: Value,
}
impl Ledger {
    pub(crate) fn from_value(value: Value) -> Result<Self> {
        let root = value.as_object().ok_or_else(invalid)?;
        if root.get("schema").and_then(Value::as_u64) != Some(1)
            || !root.get("enabled").is_some_and(Value::is_boolean)
        {
            return Err(invalid());
        }
        let roles = root
            .get("roles")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        if roles.len() > 100_000 {
            return Err(invalid());
        }
        for (identity, row) in roles {
            if identity.len() != 64
                || !identity
                    .bytes()
                    .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
                || !row.is_object()
            {
                return Err(invalid());
            }
            for kind in KINDS {
                if row.get(format!("{kind}_state")).is_some_and(|value| {
                    !matches!(value.as_str(), Some("" | "reserved" | "done" | "blocked"))
                }) {
                    return Err(invalid());
                }
                timestamp(row.get(due_field(kind)))?;
            }
            for field in [
                "daily_day",
                "spend_day",
                "interstellar_day",
                "labyrinth_day",
            ] {
                if row.get(field).is_some_and(|v| !v.is_string()) {
                    return Err(invalid());
                }
            }
            for (field, maximum) in [("spent", 100000), ("daily_attempts", 11)] {
                if row
                    .get(field)
                    .is_some_and(|v| v.as_u64().is_none_or(|v| v > maximum))
                {
                    return Err(invalid());
                }
            }
            for field in ["daily_owns_maintenance", "daily_finalization_blocked"] {
                if row.get(field).is_some_and(|v| !v.is_boolean()) {
                    return Err(invalid());
                }
            }
            if let Some(retry) = row.get("daily_retry") {
                names(retry, DAILY_KEYS, true)?;
            }
            if let Some(keys) = row.get("daily_maintenance_keys") {
                names(keys, &["dispatch", "hangji"], false)?;
            }
            if let Some(blocked) = row.get("daily_blocked") {
                let blocked = blocked.as_object().ok_or_else(invalid)?;
                if blocked
                    .iter()
                    .any(|(key, reason)| !DAILY_KEYS.contains(&key.as_str()) || !reason.is_string())
                {
                    return Err(invalid());
                }
            }
        }
        Ok(Self { value })
    }
    pub(crate) fn value(&self) -> &Value {
        &self.value
    }
    fn row(&self, identity: &str) -> &Value {
        self.value["roles"].get(identity).unwrap_or(&Value::Null)
    }

    pub(super) fn maintenance_wake(
        &self,
        accounts: &[Summary],
        settings: &Value,
    ) -> Result<Option<i64>> {
        if self.value["enabled"] != true {
            return Ok(None);
        }
        let settings = care::validate(settings)?;
        let mut earliest: Option<f64> = None;
        for account in selected_accounts(accounts)? {
            let profile = care::for_identity(&settings, &account.identity)?;
            let row = self.row(&account.identity);
            if (profile["dispatch"]["enabled"] == true
                || profile["dispatch"]["idle_enabled"] == true)
                && !protected(row, "maintenance_state")
            {
                let due = timestamp(row.get("next_at"))?;
                earliest = Some(earliest.map_or(due, |previous| previous.min(due)));
            }
        }
        earliest
            .map(|due| {
                let due = due.ceil();
                if due >= i64::MAX as f64 {
                    return Err(invalid());
                }
                Ok(due as i64)
            })
            .transpose()
    }

    pub(crate) fn plan(
        &self,
        accounts: &[Summary],
        settings: &Value,
        server_now: i64,
    ) -> Result<Option<Plan>> {
        let mut plan = self.plan_inner(accounts, settings, server_now,None)?;
        if let Some(plan) = &mut plan {
            plan.witness = Some(Witness {
                accounts: accounts.to_vec(),
                settings: settings.clone(),
                at: server_now,
                selection202:None,daily_v8:None,
            });
        }
        Ok(plan)
    }

    fn plan_inner(
        &self,
        accounts: &[Summary],
        settings: &Value,
        server_now: i64,
        selection202:Option<native202::Selection202>,
    ) -> Result<Option<Plan>> {
        if self.value["enabled"] != true {
            return Ok(None);
        }
        if accounts.len() > 1000 {
            return Err(invalid());
        }
        let settings = care::validate(settings)?;
        let now = Moment::from_server(server_now)?;
        let selected = selected_accounts(accounts)?;
        if settings["roles"].as_object().unwrap().is_empty() {
            return self.group_plan(selected, settings, &now,selection202);
        }
        let mut plans = Vec::new();
        for account in selected {
            let profile = care::for_identity(&settings, &account.identity)?;
            if let Some(plan) = self.group_plan(vec![account], profile, &now,selection202)? {
                plans.push(plan);
            }
        }
        let Some(best) = plans
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| self.priority(a).partial_cmp(&self.priority(b)).unwrap())
            .map(|(i, _)| i)
        else {
            return Ok(None);
        };
        // Removing the winner must not rotate the remaining account order.
        let mut chosen = plans.remove(best);
        for plan in plans {
            if plan.kind == chosen.kind
                && plan.settings == chosen.settings
                && plan.gold_budget == chosen.gold_budget
            {
                chosen.accounts.extend(plan.accounts);
                chosen.daily_excluded.extend(plan.daily_excluded);
                chosen.daily_retry.extend(plan.daily_retry);
            }
        }
        Ok(Some(chosen))
    }

    fn priority(&self, plan: &Plan) -> (bool, bool, f64, bool) {
        let special = plan.kind == "gem" && plan.settings["gem"]["assassinate"] == true;
        let row = self.row(&plan.accounts[0].identity);
        (
            !special,
            plan.kind != "daily",
            timestamp(row.get(due_field(&plan.kind))).unwrap(),
            !(plan.kind == "gem" && plan.settings["gem"]["players_first"] == true),
        )
    }

    fn group_plan(
        &self,
        accounts: Vec<SelectedAccount>,
        settings: Value,
        now: &Moment,
        selection202:Option<native202::Selection202>,
    ) -> Result<Option<Plan>> {
        let mut choices: BTreeMap<&str, Vec<SelectedAccount>> =
            KINDS.iter().map(|kind| (*kind, Vec::new())).collect();
        let mut excluded = BTreeMap::new();
        let mut retries = BTreeMap::new();
        let minute = |section: &str| {
            let time = settings[section]["time"].as_str().unwrap().as_bytes();
            u32::from((time[0] - b'0') * 10 + time[1] - b'0') * 60
                + u32::from((time[3] - b'0') * 10 + time[4] - b'0')
        };
        for account in accounts {
            let row = self.row(&account.identity);
            let due = |kind| timestamp(row.get(due_field(kind))).unwrap() <= now.epoch as f64;
            for kind in ["gem", "goldtouch"] {
                if settings[kind]["enabled"] == true
                    && !protected(row, &format!("{kind}_state"))
                    && due(kind)
                {
                    choices.get_mut(kind).unwrap().push(account.clone());
                }
            }
            let fresh = text(row, "daily_day") != now.day;
            let retry = !fresh
                && row["daily_retry"].as_array().is_some_and(|v| !v.is_empty())
                && count(row, "daily_attempts")
                    <= settings["daily"]["max_retries"].as_u64().unwrap();
            if settings["daily"]["enabled"] == true
                && !protected(row, "daily_state")
                && due("daily")
                && (fresh || retry)
                && (now.minute == minute("daily")
                    || settings["daily"]["catch_up"] == true && now.minute >= minute("daily"))
            {
                choices.get_mut("daily").unwrap().push(account.clone());
                let mut keys: BTreeSet<String> = row["daily_blocked"]
                    .as_object()
                    .into_iter()
                    .flat_map(|v| v.keys().cloned())
                    .collect();
                if settings["dispatch"]["enabled"] != true {
                    keys.insert("dispatch".into());
                }
                if settings["dispatch"]["idle_enabled"] != true {
                    keys.insert("hangji".into());
                }
                keys.insert("goldtouch".into());
                if protected(row, "maintenance_state") {
                    keys.extend(["dispatch".into(), "hangji".into()]);
                }
                excluded.insert(account.account.clone(), keys.into_iter().collect());
                retries.insert(
                    account.account.clone(),
                    if fresh {
                        None
                    } else {
                        Some(
                            serde_json::from_value(row["daily_retry"].clone())
                                .map_err(|_| invalid())?,
                        )
                    },
                );
            }
            if (settings["dispatch"]["enabled"] == true
                || settings["dispatch"]["idle_enabled"] == true)
                && !protected(row, "maintenance_state")
                && due("maintenance")
            {
                choices
                    .get_mut("maintenance")
                    .unwrap()
                    .push(account.clone());
            }
            for kind in ["interstellar", "labyrinth"] {
                if settings["exploration"]["enabled"] == true
                    && settings["exploration"][kind] == true
                    && now.minute >= minute("exploration")
                    && !protected(row, &format!("{kind}_state"))
                    && text(row, &format!("{kind}_day")) != now.day
                    && due(kind)
                {
                    choices.get_mut(kind).unwrap().push(account.clone());
                }
            }
        }
        native202::filter_daily202(&mut choices,&excluded,&retries,selection202)?;
        let ordinary = [
            "maintenance",
            "gem",
            "goldtouch",
            "interstellar",
            "labyrinth",
        ];
        let kind = if !choices["gem"].is_empty() && settings["gem"]["assassinate"] == true {
            "gem"
        } else if !choices["daily"].is_empty() {
            "daily"
        } else {
            let Some(kind) = ordinary
                .into_iter()
                .filter(|kind| !choices[kind].is_empty())
                .min_by(|a, b| {
                    let earliest = |kind| {
                        choices[kind]
                            .iter()
                            .map(|account| {
                                timestamp(self.row(&account.identity).get(due_field(kind))).unwrap()
                            })
                            .min_by(f64::total_cmp)
                            .unwrap()
                    };
                    earliest(*a).total_cmp(&earliest(*b))
                })
            else {
                return Ok(None);
            };
            kind
        };
        let mut accounts = choices.remove(kind).unwrap();
        if selection202.is_some()&&kind=="daily" {
            let admitted=accounts.iter().map(|account|account.account.as_str()).collect::<BTreeSet<_>>();
            excluded.retain(|account,_|admitted.contains(account.as_str()));
            retries.retain(|account,_|admitted.contains(account.as_str()));
        }
        let budget = |account: &SelectedAccount| {
            if settings["dispatch"]["unlimited"] == true {
                return None;
            }
            let row = self.row(&account.identity);
            let spent = if text(row, "spend_day") == now.day {
                count(row, "spent")
            } else {
                0
            };
            Some(
                settings["dispatch"]["cycle_gold"].as_u64().unwrap().min(
                    settings["dispatch"]["day_gold"]
                        .as_u64()
                        .unwrap()
                        .saturating_sub(spent),
                ),
            )
        };
        let gold_budget = if kind == "maintenance" {
            let first = budget(&accounts[0]);
            accounts.retain(|account| budget(account) == first);
            first
        } else {
            accounts.iter().filter_map(budget).min()
        };
        Ok(Some(Plan {
            kind: kind.into(),
            accounts,
            settings,
            gold_budget,
            day: now.day.clone(),
            at: now.epoch,
            daily_excluded: excluded,
            daily_retry: retries,
            ledger_digest: digest(&self.value)?,
            witness: None,
        }))
    }

    pub(super) fn reserve(&self, plan: &Plan) -> Result<Self> {
        if self.value["enabled"] != true
            || digest(&self.value)? != plan.ledger_digest
            || plan.accounts.is_empty()
            || plan.witness.is_none()
        {
            return Err("托管计划已变化，未预约或执行".into());
        }
        let mut next = self.value.clone();
        for account in &plan.accounts {
            let roles = next["roles"].as_object_mut().ok_or_else(invalid)?;
            let row = roles
                .entry(account.identity.clone())
                .or_insert_with(|| json!({}));
            if plan.kind == "daily" {
                if protected(row, "daily_state") {
                    return Err(invalid());
                }
                let excluded = plan
                    .daily_excluded
                    .get(&account.account)
                    .ok_or_else(invalid)?;
                let retry = plan.daily_retry.get(&account.account).ok_or_else(invalid)?;
                let keys: Vec<&str> = ["dispatch", "hangji"]
                    .into_iter()
                    .filter(|key| {
                        !excluded.iter().any(|item| item == key)
                            && retry
                                .as_ref()
                                .is_none_or(|items| items.iter().any(|item| item == key))
                    })
                    .collect();
                if !keys.is_empty() && protected(row, "maintenance_state") {
                    return Err(invalid());
                }
                row["daily_state"] = json!("reserved");
                row["daily_day"] = json!(plan.day);
                row["daily_owns_maintenance"] = json!(!keys.is_empty());
                row["daily_maintenance_keys"] = json!(keys);
                if row["daily_owns_maintenance"] == true {
                    row["maintenance_state"] = json!("reserved");
                }
            } else {
                let field = format!("{}_state", plan.kind);
                if protected(row, &field) {
                    return Err(invalid());
                }
                row[field] = json!("reserved");
            }
        }
        Self::from_value(next)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Witness {
    pub(super) accounts: Vec<Summary>,
    pub(super) settings: Value,
    pub(super) at: i64,
    #[serde(default,skip_serializing_if="Option::is_none")]
    selection202:Option<native202::Selection202>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    daily_v8:Option<crate::daily_complete::PlannerOriginal>,
}

struct Moment {
    epoch: i64,
    day: String,
    minute: u32,
}
impl Moment {
    fn from_server(epoch: i64) -> Result<Self> {
        let at = DateTime::from_timestamp(epoch, 0)
            .filter(|_| epoch >= 0)
            .ok_or_else(invalid)?
            .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap());
        Ok(Self {
            epoch,
            day: at.format("%Y-%m-%d").to_string(),
            minute: at.hour() * 60 + at.minute(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct SelectedAccount {
    pub(crate) id: String,
    pub(crate) account: String,
    pub(crate) identity: String,
    pub(crate) rid: u32,
    pub(crate) server: String,
}
impl SelectedAccount {
    fn capture(account: &Summary) -> Result<Self> {
        let binding = account
            .primary_role
            .as_ref()
            .filter(|binding| binding.valid())
            .ok_or_else(invalid)?;
        if account.id.is_empty()
            || account.id.len() > 256
            || account.account.is_empty()
            || account.account.trim() != account.account
            || account.account.len() > 256
            || account.account.chars().any(char::is_control)
            || binding.name.chars().any(char::is_control)
        {
            return Err(invalid());
        }
        Ok(Self {
            id: account.id.clone(),
            account: account.account.clone(),
            rid: binding.rid,
            server: binding.server_id.clone(),
            identity: crate::spending::identity(
                &account.account,
                account.channel.id(),
                binding.rid,
                &binding.server_id,
            )
            .map_err(|_| invalid())?,
        })
    }
}

fn selected_accounts(accounts: &[Summary]) -> Result<Vec<SelectedAccount>> {
    if accounts.len() > 1000 {
        return Err(invalid());
    }
    let mut selected = Vec::new();
    let mut identities = BTreeSet::new();
    let mut usernames = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut roles = BTreeSet::new();
    for account in accounts.iter().filter(|account| account.enabled) {
        let selected_account = SelectedAccount::capture(account)?;
        if !identities.insert(selected_account.identity.clone())
            || !usernames.insert(account.account.as_str())
            || !ids.insert(account.id.as_str())
            || !roles.insert((selected_account.rid, selected_account.server.clone()))
        {
            return Err(invalid());
        }
        selected.push(selected_account);
    }
    Ok(selected)
}

pub(crate) fn validate_maintenance_only_profiles(
    accounts: &[Summary],
    settings: &Value,
) -> Result<()> {
    let settings = care::validate(settings)?;
    for account in selected_accounts(accounts)? {
        let profile = care::for_identity(&settings, &account.identity)?;
        if ["daily", "gem", "goldtouch"]
            .iter()
            .any(|kind| profile[kind]["enabled"] == true)
            || profile["exploration"]["enabled"] == true
                && ["interstellar", "labyrinth"]
                    .iter()
                    .any(|kind| profile["exploration"][kind] == true)
        {
            return Err("当前内部维护周期不支持所选账号启用的其他托管模块".into());
        }
    }
    Ok(())
}

pub(crate) struct Plan {
    kind: String,
    accounts: Vec<SelectedAccount>,
    settings: Value,
    gold_budget: Option<u64>,
    day: String,
    at: i64,
    daily_excluded: BTreeMap<String, Vec<String>>,
    daily_retry: BTreeMap<String, Option<Vec<String>>>,
    ledger_digest: String,
    witness: Option<Witness>,
}
impl Plan {
    pub(in crate::care) fn history_accounts(&self) -> &[SelectedAccount] {
        &self.accounts
    }

    pub(crate) fn kind(&self) -> &str {
        &self.kind
    }
    pub(crate) fn account_ids(&self) -> Vec<String> {
        self.accounts.iter().map(|account| account.id.clone()).collect()
    }
    pub(crate) fn concurrency(&self) -> Result<usize> {
        self.settings["concurrency"]
            .as_u64()
            .filter(|value| (1..=12).contains(value))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(invalid)
    }
    pub(crate) fn check_maintenance_profile(&self, identity: &str, profile: &Value) -> Result<()> {
        self.maintenance_budget(identity, profile).map(|_| ())
    }
    pub(crate) fn check_maintenance_accounts(&self, accounts: &[Summary]) -> Result<()> {
        self.maintenance_identities()?;
        if accounts.len() != self.accounts.len() {
            return Err(invalid());
        }
        let mut seen = BTreeSet::new();
        for account in accounts {
            let selected = SelectedAccount::capture(account)?;
            let original = self
                .witness()?
                .accounts
                .iter()
                .find(|original| original.id == account.id)
                .ok_or_else(invalid)?;
            if !seen.insert(selected.identity.clone())
                || !self.accounts.iter().any(|planned| {
                    planned.id == selected.id && planned.identity == selected.identity
                })
                || serde_json::to_value(original).map_err(|_| invalid())?
                    != serde_json::to_value(account).map_err(|_| invalid())?
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
    pub(in crate::care) fn maintenance_identities(&self) -> Result<Vec<String>> {
        if self.kind != "maintenance" {
            return Err(invalid());
        }
        Ok(self
            .accounts
            .iter()
            .map(|account| account.identity.clone())
            .collect())
    }
    pub(in crate::care) fn captured_at(&self) -> i64 {
        self.at
    }
    pub(in crate::care) fn maintenance_time(&self, server_now: i64) -> Result<()> {
        if self.kind != "maintenance"
            || server_now < self.at
            || Moment::from_server(server_now)?.day != self.day
        {
            return Err(invalid());
        }
        Ok(())
    }
    pub(in crate::care) fn maintenance_first(&self) -> Result<&str> {
        if self.kind != "maintenance" {
            return Err(invalid());
        }
        self.accounts
            .first()
            .map(|account| account.identity.as_str())
            .ok_or_else(invalid)
    }
    pub(in crate::care) fn maintenance_budget(
        &self,
        identity: &str,
        profile: &Value,
    ) -> Result<Option<u64>> {
        if self.kind != "maintenance"
            || self.settings != care::for_identity(profile, identity)?
            || !self
                .accounts
                .iter()
                .any(|account| account.identity == identity)
        {
            return Err(invalid());
        }
        Ok(self.gold_budget)
    }
    pub(super) fn witness(&self) -> Result<&Witness> {
        self.witness.as_ref().ok_or_else(invalid)
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":self.kind, "accountIds":self.accounts.iter().map(|a| &a.id).collect::<Vec<_>>(),
            "day":self.day, "at":self.at, "gold_budget":self.gold_budget, "settings":self.settings,
            "daily_excluded":self.daily_excluded, "daily_retry":self.daily_retry,
            "grantsExecution":false})
    }
}

#[cfg(test)]
#[path = "planner_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "timer_plan_tests.rs"]
mod timer_tests;

#[path = "finish.rs"]
pub(crate) mod finish;
