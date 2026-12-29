use super::*;
use crate::{accounts, history, migration::generation};
use std::io::ErrorKind;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Workspace {
    root: PathBuf,
    folder: PathBuf,
    accounts: Option<String>,
    history: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    automation: Option<Automation>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Automation {
    scheduler: Option<String>,
    caretaker_base: Option<String>,
    caretaker_journal: Option<String>,
    caretaker_anchor: Option<String>,
    transfer_lineage: Option<String>,
    transfer_pause: Option<String>,
    transfer_checkpoint: Option<String>,
    generation_pointer: Option<String>,
}

fn changed() -> String {
    "更新期间原数据目录、账号或执行历史已变化，未确认替换".into()
}

fn automation_changed() -> String {
    "更新期间托管、定时或换机状态已变化，未确认替换".into()
}

fn optional_hash(path: &Path) -> Result<Option<String>> {
    no_redirect(path)?;
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => hash(path).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(changed()),
    }
}

fn history_path(folder: &Path) -> Result<PathBuf> {
    let leaf = history::migration::LEAF;
    for suffix in ["-journal", "-wal", "-shm"] {
        let path = folder.join(format!("{leaf}{suffix}"));
        if !matches!(fs::symlink_metadata(&path), Err(err) if err.kind() == ErrorKind::NotFound) {
            return Err("执行历史仍有 SQLite 日志，请关闭写入后再更新".into());
        }
    }
    Ok(folder.join(leaf))
}

const CARE_BASE: &str = "caretaker.protected";
const CARE_JOURNAL: &str = "caretaker-events.sqlite3";
const SCHEDULER: &str = "scheduler-v1.json";

impl Automation {
    fn capture(root: &Path, folder: &Path) -> Result<Self> {
        #[cfg(windows)]
        crate::legacy_attach::require_ready(root)?;
        for suffix in ["-journal", "-wal", "-shm"] {
            let path = folder.join(format!("{CARE_JOURNAL}{suffix}"));
            if !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == ErrorKind::NotFound) {
                return Err("托管记录仍有 SQLite 日志，请关闭写入后再更新".into());
            }
        }
        let root_revision = |name| -> Result<Option<String>> {
            Ok(generation::read_small(&root.join(name))?.map(|raw| format!("{:x}", Sha256::digest(&*raw))))
        };
        Ok(Self {
            scheduler: optional_hash(&folder.join(SCHEDULER))?,
            caretaker_base: optional_hash(&folder.join(CARE_BASE))?,
            caretaker_journal: optional_hash(&folder.join(CARE_JOURNAL))?,
            caretaker_anchor: optional_hash(&folder.join("caretaker-journal.protected"))?,
            transfer_lineage: optional_hash(&folder.join("transfer-lineage-v1.protected"))?,
            transfer_pause: root_revision("transfer-source-hold.protected")?,
            transfer_checkpoint: root_revision("transfer-checkpoint.protected")?,
            generation_pointer: generation::pointer_revision(root)?,
        })
    }

    fn probe(&self, root: &Path, folder: &Path) -> Result<()> {
        let scheduler = crate::scheduler::Store::new(folder.join(SCHEDULER));
        if scheduler.probe_update()? != self.scheduler {
            return Err(automation_changed());
        }
        crate::care::runtime_store::Store::new(folder.join(CARE_BASE))?.probe_update()?;
        generation::source_hold(root)?;
        Ok(())
    }
}

impl Workspace {
    #[cfg(all(test, windows))]
    pub(super) fn capture(root: &Path, settings: &serde_json::Value) -> Result<Self> {
        Self::capture_inner(root, settings, false)
    }

    pub(super) fn capture_with_automation(root: &Path, settings: &serde_json::Value) -> Result<Self> {
        Self::capture_inner(root, settings, true)
    }

    pub(super) fn has_automation(&self) -> bool {
        self.automation.is_some()
    }

    fn capture_inner(root: &Path, settings: &serde_json::Value, with_automation: bool) -> Result<Self> {
        let root = std::path::absolute(root).map_err(|_| changed())?;
        no_redirect(&root)?;
        let folder = generation::folder(&root)?;
        let settings = settings["settingsPath"].as_str().ok_or_else(changed)?;
        if Path::new(settings).parent() != Some(folder.as_path()) || !folder.is_dir() {
            return Err(changed());
        }
        let accounts = optional_hash(&folder.join("accounts-v1.json"))?;
        let history = optional_hash(&history_path(&folder)?)?;
        let automation = with_automation
            .then(|| Automation::capture(&root, &folder))
            .transpose()?;
        if generation::folder(&root)? != folder {
            return Err(changed());
        }
        Ok(Self { root, folder, accounts, history, automation })
    }

