//! Only tracked confirmed-work/read-failure cases admit a new, write-free observation.
use super::*;
use crate::{
    accounts::Summary,
    care::planner::finish::Observation,
    login::gateway::Role,
    transport::{dispatch_actor_read::MonitorSnapshot, Session},
};

#[cfg(all(test, windows))]
thread_local! {
    static COMMIT_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(all(test, windows))]
pub(crate) fn set_commit_hook(callback: Box<dyn FnOnce()>) {
    COMMIT_HOOK.with(|slot| assert!(slot.borrow_mut().replace(callback).is_none()));
}
#[cfg(all(test, windows))]
pub(super) fn before_commit_lock() {
    let callback = COMMIT_HOOK.with(|slot| slot.borrow_mut().take());
    if let Some(callback) = callback {
        callback();
    }
}
#[cfg(all(test, windows))]
pub(crate) fn original_document_fixture(store: &Store) -> Value {
    json!(journal::load(store).unwrap().document)
}
#[cfg(all(test, windows))]
pub(crate) fn rewrite_event_fixture(store: &Store, fault: &str) {
    super::journal::tests::rewrite_recovery_event(store, fault);
}
#[cfg(all(test, windows))]
pub(crate) fn seed_read_cases_fixture(
    store: &Store,
    accounts: &[Summary],
    profile: &Value,
    at: i64,
    settings_revision: &str,
) {
    let state = store.snapshot().unwrap();
    let plan = state.plan(accounts, profile, at).unwrap().unwrap();
    assert_eq!(plan.evidence()["kind"], "maintenance");
    let reserved = store.reserve(state.revision.as_deref(), &plan).unwrap();
    let completion = crate::care::planner::finish::tests::fixture_completion(
        &plan,
        &json!({"maintenance":{"ok":false,"retryable":false,"gold":0,
            "kind":"synthetic-controller-read-case"}}),
        at,
    );
    let mut raw = json!(completion);
    for row in raw["roles"].as_object_mut().unwrap().values_mut() {
        row["result"]["read_check_required"] = json!(true);
    }
    let completion: Completion = serde_json::from_value(raw).unwrap();
    store
        .finish_tracked(
            Some(reserved.revision()),
            &reserved,
            completion,
            settings_revision,
        )
        .unwrap();
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadCase {
    batch: String,
    pending_digest: String,
    completion_digest: String,
    settings_revision: String,
    account: Summary,
    profile: Value,
    at: i64,
    evidence_digest: String,
    receipts_digest: String,
}
fn hash(value: &impl Serialize) -> Result<String> {
    Ok(revision(&serde_json::to_vec(value).map_err(|_| error())?))
}
fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}
impl ReadCase {
    fn identity(&self) -> Result<String> {
        let role = self.account.primary_role.as_ref().ok_or_else(error)?;
        crate::spending::identity(
            &self.account.account,
            self.account.channel.id(),
            role.rid,
            &role.server_id,
        )
        .map_err(|_| error())
    }
    pub(super) fn check_row(&self, identity: &str, state: &Value) -> Result<()> {
        if uuid::Uuid::parse_str(&self.batch).is_err()
            || !valid_hash(&self.pending_digest)
            || !valid_hash(&self.completion_digest)
            || !valid_hash(&self.settings_revision)
            || !valid_hash(&self.evidence_digest)
            || !valid_hash(&self.receipts_digest)
            || self.identity()? != identity
            || self.at < 0
            || crate::care::validate(&self.profile)? != self.profile
        {
            return Err(error());
        }
        let row = &state["roles"][identity];
        if row["maintenance_state"] != "blocked"
            || row["maintenance_read_check_required"] != true
            || hash(&row["maintenance_evidence"])? != self.evidence_digest
        {
            return Err("原只读核查事项已变化，未解除维护阻断".into());
        }
        Ok(())
    }
}
pub(super) fn receipt_digests(
    store: &Store,
    reservation: &Reservation,
    completion: &Completion,
) -> Result<std::collections::BTreeMap<String, String>> {
    let loaded = journal::load(store)?;
    let pending = loaded.document.pending.as_ref().ok_or_else(error)?;
    if pending.id != reservation.id || pending.digest()? != reservation.pending_digest {
        return Err(error());
    }
    let mut receipts = std::collections::BTreeMap::new();
    for identity in completion.read_check_identities()? {
        let account = pending
            .witness
            .accounts
            .iter()
            .find(|account| {
                account.primary_role.as_ref().is_some_and(|role| {
                    crate::spending::identity(
                        &account.account,
                        account.channel.id(),
                        role.rid,
                        &role.server_id,
                    )
                    .ok()
                    .as_deref()
                        == Some(&identity)
                })
            })
            .ok_or_else(error)?;
        let role = account.primary_role.as_ref().ok_or_else(error)?;
        let digest =
            crate::receipts::Journal::new(&store.path.with_file_name("free-rewards-v1.sqlite3"))
                .dispatch_recovery_digest(&identity, role.rid, &role.server_id)?;
        receipts.insert(identity, digest);
    }
    Ok(receipts)
}
pub(super) fn add_cases(
    document: &mut Document,
    pending: &Pending,
    completion: &Completion,
    revision: &str,
    read_receipts: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    if !valid_hash(revision) {
        return Err(error());
    }
    let identities = completion.read_check_identities()?;
    if read_receipts
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        != identities.iter().cloned().collect()
    {
        return Err(error());
    }
    let (_, plan) = pending.plan()?;
    for identity in identities {
        let account = pending
            .witness
            .accounts
            .iter()
            .find(|account| {
                account.primary_role.as_ref().is_some_and(|role| {
                    crate::spending::identity(
                        &account.account,
                        account.channel.id(),
                        role.rid,
                        &role.server_id,
                    )
                    .ok()
                    .as_deref()
                        == Some(&identity)
                })
            })
            .cloned()
            .ok_or_else(error)?;
        let case = ReadCase {
            batch: pending.id.clone(),
            pending_digest: pending.digest()?,
            completion_digest: hash(completion)?,
            settings_revision: revision.into(),
            account,
            profile: plan.evidence()["settings"].clone(),
            at: document.state["roles"][&identity]["maintenance_observed_at"]
                .as_f64()
                .filter(|at| at.is_finite() && *at >= 0.0)
                .ok_or_else(error)? as i64,
            evidence_digest: hash(&document.state["roles"][&identity]["maintenance_evidence"])?,
            receipts_digest: read_receipts.get(&identity).cloned().ok_or_else(error)?,
        };
        case.check_row(&identity, &document.state)?;
        if document.read_checks.insert(identity, case).is_some() {
            return Err("原只读核查事项尚未结束，未覆盖".into());
        }
    }
    Ok(())
}

