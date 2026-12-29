//! Apply an explicitly queried legacy fence without changing any original file.
use super::*;
use crate::{
    accounts::{Binding, Summary},
    free_rewards::dispatch_claim_native::{Order, State},
    login::{
        service::{LegacyCareKind, LegacyCareRead},
        Channel,
    },
    settings::legacy_caretaker_pin::{Mark, Pin},
};
use chrono::{DateTime, FixedOffset, Utc};
use std::{collections::BTreeMap, path::Path};

fn stale() -> String {
    "旧版托管角色、来源或记录已变化，保留原暂停项".into()
}

fn hash(row: &Value) -> Result<String> {
    Ok(revision(&serde_json::to_vec(row).map_err(|_| error())?))
}

fn settings_path(store: &Store) -> PathBuf {
    store.path.with_file_name("settings-v1.protected")
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct OriginalRole {
    account: String,
    channel: Channel,
    binding: Binding,
}

impl OriginalRole {
    fn select(summary: &Summary) -> Option<Self> {
        if !summary.enabled || !summary.has_password {
            return None;
        }
        Some(Self {
            account: summary.account.clone(),
            channel: summary.channel,
            binding: summary.primary_role.clone()?,
        })
    }

    fn identity(&self) -> Result<String> {
        if !self.binding.valid() {
            return Err(stale());
        }
        crate::spending::identity(
            &self.account,
            self.channel.id(),
            self.binding.rid,
            &self.binding.server_id,
        )
        .map_err(|_| stale())
    }
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reward {
    Dailygift,
    Sign,
}

impl Reward {
    const ALL: [Self; 2] = [Self::Dailygift, Self::Sign];

    fn key(self) -> &'static str {
        match self {
            Self::Dailygift => "dailygift",
            Self::Sign => "sign",
        }
    }

    fn command(self) -> u16 {
        match self {
            Self::Dailygift => 21008,
            Self::Sign => 14100,
        }
    }

    fn claimed(self, status: u64) -> bool {
        status == 1 || self == Self::Sign && status == 2
    }
}

fn blocked(row: &Value, field: &str) -> bool {
    matches!(row[field].as_str(), Some("reserved" | "blocked"))
}

fn candidates(row: &Value) -> Vec<LegacyCareKind> {
    use LegacyCareKind::*;
    let mut kinds = vec![];
    if Reward::ALL
        .iter()
        .any(|reward| row["daily_blocked"][reward.key()].is_string())
    {
        kinds.push(Daily);
    }
    if blocked(row, "maintenance_state") && row["maintenance_read_check_required"] != true {
        kinds.push(Maintenance);
    }
    for (kind, field) in [
        (Goldtouch, "goldtouch_state"),
        (Gem, "gem_state"),
        (Interstellar, "interstellar_state"),
        (Labyrinth, "labyrinth_state"),
    ] {
        if blocked(row, field) {
            kinds.push(kind);
        }
    }
    kinds
}

pub(crate) fn has_candidate(row: &Value) -> bool {
    !candidates(row).is_empty()
}

fn same_case(kind: LegacyCareKind, original: &Value, current: &Value) -> bool {
    let fields: &[&str] = match kind {
        LegacyCareKind::Daily => &[
            "daily_day",
            "daily_state",
            "daily_attempt_day",
            "daily_attempts",
            "daily_last_at",
            "daily_blocked",
        ],
        LegacyCareKind::Maintenance => &[
            "maintenance_state",
            "maintenance_evidence",
            "maintenance_read_check_required",
            "next_at",
        ],
        LegacyCareKind::Goldtouch => &["goldtouch_state"],
        LegacyCareKind::Gem => &["gem_state"],
        LegacyCareKind::Interstellar => &["interstellar_state"],
        LegacyCareKind::Labyrinth => &["labyrinth_state"],
    };
    fields
        .iter()
        .all(|field| original.get(field) == current.get(field))
}

pub(crate) struct Check {
    store: Store,
    pin: Pin,
    mark: Mark,
    role: OriginalRole,
    identity: String,
    revision: String,
    kind: LegacyCareKind,
    row: Value,
}

impl Check {
    pub(crate) fn kinds(
        store: &Store,
        source: &Path,
        account: &Summary,
        expected: &str,
    ) -> Result<Vec<LegacyCareKind>> {
        let Some(role) = OriginalRole::select(account) else {
            return Ok(vec![]);
        };
        let loaded = journal::load(store)?;
        if loaded.revision.as_deref() != Some(expected) || loaded.document.pending.is_some() {
            return Ok(vec![]);
        }
        let identity = role.identity()?;
        let row = &loaded.document.state["roles"][&identity];
        let kinds = candidates(row);
        if kinds.is_empty() {
            return Ok(kinds);
        }
        let Some(mark) = Mark::load_for_runtime(&settings_path(store), source, &loaded.document.state)? else {
            return Ok(vec![]);
        };
        // Compare the small imported ledger here. Parsing the original packet
        // traces is deferred until a user chooses one role.
        let raw = store.read()?;
        let base = Store::decode(raw.as_deref().map(Vec::as_slice))?;
        let mut original = base.state["roles"][&identity].clone();
        if let Some(existing) = loaded.document.legacy_releases.get(&identity) {
            if existing.mark != mark || existing.role != role {
                return Ok(vec![]);
            }
            existing.project_row(&mut original);
        }
        Ok(kinds
            .into_iter()
            .filter(|&kind| same_case(kind, &original, row))
            .collect())
    }

    pub(crate) fn capture(
        store: &Store,
        source: &Path,
        account: &Summary,
        expected: &str,
        kind: LegacyCareKind,
    ) -> Result<Self> {
        let role = OriginalRole::select(account).ok_or_else(stale)?;
        let identity = role.identity()?;
        let loaded = journal::load(store)?;
        if loaded.revision.as_deref() != Some(expected) || loaded.document.pending.is_some() {
            return Err(stale());
        }
        let row = &loaded.document.state["roles"][&identity];
        if !candidates(row).contains(&kind) {
            return Err(stale());
        }
        let settings = settings_path(store);
        let mark = Mark::load_for_runtime(&settings, source, &loaded.document.state)?.ok_or_else(stale)?;
        let pin = mark.capture_for_runtime(settings)?;
        let mut original = pin.state()?["roles"][&identity].clone();
        if let Some(existing) = loaded.document.legacy_releases.get(&identity) {
            if existing.mark != mark || existing.role != role {
                return Err(stale());
            }
            existing.project_row(&mut original);
        }
        if !candidates(&original).contains(&kind) || !same_case(kind, &original, row) {
            return Err(stale());
        }
        let value = Self {
            store: store.clone(),
            pin,
            mark,
            role,
            identity,
            revision: expected.into(),
            kind,
            row: row.clone(),
        };
        value.current()?;
        Ok(value)
    }

    pub(crate) fn row(&self) -> &Value {
        &self.row
    }

    fn check_document(&self, document: &Document) -> Result<()> {
        if document.pending.is_some() || document.state["roles"][&self.identity] != self.row {
            return Err(stale());
        }
        Ok(())
    }

    pub(crate) fn current(&self) -> Result<()> {
        let loaded = journal::load(&self.store)?;
        if loaded.revision.as_deref() != Some(self.revision.as_str()) {
            return Err(stale());
        }
        self.check_document(&loaded.document)?;
        self.pin.current()
    }

    pub(crate) fn commit(
        &self,
        read: &LegacyCareRead,
        live_guard: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        live_guard()?;
        self.current()?;
        let Some(evidence) = Evidence::capture(self.kind, &self.row, read)? else {
            return live_guard();
        };
        let guard = || {
            live_guard()?;
            self.pin.current()?;
            if matches!(evidence, Evidence::Maintenance { .. }) {
                crate::legacy_idle::preflight(
                    self.pin.folder(),
                    self.role.binding.rid,
                    &self.role.binding.server_id,
                )?;
            }
            Ok(())
        };
        let proof = Resolved {
            mark: self.mark.clone(),
            role: self.role.clone(),
            before: hash(&self.row)?,
            at: read.at,
            server_day: read.server_day,
            detail: read.detail.clone(),
            evidence: evidence.clone(),
        };
        guard()?;
        self.store.update_guarded(
            Some(&self.revision),
            |document| {
                self.check_document(document)?;
                Ok(Change::LegacyReconciled(proof))
            },
            Some(&guard),
        )?;
        Ok(())
    }
}

fn service_day(at: i64) -> Result<i64> {
    crate::spending::server_day(at).map_err(|_| stale())
}

fn date(at: i64) -> Result<String> {
    let offset = FixedOffset::east_opt(28800).ok_or_else(stale)?;
    Ok(DateTime::<Utc>::from_timestamp(at, 0)
        .ok_or_else(stale)?
        .with_timezone(&offset)
        .format("%Y-%m-%d")
        .to_string())
}

fn same_assignment(row: &Value, order: &Order, at: i64) -> bool {
    let Some(pending) = row
        .pointer("/maintenance_evidence/phases")
        .and_then(Value::as_array)
        .and_then(|phases| phases.last())
        .and_then(|phase| phase.get("pendingDispatch"))
    else {
        return false;
    };
    let Some(sent) = pending["at"].as_i64() else {
        return false;
    };
    let Some(mut partners) = pending["partners"]
        .as_array()
        .and_then(|items| items.iter().map(Value::as_u64).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    partners.sort_unstable();
    blocked(row, "maintenance_state")
        && row["maintenance_read_check_required"] != true
        && at
            .checked_sub(sent)
            .is_some_and(|age| (0..=86400).contains(&age))
        && service_day(sent).is_ok_and(|day| service_day(at).ok() == Some(day))
        && order.order_id != 0
        && order.order_bid != 0
        && pending["target"]["order_id"] == order.order_id
        && pending["target"]["order_bid"] == order.order_bid
        && matches!(order.status, 2 | 3)
        && i64::from(order.end_time) > sent
        && !partners.is_empty()
        && partners[0] != 0
        && partners.windows(2).all(|pair| pair[0] < pair[1])
        && order
            .assign_ids
            .iter()
            .map(|item| u64::from(item.partner_id))
            .eq(partners)
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RewardProof {
    reward: Reward,
    reason: String,
    sequence: u64,
    status: u64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Evidence {
    Daily(Vec<RewardProof>),
    Maintenance { sequence: [u64; 2], order: Order },
}

impl Evidence {
    fn capture(kind: LegacyCareKind, row: &Value, read: &LegacyCareRead) -> Result<Option<Self>> {
        if service_day(read.at)? != read.server_day {
            return Err(stale());
        }
        let value = match kind {
            LegacyCareKind::Daily if !read.release && !read.resolved.is_empty() => {
                let mut found = Vec::new();
                for key in &read.resolved {
                    let reward = Reward::ALL
                        .into_iter()
                        .find(|reward| reward.key() == *key)
                        .ok_or_else(stale)?;
                    let mut replies = read
                        .queries
                        .iter()
                        .filter(|query| query["command"] == reward.command());
                    let query = replies.next().ok_or_else(stale)?;
                    if replies.next().is_some() {
                        return Err(stale());
                    }
                    found.push(RewardProof {
                        reward,
                        reason: row["daily_blocked"][*key]
                            .as_str()
                            .ok_or_else(stale)?
                            .into(),
                        sequence: query["sequence"].as_u64().ok_or_else(stale)?,
                        status: query["reply"]["status"].as_u64().ok_or_else(stale)?,
                    });
                }
                Self::Daily(found)
            }
            LegacyCareKind::Maintenance if read.release && read.resolved.is_empty() => {
                let [first, second] = read.queries.as_slice() else {
                    return Err(stale());
                };
                let reply = |query: &Value| -> Result<(u64, Order)> {
                    if query["command"] != 23800 {
                        return Err(stale());
                    }
                    let state = State::parse(query["reply"].clone())?;
                    let order = state
                        .order_list
                        .into_iter()
                        .find(|order| same_assignment(row, order, read.at))
                        .ok_or_else(stale)?;
                    Ok((query["sequence"].as_u64().ok_or_else(stale)?, order))
                };
                let (start, order) = reply(first)?;
                let (end, repeated) = reply(second)?;
                if repeated != order {
                    return Err(stale());
                }
                Self::Maintenance {
                    sequence: [start, end],
                    order,
                }
            }
            _ if !read.release && read.resolved.is_empty() => return Ok(None),
            _ => return Err(stale()),
        };
        value.checked(row, read.at)?;
        Ok(Some(value))
    }

    fn checked(&self, row: &Value, at: i64) -> Result<()> {
        let valid = match self {
            Self::Daily(items) => {
                !items.is_empty()
                    && items.len() <= 2
                    && row["daily_day"] == date(at)?
                    && items.iter().all(|item| {
                        item.sequence > 0
                            && item.reward.claimed(item.status)
                            && row["daily_blocked"][item.reward.key()] == item.reason
                    })
                    && items.windows(2).all(|pair| {
                        pair[0].sequence < pair[1].sequence && pair[0].reward != pair[1].reward
                    })
            }
            Self::Maintenance {
                sequence: [first, second],
                order,
            } => *first > 0 && first < second && same_assignment(row, order, at),
        };
        if !valid {
            return Err(stale());
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resolved {
    mark: Mark,
    role: OriginalRole,
    before: String,
    at: i64,
    server_day: i64,
    detail: String,
    evidence: Evidence,
}

impl Resolved {
    pub(super) fn apply(&self, document: &mut Document) -> Result<()> {
        let identity = self.role.identity()?;
        if document.pending.is_some()
            || self.detail.is_empty()
            || self.detail.len() > 4096
            || service_day(self.at)? != self.server_day
        {
            return Err(stale());
        }
        self.mark.checked()?;
        let row = document.state["roles"]
            .get_mut(&identity)
            .ok_or_else(stale)?;
        if hash(row)? != self.before {
            return Err(stale());
        }
        self.evidence.checked(row, self.at)?;
        let releases = document
            .legacy_releases
            .entry(identity)
            .or_insert_with(|| Releases {
                mark: self.mark.clone(),
                role: self.role.clone(),
                daily: BTreeMap::new(),
                maintenance: None,
            });
        if releases.mark != self.mark || releases.role != self.role {
            return Err(stale());
        }
        match &self.evidence {
            Evidence::Daily(items) => {
                let blocked = row["daily_blocked"].as_object_mut().ok_or_else(stale)?;
                for item in items {
                    if releases
                        .daily
                        .insert(item.reward, item.reason.clone())
                        .is_some()
                    {
                        return Err(stale());
                    }
                    blocked.remove(item.reward.key());
                }
            }
            Evidence::Maintenance { .. } => {
                let original = row["maintenance_state"].as_str().ok_or_else(stale)?;
                if releases.maintenance.replace(original.into()).is_some() {
                    return Err(stale());
                }
                row["maintenance_state"] = json!("done");
                row["next_at"] = json!(0);
            }
        }
        row["reconcile_reason"] = json!(self.detail);
        row["reconcile_at"] = json!(self.at);
        // The prior settlement remains in the immutable event history.
        document.settled = None;
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Releases {
    mark: Mark,
    role: OriginalRole,
    daily: BTreeMap<Reward, String>,
    maintenance: Option<String>,
}

impl Releases {
    pub(super) fn checked(&self, identity: &str) -> Result<()> {
        if self.role.identity()? != identity
            || (self.daily.is_empty() && self.maintenance.is_none())
            || self
                .maintenance
                .as_deref()
                .is_some_and(|state| !matches!(state, "reserved" | "blocked"))
        {
            return Err(stale());
        }
        self.mark.checked()
    }

    fn project_row(&self, row: &mut Value) {
        if let Some(blocked) = row.get_mut("daily_blocked").and_then(Value::as_object_mut) {
            for (reward, reason) in &self.daily {
                if blocked.get(reward.key()).and_then(Value::as_str) == Some(reason.as_str()) {
                    blocked.remove(reward.key());
                }
            }
        }
        if self.maintenance.as_deref() == row["maintenance_state"].as_str()
            && self.maintenance.is_some()
        {
            row["maintenance_state"] = json!("done");
            if let Some(next) = row.get_mut("next_at") {
                *next = json!(0);
            }
        }
    }
}

pub(crate) struct Applied {
    identity: String,
    releases: Releases,
    pin: Pin,
}

impl Applied {
    pub(crate) fn load(journal_path: &Path, source: &Path, identity: &str) -> Result<Option<Self>> {
        if journal_path.file_name().and_then(|leaf| leaf.to_str())
            != Some("free-rewards-v1.sqlite3")
        {
            return Err(stale());
        }
        let store = Store::new(journal_path.with_file_name("caretaker.protected"))?;
        let loaded = journal::load(&store)?;
        let Some(releases) = loaded.document.legacy_releases.get(identity) else {
            return Ok(None);
        };
        let settings = settings_path(&store);
        if Mark::load_for_runtime(&settings, source, &loaded.document.state)?.as_ref() != Some(&releases.mark) {
            return Ok(None);
        }
        // A replaced or busy original must keep the unmodified legacy guard.
        let Ok(pin) = releases.mark.capture_for_runtime(settings) else {
            return Ok(None);
        };
        Ok(Some(Self {
            identity: identity.into(),
            releases: releases.clone(),
            pin,
        }))
    }

    pub(crate) fn project(&self, projection: &mut Value) -> Result<()> {
        self.current()?;
        if projection["schema"] != 1
            || !projection["enabled"].is_boolean()
            || !projection["roles"].is_object()
        {
            return Err(stale());
        }
        let row = projection["roles"]
            .get_mut(&self.identity)
            .ok_or_else(stale)?;
        if !row.is_object() {
            return Err(stale());
        }
        self.releases.project_row(row);
        Ok(())
    }

    pub(crate) fn current(&self) -> Result<()> {
        self.pin.current()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn legacy_care_overlay_replays_only_proved_fences_for_the_unchanged_original() {
        let legacy = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let identity = crate::spending::identity("overlay-fixture", "gjx", 7, "ns_300").unwrap();
        let at = DateTime::parse_from_rfc3339("2026-11-23T11:00:00+08:00")
            .unwrap()
            .timestamp();
        let legacy_path = legacy.path().join("unattended.json");
        let original = json!({"schema":1,"enabled":false,"roles":{(&identity):{
            "daily_day":"2026-11-23", "daily_state":"reserved",
            "daily_blocked":{"sign":"unknown sign","dailygift":"unknown gift","mail":"unknown mail"},
            "daily_finalization_blocked":true,"goldtouch_state":"blocked",
            "spent":172,"spend_day":"2026-11-23","maintenance_state":"blocked","next_at":at+40,
            "maintenance_evidence":{"phases":[{"pendingDispatch":{
                "target":{"order_id":19,"order_bid":41},"at":at-4,"partners":[6,2]
            }}]}
        }}});
        let mut large_legacy = original.clone();
        large_legacy["roles"][&identity]["maintenance_evidence"]["phases"][0]["records"] =
            json!([{"reply": "x".repeat(MAX_BYTES)}]);
        let raw = serde_json::to_vec(&large_legacy).unwrap();
        assert!(raw.len() > MAX_BYTES);
        fs::write(&legacy_path, &raw).unwrap();
        fs::write(legacy.path().join("unattended.lock"), b"0").unwrap();
        fs::write(legacy.path().join("task_params.json"), b"{}").unwrap();
        fs::write(
            legacy.path().join("accounts_saved.json"),
            br#"[{
            "account":"overlay-fixture","password":"fixture-only","channel":"gjx","enabled":true,
            "primary_role":{"rid":7,"srv_id":"ns_300","name":"Fixture"}
        }]"#,
        )
        .unwrap();
        let imported = crate::legacy_attach::attach(data.path(), legacy.path(), || Ok(())).unwrap();
        let account = &imported.accounts.accounts[0];
        let runtime = data.path().join("caretaker.protected");
        let store = Store::new(runtime.clone()).unwrap();
        let source = crate::settings::Store::new(settings_path(&store))
            .legacy_source()
            .unwrap()
            .unwrap();
        let mark = Mark::load(&settings_path(&store), &source).unwrap().unwrap();
        let mut archived_mark = serde_json::to_value(mark).unwrap();
        archived_mark["folder"] = json!("/data/user/0/app/files/original");
        let archived_mark: Mark = serde_json::from_value(archived_mark).unwrap();
        assert!(archived_mark.checked().is_ok());
        assert!(archived_mark.capture(settings_path(&store)).is_err());
        let reward = data.path().join("free-rewards-v1.sqlite3");
        let capture = |kind| {
            Check::capture(
                &store,
                &source,
                account,
                store.snapshot().unwrap().revision.as_deref().unwrap(),
                kind,
            )
            .unwrap()
        };
        let no_proof = LegacyCareRead {
            server_day: service_day(at).unwrap(),
            at,
            resolved: vec![],
            release: false,
            detail: "Read only".into(),
            queries: vec![],
        };
        let daily = capture(LegacyCareKind::Daily);
        let original_revision = store.snapshot().unwrap().revision;
        daily.commit(&no_proof, &|| Ok(())).unwrap();
        assert_eq!(store.snapshot().unwrap().revision, original_revision);
        assert!(!data.path().join("caretaker-events.sqlite3").exists());
        let sign = LegacyCareRead {
            resolved: vec!["sign"],
            queries: vec![json!({"command":14100,"sequence":10,"reply":{"status":1}})],
            ..no_proof
        };
        daily.commit(&sign, &|| Ok(())).unwrap();
        drop(daily);
        let maintenance = capture(LegacyCareKind::Maintenance);
        let order = json!({"free_times":0,"coin_times":0,"order_list":[{
            "order_id":19,"order_bid":41,"status":2,"end_time":at+30,
            "assign_ids":[{"partner_id":2},{"partner_id":6}]
        }]});
        let assignment = LegacyCareRead {
            server_day: service_day(at).unwrap(),
            at,
            resolved: vec![],
            release: true,
            detail: "Same assignment".into(),
            queries: vec![
                json!({"command":23800,"sequence":11,"reply":order}),
                json!({"command":23800,"sequence":12,"reply":order}),
            ],
        };
        let idle = source.join("idle_reward_receipts");
        fs::create_dir(&idle).unwrap();
        let idle_lock = idle.join(format!("{}.lock", revision(br#"[7, "ns_300"]"#)));
        let head = store.snapshot().unwrap().revision;
        let calls = std::cell::Cell::new(0);
        assert!(maintenance
            .commit(&assignment, &|| {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 3 {
                    fs::write(&idle_lock, b"late original idle owner").unwrap();
                }
                Ok(())
            })
            .is_err());
        assert_eq!(calls.get(), 3);
        assert_eq!(store.snapshot().unwrap().revision, head);
        fs::remove_file(idle_lock).unwrap();
        maintenance.commit(&assignment, &|| Ok(())).unwrap();
        drop(maintenance);
        let restarted = Store::new(runtime).unwrap().snapshot().unwrap();
        let saved = &restarted.ledger.value()["roles"][&identity];
        let mut expected = original.clone();
        let row = &mut expected["roles"][&identity];
        row["daily_blocked"].as_object_mut().unwrap().remove("sign");
        row["maintenance_state"] = json!("done");
        row["next_at"] = json!(0);
        assert_eq!(saved["reconcile_reason"], "Same assignment");
        assert_eq!(saved["reconcile_at"], at);
        let mut saved = saved.clone();
        let saved = saved.as_object_mut().unwrap();
        saved.remove("reconcile_reason");
        saved.remove("reconcile_at");
        assert_eq!(Value::Object(saved.clone()), *row);
        {
            let mut projected = original.clone();
            let applied = Applied::load(&reward, &source, &identity).unwrap().unwrap();
            applied.project(&mut projected).unwrap();
            assert_eq!(projected, expected);
        }
        assert_eq!(fs::read(&legacy_path).unwrap(), raw);
        assert!(!reward.exists());
        let replacement = legacy.path().join("replacement.json");
        fs::write(&replacement, &raw).unwrap();
        fs::rename(&legacy_path, legacy.path().join("original.json")).unwrap();
        fs::rename(replacement, &legacy_path).unwrap();
        assert_eq!(fs::read(&legacy_path).unwrap(), raw);
        assert!(Applied::load(&reward, &source, &identity)
            .unwrap()
            .is_none());
    }
}