    pub(super) fn current(&self, settings: &serde_json::Value) -> Result<()> {
        let observed = Self::capture_inner(&self.root, settings, self.has_automation())?;
        if observed.root != self.root || observed.folder != self.folder
            || observed.accounts != self.accounts || observed.history != self.history {
            return Err(changed());
        }
        if observed.automation != self.automation {
            return Err(automation_changed());
        }
        Ok(())
    }

    pub(super) fn probe(&self, settings: &serde_json::Value) -> Result<()> {
        self.current(settings)?;
        let accounts = accounts::Store::new(self.folder.join("accounts-v1.json"));
        if accounts.probe_update().map_err(|err| err.to_string())? != self.accounts {
            return Err(changed());
        }
        history::migration::validate_update_history(&history_path(&self.folder)?)?;
        let source = match &settings["source"] {
            serde_json::Value::Null => self.folder.as_path(),
            serde_json::Value::String(path) => Path::new(path),
            _ => return Err(changed()),
        };
        let journal = source.join("diamond_spending.sqlite3");
        if !journal.is_absolute() || settings["journalPath"].as_str().map(Path::new) != Some(journal.as_path()) {
            return Err(changed());
        }
        crate::settings::Store::guildboss_update_source_current(settings)?;
        crate::migration_lineage::probe_update_journals(&self.folder, &journal)?;
        if let Some(automation) = &self.automation {
            automation.probe(&self.root, &self.folder)?;
        }
        crate::settings::Store::guildboss_update_source_current(settings)?;
        self.current(settings)
    }
}

