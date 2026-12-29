//! Durable scheduler reservations, separate from settings and gameplay receipts.
use super::planner::{finish::Completion, Ledger, Plan, Witness};
use crate::accounts::no_redirect;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, String>;
#[path="runtime_exploration.rs"]
pub(crate) mod exploration;
#[path="runtime_daily190.rs"]
pub(crate) mod daily190;
const MAX_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const OWNER_LOCK: &str = "caretaker-owner.lock";
fn error() -> String {
    "托管运行记录不可用，原记录未重置".into()
}
fn revision(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    id: String,
    before: Value,
    witness: Witness,
}
impl Pending {
    fn plan(&self) -> Result<(Ledger, Plan)> {
        #[cfg(all(test,windows))]
        let _deep_pending_plan=crate::transport::arena235::cost235_test("care.pending-plan");
        let before = Ledger::from_value(self.before.clone())?;
        let plan = self.witness.replay202(&before)?
            .ok_or_else(error)?;
        Ok((before, plan))
    }
    fn digest(&self) -> Result<String> {
        #[cfg(all(test,windows))]
        let _deep_pending_digest=crate::transport::arena235::cost235_test("care.pending-digest");
        Ok(revision(&serde_json::to_vec(self).map_err(|_| error())?))
    }
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Settled {
    pending: Pending,
    completion: Completion,
    after: Value,
}
impl Settled {
    fn checked(&self) -> Result<()> {
        if uuid::Uuid::parse_str(&self.pending.id).is_err() {
            return Err(error());
        }
        let (before, plan) = self.pending.plan()?;
        let reserved = before.reserve(&plan)?;
        let expected = self.completion.apply(&reserved, &plan)?;
        Ledger::from_value(self.after.clone())?;
        if !equal_except_enabled(expected.value(), &self.after) {
            return Err("托管历史结算与原结果不一致".into());
        }
        Ok(())
    }
}
fn equal_except_enabled(expected: &Value, current: &Value) -> bool {
    let mut expected = expected.clone();
    expected["enabled"] = current["enabled"].clone();
    expected == *current
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    state: Value,
    pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settled: Option<Settled>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    history: Vec<Settled>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    read_checks: std::collections::BTreeMap<String, recovery::ReadCase>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    legacy_releases: std::collections::BTreeMap<String, legacy_reconcile::Releases>,
}
impl Document {
    fn empty() -> Self {
        Self {
            schema: 1,
            state: json!({"schema":1,"enabled":false,"roles":{}}),
            pending: None,
            settled: None,
            history: Vec::new(),
            read_checks: Default::default(),
            legacy_releases: Default::default(),
        }
    }
    fn checked(&self) -> Result<Ledger> {
        #[cfg(all(test,windows))]
        let _deep_document_checked=crate::transport::arena235::cost235_test("care.document-checked");
        if self.schema != 1 {
            return Err(error());
        }
        if self.read_checks.len() > 1000 || self.legacy_releases.len() > 1000 {
            return Err(error());
        }
        let current = Ledger::from_value(self.state.clone())?;
        for (identity, case) in &self.read_checks {
            case.check_row(identity, &self.state)?;
        }
        for (identity, releases) in &self.legacy_releases {
            releases.checked(identity)?;
        }
        let mut previous: Option<&Value> = None;
        let mut ids = std::collections::BTreeSet::new();
        for settled in self.history.iter().chain(self.settled.iter()) {
            settled.checked()?;
            if !ids.insert(&settled.pending.id)
                || previous
                    .is_some_and(|value| !equal_except_enabled(value, &settled.pending.before))
            {
                return Err("托管历史次序或批次身份不一致".into());
            }
            previous = Some(&settled.after);
        }
        if !self.history.is_empty() && self.settled.is_none() {
            return Err(error());
        }
        if let Some(pending) = &self.pending {
            if uuid::Uuid::parse_str(&pending.id).is_err() {
                return Err(error());
            }
            if ids.contains(&pending.id) {
                return Err(error());
            }
            let (before, plan) = pending.plan()?;
            if self
                .settled
                .as_ref()
                .is_some_and(|settled| !equal_except_enabled(&settled.after, before.value()))
            {
                return Err("托管新预约未衔接上一轮结算".into());
            }
            let reserved = before.reserve(&plan)?;
            let mut expected = reserved.value().clone();
            // Stopping future scheduling never clears in-flight ownership.
            expected["enabled"] = self.state["enabled"].clone();
            if expected != self.state {
                #[cfg(test)]
                eprintln!(
                    "[caretaker-reserved] expected={} actual={}",
                    expected, self.state
                );
                return Err("托管预约状态与原计划不一致".into());
            }
        } else if self
            .settled
            .as_ref()
            .is_some_and(|settled| !equal_except_enabled(&settled.after, &self.state))
        {
            return Err(error());
        }
        Ok(current)
    }
}

#[cfg(windows)]
pub(crate) fn prepare_legacy_base(file: &File) -> Result<String> {
    prepare_legacy_state(crate::settings::legacy_caretaker_state(file)?)
}

#[cfg(windows)]
pub(crate) fn prepare_legacy_state(state: Value) -> Result<String> {
    // Legacy row fences are not native reservations or proof of settlement.
    let document = Document { state, ..Document::empty() };
    document.checked()?;
    journal::protect(&document)
}

pub(crate) struct Snapshot {
    pub(crate) revision: Option<String>,
    pub(crate) ledger: Ledger,
    pub(crate) pending_id: Option<String>,
}
impl Snapshot {
    pub(crate) fn plan_native_complete_v8(&self,accounts:&[crate::accounts::Summary],settings:&Value,server_now:i64,original:&crate::settings::daily_complete::Original)->Result<Option<Plan>>{
        if self.has_pending(){return Ok(None);}
        self.ledger.plan_native_complete_v8(accounts,settings,server_now,original)
    }
    pub(crate) fn plan_native315(&self,accounts:&[crate::accounts::Summary],settings:&Value,server_now:i64)
        ->Result<Option<Plan>> {
        if self.has_pending() {return Ok(None);}
        self.ledger.plan_native315(accounts,settings,server_now)
    }
    pub(crate) fn scheduler_wake190(&self,accounts:&[crate::accounts::Summary],settings:&Value)->Result<Option<i64>> {
        if self.has_pending() {return Ok(None);}
        self.ledger.scheduler_wake190(accounts,settings)
    }
    pub(crate) fn plan_native202(&self,accounts:&[crate::accounts::Summary],settings:&Value,server_now:i64)
        ->Result<Option<Plan>> {
        if self.has_pending() {return Ok(None);}
        self.ledger.plan_native202(accounts,settings,server_now)
    }
    pub(crate) fn is_enabled(&self) -> bool {
        self.ledger.value()["enabled"] == true
    }
    pub(crate) fn has_pending(&self) -> bool {
        self.pending_id.is_some()
    }
    /// This estimates a wakeup only; planning still requires fresh native time.
    pub(crate) fn maintenance_wake(
        &self,
        accounts: &[crate::accounts::Summary],
        settings: &Value,
    ) -> Result<Option<i64>> {
        if self.has_pending() {
            return Ok(None);
        }
        self.ledger.maintenance_wake(accounts, settings)
    }
    pub(crate) fn plan(
        &self,
        accounts: &[crate::accounts::Summary],
        settings: &Value,
        server_now: i64,
    ) -> Result<Option<Plan>> {
        if self.pending_id.is_some() {
            return Ok(None);
        }
        self.ledger.plan(accounts, settings, server_now)
    }
}
pub(crate) struct Reservation {
    id: String,
    revision: String,
    pending_digest: String,
    owner: Arc<()>,
    execution_bound: Mutex<bool>,
}
impl Reservation {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }
}
#[derive(Clone)]
pub(crate) struct Store {
    path: PathBuf,
    owner: Arc<()>,
    verified: Arc<Mutex<Option<journal::Verified>>>,
}
#[path = "runtime_execution.rs"]
pub(crate) mod execution;
#[path = "runtime_journal.rs"]
mod journal;
#[path = "runtime_history.rs"]
pub(crate) mod history;
#[path="runtime_migration_transfer.rs"]
pub(crate) mod migration_transfer;
#[path = "runtime_read_recovery.rs"]
pub(crate) mod recovery;
#[path = "runtime_legacy_reconcile.rs"]
pub(crate) mod legacy_reconcile;

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Change {
    Enabled(bool),
    Reserve(Pending),
    Finish(Completion),
    FinishTracked {
        completion: Completion,
        settings_revision: String,
        read_receipts: std::collections::BTreeMap<String, String>,
    },
    ReadRecovered(recovery::Recovered),
    LegacyReconciled(legacy_reconcile::Resolved),
}
impl Change {
    fn apply(&self, before: &Document) -> Result<Document> {
        #[cfg(all(test,windows))]
        let _deep_change_apply=crate::transport::arena235::cost235_test("care.change-apply");
        before.checked()?;
        let mut next = before.clone();
        // Prior settlements remain in immutable journal events, not in the current state.
        next.history.clear();
        match self {
            Self::Enabled(enabled) => next.state["enabled"] = json!(enabled),
            Self::Reserve(pending) => {
                if before.pending.is_some()
                    || pending.before != before.state
                    || uuid::Uuid::parse_str(&pending.id).is_err()
                {
                    return Err(error());
                }
                let (ledger, plan) = pending.plan()?;
                next.state = ledger.reserve(&plan)?.value().clone();
                next.pending = Some(pending.clone());
            }
            Self::Finish(completion) | Self::FinishTracked { completion, .. } => {
                let pending = before.pending.as_ref().ok_or_else(error)?;
                let (_, plan) = pending.plan()?;
                next.state = completion.apply(&before.checked()?, &plan)?.value().clone();
                next.settled = Some(Settled {
                    pending: pending.clone(),
                    completion: completion.clone(),
                    after: next.state.clone(),
                });
                next.pending = None;
                if let Self::FinishTracked {
                    settings_revision,
                    read_receipts,
                    ..
                } = self
                {
                    recovery::add_cases(
                        &mut next,
                        pending,
                        completion,
                        settings_revision,
                        read_receipts,
                    )?;
                }
            }
            Self::ReadRecovered(proof) => {
                proof.apply(&mut next)?;
            }
            Self::LegacyReconciled(proof) => {
                proof.apply(&mut next)?;
            }
        }
        next.checked()?;
        Ok(next)
    }
}
impl Store {
    pub(crate) fn new(path: PathBuf) -> Result<Self> {
        if path.file_name().and_then(|v| v.to_str()) != Some("caretaker.protected") {
            return Err(error());
        }
        Ok(Self {
            path,
            owner: Arc::new(()),
            verified: Arc::new(Mutex::new(None)),
        })
    }
    /// The coordinator holds this separately from the lock for individual journal writes.
    pub(crate) fn acquire_owner(&self) -> Result<File> {
        let _transfer = crate::migration::generation::write_lease(&self.path)?;
        let path = self.path.with_file_name(OWNER_LOCK);
        no_redirect(&path).map_err(|_| error())?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0x1 | 0x2);
        }
        let lock = options.open(path).map_err(|_| error())?;
        lock.try_lock_exclusive()
            .map_err(|_| "同一资料目录的全天托管已由另一个程序占用".to_owned())?;
        let _transfer_after_lock = crate::migration::generation::write_lease(&self.path)?;
        Ok(lock)
    }
    fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        #[cfg(all(test,windows))]
        let _deep_original_read=crate::transport::arena235::cost235_test("care.store.original-read");
        no_redirect(&self.path).map_err(|_| error())?;
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(error()),
        };
        if !file.metadata().map_err(|_| error())?.is_file() {
            return Err(error());
        }
        let mut raw = Zeroizing::new(Vec::new());
        file.take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| error())?;
        if raw.len() > MAX_BYTES {
            return Err(error());
        }
        Ok(Some(raw))
    }
    fn decode(raw: Option<&[u8]>) -> Result<Document> {
        #[cfg(all(test,windows))]
        let _deep_original_decode=crate::transport::arena235::cost235_test("care.store.original-decode");
        let Some(raw) = raw else {
            return Ok(Document::empty());
        };
        let encoded = std::str::from_utf8(raw).map_err(|_| error())?;
        let plain = crate::credentials::unprotect(encoded).map_err(|_| error())?;
        let document: Document = serde_json::from_slice(&plain).map_err(|cause| {
            #[cfg(test)]
            eprintln!("[caretaker-decode] {cause}");
            let _ = cause;
            error()
        })?;
        // New recovery results exist only in events, never in the immutable base.
        if !document.read_checks.is_empty() || !document.legacy_releases.is_empty() {
            return Err(error());
        }
        Ok(document)
    }
    pub(crate) fn snapshot(&self) -> Result<Snapshot> {
        #[cfg(all(test,windows))]
        let _deep_store_snapshot=crate::transport::arena235::cost235_test("care.store.snapshot");
        let loaded = journal::load(self)?;
        let document = loaded.document;
        Ok(Snapshot {
            ledger: document.checked()?,
            revision: loaded.revision,
            pending_id: document.pending.as_ref().map(|v| v.id.clone()),
        })
    }

    pub(crate) fn probe_update(&self) -> Result<()> {
        let path = self.path.with_file_name("caretaker-events.sqlite3");
        no_redirect(&path).map_err(|_| error())?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let _database = match options.open(&path) {
            Ok(mut file) => {
                // A read-only WAL connection could still update shared-memory marks.
                let mut header = [0; 20];
                if !file.metadata().map_err(|_| error())?.is_file()
                    || file.read_exact(&mut header).is_err()
                    || &header[..16] != b"SQLite format 3\0"
                    || header[18..20] != [1, 1]
                {
                    return Err(error());
                }
                Some(file)
            }
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(error()),
        };
        // Reuse complete, read-only replay, never the recovery opener.
        journal::visit_history(self, &mut |_| Ok(()))?
            .document
            .checked()?;
        Ok(())
    }

    fn update(
        &self,
        expected: Option<&str>,
        edit: impl FnOnce(&Document) -> Result<Change>,
    ) -> Result<Snapshot> {
        self.update_guarded(expected, edit, None)
    }
    fn update_guarded(
        &self,
        expected: Option<&str>,
        edit: impl FnOnce(&Document) -> Result<Change>,
        live_guard: Option<&dyn Fn() -> Result<()>>,
    ) -> Result<Snapshot> {
        let _transfer = crate::migration::generation::write_lease(&self.path)?;
        no_redirect(&self.path).map_err(|_| error())?;
        let parent = self
            .path
            .parent()
            .filter(|v| !v.as_os_str().is_empty())
            .ok_or_else(error)?;
        fs::create_dir_all(parent).map_err(|_| error())?;
        let lock_path = self.path.with_extension("lock");
        no_redirect(&lock_path).map_err(|_| error())?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|_| error())?;
        lock.try_lock_exclusive()
            .map_err(|_| "托管运行记录正由其他窗口保存".to_string())?;
        let _transfer_after_lock = crate::migration::generation::write_lease(&self.path)?;
        let loaded = journal::load(self)?;
        if loaded.revision.as_deref() != expected {
            return Err("托管运行记录已变化，未重复预约".into());
        }
        let change = edit(&loaded.document)?;
        let committed = journal::append_guarded(self, loaded, change, live_guard)?;
        let document = committed.document;
        Ok(Snapshot {
            ledger: document.checked()?,
            revision: committed.revision,
            pending_id: document.pending.map(|v| v.id),
        })
    }
    pub(crate) fn set_enabled(&self, expected: Option<&str>, enabled: bool) -> Result<Snapshot> {
        self.update(expected, |document| {
            let _ = document;
            Ok(Change::Enabled(enabled))
        })
    }
    pub(crate) fn reserve(&self, expected: Option<&str>, plan: &Plan) -> Result<Reservation> {
        self.reserve_guarded(expected, plan, None)
    }
    pub(crate) fn reserve_selected(
        &self,
        expected: Option<&str>,
        plan: &Plan,
        accounts: &crate::accounts::BatchSelection,
    ) -> Result<Reservation> {
        self.reserve_selected_guarded(expected, plan, accounts, &|| Ok(()))
    }
    pub(crate) fn reserve_selected_guarded(
        &self,
        expected: Option<&str>,
        plan: &Plan,
        accounts: &crate::accounts::BatchSelection,
        extra: &dyn Fn() -> Result<()>,
    ) -> Result<Reservation> {
        let check = || {
            accounts.recheck().map_err(|error| error.to_string())?;
            extra()
        };
        check()?;
        self.reserve_guarded(expected, plan, Some(&check))
    }
    fn reserve_guarded(
        &self,
        expected: Option<&str>,
        plan: &Plan,
        live_guard: Option<&dyn Fn() -> Result<()>>,
    ) -> Result<Reservation> {
        let id = uuid::Uuid::new_v4().to_string();
        let mut pending_digest = String::new();
        let snapshot = self.update_guarded(expected, |document| {
            if document.pending.is_some() {
                return Err("托管仍有未结束批次，未重复预约".into());
            }
            let current = document.checked()?;
            current.reserve(plan)?;
            let pending = Pending {
                id: id.clone(),
                before: document.state.clone(),
                witness: plan.witness()?.clone(),
            };
            pending_digest = pending.digest()?;
            Ok(Change::Reserve(pending))
        }, live_guard)?;
        Ok(Reservation {
            id,
            revision: snapshot.revision.ok_or_else(error)?,
            pending_digest,
            owner: self.owner.clone(),
            execution_bound: Mutex::new(false),
        })
    }
    pub(in crate::care) fn finish(
        &self,
        expected: Option<&str>,
        reservation: &Reservation,
        completion: Completion,
    ) -> Result<Snapshot> {
        if !Arc::ptr_eq(&self.owner, &reservation.owner) {
            return Err(error());
        }
        self.update(expected, |document| {
            let pending = document.pending.as_ref().ok_or_else(error)?;
            if pending.id != reservation.id || pending.digest()? != reservation.pending_digest {
                return Err("托管结算的原批次已变化".into());
            }
            Ok(Change::Finish(completion))
        })
    }
    pub(in crate::care) fn finish_tracked(
        &self,
        expected: Option<&str>,
        reservation: &Reservation,
        completion: Completion,
        settings_revision: &str,
    ) -> Result<Snapshot> {
        if !Arc::ptr_eq(&self.owner, &reservation.owner) {
            return Err(error());
        }
        let read_receipts = recovery::receipt_digests(self, reservation, &completion)?;
        self.update(expected, |document| {
            let pending = document.pending.as_ref().ok_or_else(error)?;
            if pending.id != reservation.id || pending.digest()? != reservation.pending_digest {
                return Err(error());
            }
            Ok(Change::FinishTracked {
                completion,
                settings_revision: settings_revision.into(),
                read_receipts,
            })
        })
    }
}

#[cfg(all(test, windows))]
#[path = "runtime_store_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "timer_reservation_tests.rs"]
mod timer_reservation_tests;