pub(crate) struct ReadCheck {
    store: Store,
    revision: String,
    case: ReadCase,
    owner: Arc<()>,
}
pub(crate) struct ReadResult {
    owner: Arc<()>,
    previous: String,
    revision: String,
    evidence: Value,
}
impl ReadResult {
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }
    pub(crate) fn evidence(&self) -> &Value {
        &self.evidence
    }
}
impl Store {
    pub(crate) fn maintenance_read_candidates(
        &self,
        accounts: &[Summary],
        settings_revision: Option<&str>,
    ) -> Result<(Option<String>, Vec<(Summary, String)>)> {
        let loaded = journal::load(self)?;
        let mut candidates = Vec::new();
        if loaded.document.pending.is_none() && loaded.document.state["enabled"] == true {
            let revision = loaded.revision.as_deref().ok_or_else(error)?;
            for case in loaded.document.read_checks.into_values() {
                let Some(account) = accounts.iter().find(|row| case.matches_account(row)) else {
                    continue;
                };
                if settings_revision != Some(case.settings_revision.as_str()) {
                    continue;
                }
                let check = ReadCheck {
                    store: self.clone(),
                    revision: revision.to_owned(),
                    case,
                    owner: Arc::new(()),
                };
                if check.recheck_receipts().is_ok() {
                    candidates.push((account.clone(), check.case.batch));
                }
            }
        }
        Ok((loaded.revision, candidates))
    }