#[cfg(all(test, windows))]
#[test]
fn updater_workspace_automation_reads_existing_fences_without_mutating_them() {
    use crate::{care::runtime_store, scheduler};
    use serde_json::json;
    const AT: i64 = 1_800_000_000;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let settings = crate::settings::Store::new(root.join("settings-v1.protected"));
    settings.create_local_workspace(None).unwrap();

    let scheduler_path = root.join(SCHEDULER);
    let scheduler = scheduler::Store::new(scheduler_path.clone());
    let plan = scheduler.save(None, scheduler::Edit {
        id: None,
        name: "Rollback fixture".into(),
        enabled: true,
        mode: "daily".into(),
        time: "08:00".into(),
        interval_min: 120,
        days: (0..7).collect(),
        tasks: vec!["sign".into()],
        account_ids: vec!["saved-role".into()],
        timezone_offset_seconds: 28800,
        catch_up: true,
    }, AT).unwrap();
    scheduler.reserve(
        plan.revision.as_deref(),
        &plan.rows[0].id,
        vec![scheduler::Target {
            account_id: "saved-role".into(),
            rid: 7122,
            server_id: "ns_300".into(),
        }],
        AT,
        true,
    ).unwrap();

    let base = root.join(CARE_BASE);
    let runtime = runtime_store::Store::new(base.clone()).unwrap();
    let identity = crate::spending::identity("rollback-fixture", "gjx", 7122, "ns_300").unwrap();
    let state = json!({"schema": 1, "enabled": false, "roles": {
        (&identity): {"daily_blocked": {"sign": "unknown"}, "daily_day": "2027-01-15"}
    }});
    fs::write(&base, runtime_store::prepare_legacy_state(state).unwrap()).unwrap();
    let caretaker = runtime.snapshot().unwrap();
    runtime.set_enabled(caretaker.revision.as_deref(), true).unwrap();
    {
        let lease = generation::Exclusive::acquire(root).unwrap();
        generation::set_source_hold(&lease).unwrap();
    }

    let source = settings.guildboss_update_source().unwrap();
    let workspace = Workspace::capture_with_automation(root, &source).unwrap();
    let old = Workspace::capture(root, &source).unwrap();
    assert!(workspace.has_automation());
    assert!(serde_json::to_value(&old).unwrap().get("automation").is_none());
    let anchor = root.join("caretaker-journal.protected");
    let paths = [scheduler_path, base, root.join(CARE_JOURNAL), anchor, root.join("transfer-source-hold.protected")];
    let before = paths.each_ref().map(|path| fs::read(path).unwrap());
    let folders_before = fs::read_dir(root).unwrap().map(|entry| entry.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();
    workspace.probe(&source).unwrap();
    assert_eq!(paths.each_ref().map(|path| fs::read(path).unwrap()), before);
    assert_eq!(fs::read_dir(root).unwrap().map(|entry| entry.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>(), folders_before);
    assert_eq!(scheduler.snapshot(AT).unwrap().rows[0].dispatch_state, "reserved");
    assert!(runtime.snapshot().unwrap().is_enabled());
    assert!(generation::source_hold(root).unwrap());

    fs::write(&paths[0], b"not a scheduler document").unwrap();
    assert!(workspace.current(&source).is_err());
    assert!(Workspace::capture_with_automation(root, &source).unwrap().probe(&source).is_err());
    old.probe(&source).unwrap();
    fs::write(&paths[0], &before[0]).unwrap();

    fs::write(&paths[3], b"not a protected caretaker anchor").unwrap();
    assert!(workspace.current(&source).is_err());
    assert!(Workspace::capture_with_automation(root, &source).unwrap().probe(&source).is_err());
    assert_eq!(fs::read(&paths[3]).unwrap(), b"not a protected caretaker anchor");
    fs::write(&paths[3], &before[3]).unwrap();
    workspace.probe(&source).unwrap();

    let sidecar = root.join(format!("{CARE_JOURNAL}-journal"));
    fs::write(&sidecar, b"unrecovered original transaction").unwrap();
    assert!(workspace.probe(&source).is_err());
    assert_eq!(fs::read(sidecar).unwrap(), b"unrecovered original transaction");
}

#[cfg(all(test, windows))]
#[test]
fn updater_workspace_probe_refuses_changed_active_generation_with_old_files_intact() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let settings = root.join("settings-v1.protected");
    let original = crate::settings::Store::new(settings.clone());
    original.create_local_workspace(None).unwrap();
    let source = original.guildboss_update_source().unwrap();
    let bound = Workspace::capture(root, &source).unwrap();
    let bytes = fs::read(&settings).unwrap();
    bound.probe(&source).unwrap();
    {
        let lease = generation::Exclusive::acquire(root).unwrap();
        let next = generation::Staged::new(&lease).unwrap();
        next.write("data/settings-v1.protected", &bytes).unwrap();
        next.commit(vec![], || Ok(())).unwrap();
    }
    assert_ne!(generation::folder(root).unwrap(), root);
    assert_eq!(fs::read(settings).unwrap(), bytes);
    assert!(bound.current(&source).is_err());
    assert!(bound.probe(&source).is_err());
}

#[cfg(all(test, windows))]
#[test]
fn updater_workspace_probe_reads_existing_journals_under_replacement_lock() {
    use crate::{receipts, settings, spending};
    use rusqlite::Connection;
    const AT: i64 = 1_800_000_000;

    for wal in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let store = settings::Store::new(root.join("settings-v1.protected"));
        store.create_local_workspace(None).unwrap();
        let spending_path = store.legacy_source().unwrap().unwrap().join("diamond_spending.sqlite3");
        let gate = spending::Gate::new(&spending_path, "probe-fixture", "gjx", 7122, "ns_300", spending::Policy::default()).unwrap();
        let mut debit = gate.begin("dispatch", 30, 5000, AT, spending::Options::default()).unwrap();
        debit.mark_sent(AT).unwrap();
        debit.confirm(30, 0).unwrap();
        let reward_path = root.join("free-rewards-v1.sqlite3");
        let journal = receipts::Journal::new(&reward_path);
        let identity = spending::identity("probe-fixture", "gjx", 7122, "ns_300").unwrap();
        let mut receipt = journal.reserve(&identity, receipts::FreeAction::DailyGift, "probe-fixture",
            AT, &serde_json::json!({"status":0})).unwrap();
        receipt.cancel_unsent().unwrap();
        drop(receipt);

        let binding = store.guildboss_update_source().unwrap();
        let bound = Workspace::capture(root, &binding).unwrap();
        if wal {
            for path in [&spending_path, &reward_path] {
                Connection::open(path).unwrap().execute_batch("PRAGMA journal_mode=WAL").unwrap();
            }
        }
        {
            let guard = store.guildboss_replacement_guard().unwrap();
            let original = [&spending_path, &reward_path].map(|path| fs::read(path).unwrap());
            bound.probe(&binding).unwrap();
            guard.recheck().unwrap();
            assert_eq!([&spending_path, &reward_path].map(|path| fs::read(path).unwrap()), original);
        }

        let db = Connection::open(&spending_path).unwrap();
        db.execute("UPDATE entries SET income=-1", []).unwrap();
        let held = Connection::open(&reward_path).unwrap();
        held.execute_batch("BEGIN IMMEDIATE").unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(bound.probe(&binding).is_err());
        drop(held);
        drop(db);

        let db = Connection::open(&spending_path).unwrap();
        db.execute("UPDATE entries SET income=0", []).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let reward = Connection::open(&reward_path).unwrap();
        reward.execute("UPDATE free_reward_receipts SET after_json=after_json||' '", []).unwrap();
        reward.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(bound.probe(&binding).is_err());
    }
}