    pub(crate) fn maintenance_read_check(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<ReadCheck> {
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|_| error())?;
        let loaded = journal::load(self)?;
        if loaded.document.pending.is_some() || loaded.document.state["enabled"] != true {
            return Err("托管已停止或仍有执行预约，未开始只读核查".into());
        }
        let case = loaded
            .document
            .read_checks
            .get(&identity)
            .cloned()
            .ok_or("没有原已确认操作的末态核查事项")?;
        let check = ReadCheck {
            store: self.clone(),
            revision: loaded.revision.ok_or_else(error)?,
            case,
            owner: Arc::new(()),
        };
        check.check_role(account, channel, role)?;
        Ok(check)
    }
}
impl ReadCase {
    fn matches_account(&self, account: &Summary) -> bool {
        account.enabled
            && account.has_password
            && account.id == self.account.id
            && account.account == self.account.account
            && account.channel == self.account.channel
            && account.primary_role == self.account.primary_role
    }
}
impl ReadCheck {
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }
    pub(crate) fn require_desktop_selection(
        &self,
        account: &Summary,
        runtime_revision: &str,
        original_batch: &str,
        settings_revision: &str,
    ) -> Result<()> {
        if self.revision != runtime_revision
            || self.case.batch != original_batch
            || self.case.settings_revision != settings_revision
            || !self.case.matches_account(account)
        {
            return Err("原末态核查事项、账号绑定或设置已变化，请重新查询".into());
        }
        Ok(())
    }
    pub(crate) fn renew_at(&self, expected: &str) -> Result<Self> {
        let loaded = journal::load(&self.store)?;
        let identity = self.case.identity()?;
        if loaded.revision.as_deref() != Some(expected)
            || loaded.document.state["enabled"] != true
            || loaded.document.pending.is_some()
            || loaded
                .document
                .read_checks
                .get(&identity)
                .map(hash)
                .transpose()?
                != Some(hash(&self.case)?)
        {
            return Err("末态核查批次的原日志已变化，未重新下发".into());
        }
        self.case.check_row(&identity, &loaded.document.state)?;
        self.recheck_receipts()?;
        Ok(Self {
            store: self.store.clone(),
            revision: expected.into(),
            case: self.case.clone(),
            owner: Arc::new(()),
        })
    }
    pub(crate) fn require_result(&self, result: &ReadResult) -> Result<()> {
        if !Arc::ptr_eq(&self.owner, &result.owner) || result.previous != self.revision {
            return Err("末态核查结果不属于原选择".into());
        }
        Ok(())
    }
    pub(crate) fn check_journal(&self, path: &std::path::Path) -> Result<()> {
        if path != self.store.path.with_file_name("free-rewards-v1.sqlite3") {
            return Err("只读核查未使用原交易记录目录".into());
        }
        self.recheck_receipts()
    }
    pub(crate) fn recheck_receipts(&self) -> Result<()> {
        let role = self.case.account.primary_role.as_ref().ok_or_else(error)?;
        let observed = crate::receipts::Journal::new(
            &self.store.path.with_file_name("free-rewards-v1.sqlite3"),
        )
        .dispatch_recovery_digest(&self.case.identity()?, role.rid, &role.server_id)?;
        if observed != self.case.receipts_digest {
            return Err("原已确认操作的交易记录已变化，未解除阻断".into());
        }
        Ok(())
    }
    pub(crate) fn check_role(&self, account: &str, channel: &str, role: &Role) -> Result<()> {
        let original = self.case.account.primary_role.as_ref().ok_or_else(error)?;
        if self.case.account.account != account
            || self.case.account.channel.id() != channel
            || original.rid != role.rid
            || original.server_id != role.server_id
            || original.name != role.name
        {
            return Err("只读核查不属于原账号或角色".into());
        }
        self.recheck()
    }
    pub(crate) fn recheck(&self) -> Result<()> {
        let loaded = journal::load(&self.store)?;
        let identity = self.case.identity()?;
        if loaded.revision.as_deref() != Some(&self.revision)
            || loaded.document.state["enabled"] != true
            || loaded.document.pending.is_some()
            || loaded
                .document
                .read_checks
                .get(&identity)
                .map(hash)
                .transpose()?
                != Some(hash(&self.case)?)
        {
            return Err("原只读核查版本已变化，未继续查询".into());
        }
        self.case.check_row(&identity, &loaded.document.state)?;
        self.recheck_receipts()
    }
    pub(crate) fn apply_monitor(
        &self,
        snapshot: &MonitorSnapshot,
        session: &Session,
    ) -> Result<ReadResult> {
        snapshot.check_read_case(self, session)?;
        self.recheck()?;
        let observed = Observation::from_monitor(snapshot, session)?;
        let proof = Recovered {
            case: self.case.clone(),
            observed,
            monitor: serde_json::from_value(snapshot.recovery_evidence()).map_err(|_| error())?,
        };
        let committed = self.store.update_guarded(
            Some(&self.revision),
            |_| {
                snapshot.check_read_case(self, session)?;
                Ok(Change::ReadRecovered(proof))
            },
            Some(&|| snapshot.check_read_commit(self, session)),
        )?;
        Ok(ReadResult {
            owner: self.owner.clone(),
            previous: self.revision.clone(),
            revision: committed.revision.ok_or_else(error)?,
            evidence: json!({"kind":"caretaker-original-read-recovered",
                "originalBatch":self.case.batch,"originalCompletion":self.case.completion_digest,
                "identity":self.case.identity()?,"grantsExecution":false,"grantsReplay":false}),
        })
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QueryProof {
    command: u16,
    request_cursor: u64,
    responses: Vec<u64>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MonitorProof {
    kind: String,
    account: String,
    channel: String,
    role: crate::accounts::Binding,
    energy: u32,
    capacity: u32,
    pending_energy: u32,
    next_order_at: u32,
    server_now: i64,
    due_orders: usize,
    orders: crate::free_rewards::dispatch_claim_native::State,
    idle_pool: crate::legacy_idle::Pool,
    capture_cursor: u64,
    queries: Vec<QueryProof>,
    original_actor_custody: bool,
    independently_requested: bool,
    grants_execution: bool,
    grants_replay: bool,
}
impl MonitorProof {
    fn check(&self, case: &ReadCase, observed: &Observation) -> Result<()> {
        let binding = case.account.primary_role.as_ref().ok_or_else(error)?;
        if self.kind != "dispatch-original-actor-maintenance-monitor"
            || self.account != case.account.account
            || self.channel != case.account.channel.id()
            || self.role != *binding
            || !self.original_actor_custody
            || !self.independently_requested
            || self.grants_execution
            || self.grants_replay
            || self.server_now < case.at
            || self.queries.len() != 5
        {
            return Err(error());
        }
        let mut cursor = None;
        for (query, command) in self.queries.iter().zip([1199, 10300, 23800, 13017, 1199]) {
            if query.command != command
                || query.responses.is_empty()
                || query.responses.len() > 32
                || cursor.is_some_and(|last| query.request_cursor < last)
            {
                return Err(error());
            }
            let mut last = query.request_cursor;
            for sequence in &query.responses {
                if *sequence <= last || *sequence > self.capture_cursor {
                    return Err(error());
                }
                last = *sequence;
            }
            cursor = Some(last);
        }
        let orders = crate::free_rewards::dispatch_claim_native::State::parse(json!(self.orders))?;
        let pending = self.idle_pool.rewards()?.get(&7).copied().unwrap_or(0);
        let next = orders
            .order_list
            .iter()
            .filter(|row| row.status == 2 && i64::from(row.end_time) > self.server_now)
            .map(|row| row.end_time)
            .min();
        let due = orders
            .order_list
            .iter()
            .filter(|row| row.status == 2 && i64::from(row.end_time) <= self.server_now)
            .count();
        if pending != self.pending_energy
            || next.unwrap_or(0) != self.next_order_at
            || due != self.due_orders
            || Observation::checked_monitor(
                self.energy,
                self.capacity,
                pending,
                next.map(i64::from),
                self.server_now,
            )? != *observed
        {
            return Err(error());
        }
        Ok(())
    }
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recovered {
    case: ReadCase,
    observed: Observation,
    monitor: MonitorProof,
}
impl Recovered {
    pub(super) fn apply(&self, document: &mut Document) -> Result<()> {
        let identity = self.case.identity()?;
        if document.state["enabled"] != true
            || document.pending.is_some()
            || document.read_checks.get(&identity).map(hash).transpose()? != Some(hash(&self.case)?)
            || self
                .observed
                .recorded_at()
                .is_none_or(|at| at < self.case.at)
        {
            return Err(error());
        }
        self.case.check_row(&identity, &document.state)?;
        self.monitor.check(&self.case, &self.observed)?;
        let row = document.state["roles"]
            .get_mut(&identity)
            .ok_or_else(error)?;
        self.observed.apply_read_check(row, &self.case.profile)?;
        row["maintenance_read_check"] = json!({"originalBatch":self.case.batch,
            "originalCompletion":self.case.completion_digest,"observation":self.monitor});
        document.read_checks.remove(&identity);
        // This event becomes the current semantic boundary; the earlier finish remains in the journal.
        document.settled = None;
        Ok(())
    }
}
