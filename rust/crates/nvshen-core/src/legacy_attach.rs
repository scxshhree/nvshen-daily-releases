//! Attach old workspaces and caretaker records without moving the active data folder.
use crate::{
    accounts, care::runtime_store, credentials,
    migration::{generation, StoreLocks},
    settings::{self, legacy_caretaker_pin::Mark},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const MARKER: &str = "legacy-attach-pending-v1.protected";
const ACCOUNTS: &str = "accounts-v1.json";
const SETTINGS: &str = "settings-v1.protected";
const CARETAKER: &str = "caretaker.protected";
const DOC_BYTES: usize = 4 * 1024 * 1024;
const JOURNAL_BYTES: usize = 24 * 1024 * 1024;
const PENDING: &str = "旧版资料接入尚未完成，请重新打开程序后再继续运行";
const SAVED_ACCOUNTS: &str = "accounts_saved.json";
const INITIAL_ACCOUNTS: &str = "account_list.json";
const LEGACY_CONFIG: &str = "config.json";
const LEGACY_CARETAKER: &str = "unattended.json";
const LEGACY_CARETAKER_LOCK: &str = "unattended.lock";

#[derive(Serialize)]
pub struct Workspace {
    pub accounts: accounts::Snapshot,
    pub settings: settings::Snapshot,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Prepared {
    folder: PathBuf,
    accounts: String,
    settings: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settings_before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    caretaker: Option<String>,
}

fn storage() -> String {
    "旧版资料接入目录不可用或已变化".into()
}

fn regular(path: &Path) -> Result<bool, String> {
    accounts::no_redirect(path).map_err(|_| storage())?;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(storage()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(storage()),
    }
}

/// Start the picker beside the old installation on an in-place update.
pub fn installer_source_hint(root: &Path, executable: &Path) -> Option<PathBuf> {
    let directory = executable.parent()?;
    if !directory.is_absolute() || !root.is_absolute() {
        return None;
    }
    accounts::no_redirect(root).ok()?;
    let canonical = directory.canonicalize().ok()?;
    let root = match root.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            root.parent()?.canonicalize().ok()?.join(root.file_name()?)
        }
        Err(_) => return None,
    };
    if canonical.starts_with(&root) || root.starts_with(&canonical) {
        return None;
    }
    ["task_params.json", "gui_state.json"].iter()
        .any(|name| matches!(regular(&directory.join(name)), Ok(true)))
        .then(|| directory.to_owned())
}

pub fn require_ready(root: &Path) -> Result<(), String> {
    match fs::symlink_metadata(root.join(MARKER)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(PENDING.into()),
        Err(_) => Err(storage()),
    }
}

fn read(path: &Path, limit: usize) -> Result<Zeroizing<String>, String> {
    if !regular(path)? {
        return Err(storage());
    }
    read_pinned(&File::open(path).map_err(|_| storage())?, limit)
}

fn read_pinned(file: &File, limit: usize) -> Result<Zeroizing<String>, String> {
    let mut raw = Zeroizing::new(String::new());
    file.take((limit + 1) as u64).read_to_string(&mut raw).map_err(|_| storage())?;
    if raw.is_empty() || raw.len() > limit {
        return Err(storage());
    }
    Ok(raw)
}

fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    accounts::no_redirect(path).map_err(|_| storage())?;
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(storage)?)
        .map_err(|_| storage())?;
    temporary.write_all(bytes).and_then(|_| temporary.as_file().sync_all()).map_err(|_| storage())?;
    Ok(temporary)
}

fn publish_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    generation::atomic_create(stage(path, bytes)?.path(), path)
}

fn pin_source(path: &Path) -> Result<(File, Option<File>), String> {
    accounts::no_redirect(path).map_err(|_| storage())?;
    let dir = OpenOptions::new().read(true).share_mode(0x1 | 0x2)
        .custom_flags(0x02000000).open(path).map_err(|_| storage())?;
    if !dir.metadata().map_err(|_| storage())?.is_dir() {
        return Err(storage());
    }
    let lock = path.join(LEGACY_CARETAKER_LOCK);
    let lock = if regular(&lock)? {
        let lock = OpenOptions::new().read(true).share_mode(0x1 | 0x2)
            .open(lock).map_err(|_| storage())?;
        FileExt::try_lock_shared(&lock)
            .map_err(|_| "旧版仍在使用数据目录，请先停止托管并退出旧程序".to_owned())?;
        Some(lock)
    } else {
        None
    };
    Ok((dir, lock))
}

fn pin_read_only(path: &Path) -> Result<Option<File>, String> {
    accounts::no_redirect(path).map_err(|_| storage())?;
    match OpenOptions::new().read(true).share_mode(1).open(path) {
        Ok(file) if file.metadata().map_err(|_| storage())?.is_file() => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(storage()),
    }
}

fn has_caretaker_journal(folder: &Path) -> Result<bool, String> {
    for leaf in [
        "caretaker-journal.protected",
        "caretaker-events.sqlite3",
        "caretaker-events.sqlite3-journal",
        "caretaker-events.sqlite3-wal",
        "caretaker-events.sqlite3-shm",
    ] {
        if regular(&folder.join(leaf))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn require_no_caretaker_journal(folder: &Path) -> Result<(), String> {
    if has_caretaker_journal(folder)? {
        return Err("此处已有新版托管记录，未覆盖现有资料".into());
    }
    Ok(())
}

fn caretaker_backfill_source(folder: &Path) -> Result<Option<PathBuf>, String> {
    let path = folder.join(SETTINGS);
    if !regular(&folder.join(ACCOUNTS))?
        || !regular(&path)?
        || regular(&folder.join(CARETAKER))?
        || has_caretaker_journal(folder)?
        || regular(&folder.join("settings_restore.pending.json"))?
    {
        return Ok(None);
    }
    settings::Store::new(path).legacy_source()
}

pub fn legacy_caretaker_available(root: &Path) -> Result<bool, String> {
    require_ready(root)?;
    if generation::source_hold(root)? {
        return Ok(false);
    }
    let folder = generation::folder(root)?;
    let Some(source) = caretaker_backfill_source(&folder)? else {
        return Ok(false);
    };
    Mark::backfill_available(&folder.join(SETTINGS), &source)
}

/// Backfill the untouched caretaker base of a previously attached workspace.
pub fn import_caretaker<G>(
    root: &Path, settings_revision: &str, account_revision: &str,
    authorize: impl FnOnce() -> Result<G, String>,
) -> Result<bool, String> {
    let _lease = generation::Exclusive::acquire(root)?;
    require_ready(root)?;
    if generation::source_hold(root)? {
        return Err("本机处于迁移暂停，未接入旧托管记录".into());
    }
    let folder = generation::folder(root)?.canonicalize().map_err(|_| storage())?;
    let _stores = StoreLocks::workspace(&folder)?;
    let account_path = folder.join(ACCOUNTS);
    let _accounts_pin = pin_read_only(&account_path)?.ok_or_else(storage)?;
    let current_accounts = accounts::Store::new(account_path).snapshot().map_err(|_| storage())?;
    if current_accounts.revision.as_deref() != Some(account_revision) {
        return Err("账号库已变化，请重新查看托管进度".into());
    }
    let path = folder.join(SETTINGS);
    let _settings_pin = pin_read_only(&path)?.ok_or_else(storage)?;
    let revision = settings::Store::new(path.clone()).snapshot()?.revision;
    if revision.as_deref() != Some(settings_revision) {
        return Err("设置已变化，请重新查看托管进度".into());
    }
    let source = caretaker_backfill_source(&folder)?
        .ok_or("没有可补导入的旧托管记录，现有资料未改变")?;
    let (_source_pin, lock_pin) = pin_source(&source)?;
    if lock_pin.is_none() {
        return Err("旧版托管记录缺少原锁，未补导入".into());
    }
    let pin = Mark::capture_backfill(path, &source)?;
    let state = pin.backfill_state()?;
    let enabled = state["enabled"] == true;
    let sealed = runtime_store::prepare_legacy_state(state)?;
    let _foreground = authorize()?;
    pin.current()?;
    require_no_caretaker_journal(&folder)?;
    publish_new(&folder.join(CARETAKER), sealed.as_bytes())?;
    Ok(enabled)
}

fn prepare(
    folder: &Path, source: &Path, accounts_file: Option<(&Path, bool)>, config: Option<&Path>,
    caretaker: Option<String>, expected_settings: Option<Option<&str>>,
) -> Result<Prepared, String> {
    require_empty_attach_target(folder)?;
    let settings_path = folder.join(SETTINGS);
    let original = if regular(&settings_path)? { Some(read(&settings_path, DOC_BYTES)?) } else { None };
    let settings_before = original.as_ref().map(|raw| revision(raw.as_bytes()));
    if expected_settings.is_some_and(|expected| expected != settings_before.as_deref()) {
        return Err("设置在选择旧版目录期间已变化，请重新读取后接入".into());
    }
    settings::Store::new(settings_path).first_attach_preferences(original.as_ref().map(|raw| raw.as_bytes()))?;
    let scratch = tempfile::Builder::new().prefix(".legacy-attach-draft-").tempdir_in(folder)
        .map_err(|_| storage())?;
    let account_path = scratch.path().join(ACCOUNTS);
    let settings_path = scratch.path().join(SETTINGS);
    accounts::Store::new(account_path.clone())
        .import_legacy_first_workspace(accounts_file, config).map_err(|error| error.to_string())?;
    let settings = settings::Store::new(settings_path.clone());
    settings.import_folder_preserving_first_attach_preferences(source, original.as_ref().map(|raw| raw.as_bytes()))?;
    if settings.legacy_source()?.as_deref() != Some(source) {
        return Err("所选目录须包含可接入账本来源的旧设置".into());
    }
    Ok(Prepared {
        folder: folder.to_owned(),
        accounts: read(&account_path, DOC_BYTES)?.to_string(),
        settings: read(&settings_path, DOC_BYTES)?.to_string(),
        settings_before,
        caretaker,
    })
}

fn save_marker(root: &Path, prepared: &Prepared) -> Result<(), String> {
    let raw = Zeroizing::new(serde_json::to_vec(prepared).map_err(|_| storage())?);
    let sealed = credentials::protect(&raw).map_err(|_| storage())?;
    if sealed.len() > JOURNAL_BYTES {
        return Err(storage());
    }
    publish_new(&root.join(MARKER), sealed.as_bytes())
}

fn revision(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

fn require_initial_settings(path: &Path, expected: Option<&str>) -> Result<Option<File>, String> {
    let original = pin_read_only(path)?;
    let raw = original.as_ref().map(|file| read_pinned(file, DOC_BYTES)).transpose()?;
    let actual = raw.as_ref().map(|bytes| revision(bytes.as_bytes()));
    if actual.as_deref() != expected {
        return Err("本机首接设置已变化，未覆盖现有文件".into());
    }
    settings::Store::new(path.to_owned()).first_attach_preferences(raw.as_ref().map(|data| data.as_bytes()))?;
    Ok(original)
}

fn require_empty_attach_target(folder: &Path) -> Result<(), String> {
    for leaf in [ACCOUNTS, "settings_restore.pending.json", CARETAKER] {
        if regular(&folder.join(leaf))? {
            return Err("此处已有新版账号、设置恢复或托管记录，未覆盖现有资料".into());
        }
    }
    require_no_caretaker_journal(folder)
}

fn finish(root: &Path, folder: &Path, prepared: Prepared) -> Result<Workspace, String> {
    if prepared.folder != folder {
        return Err(PENDING.into());
    }
    let _folder_pin = OpenOptions::new().read(true).share_mode(0x1 | 0x2)
        .custom_flags(0x02000000).open(folder).map_err(|_| storage())?;
    let has_caretaker = prepared.caretaker.is_some();
    require_no_caretaker_journal(folder)?;
    if regular(&folder.join("settings_restore.pending.json"))?
        || (!has_caretaker && regular(&folder.join(CARETAKER))?) {
        return Err("接入期间已有新版设置恢复或托管记录，未覆盖现有资料".into());
    }
    let settings_path = folder.join(SETTINGS);
    let mut replace_settings = None;
    let destinations = [
        (ACCOUNTS, Some(prepared.accounts)),
        (SETTINGS, Some(prepared.settings)),
        (CARETAKER, prepared.caretaker),
    ];
    let mut missing = Vec::new();
    let mut retained = Vec::new();
    for (leaf, expected) in destinations {
        let Some(expected) = expected else { continue };
        if expected.is_empty() || expected.len() > DOC_BYTES {
            return Err(PENDING.into());
        }
        let path = folder.join(leaf);
        let pin = pin_read_only(&path)?;
        let current = pin.as_ref().map(|file| read_pinned(file, DOC_BYTES)).transpose()?;
        if current.as_ref().is_some_and(|current| current.as_str() == expected) {
            retained.extend(pin);
            continue;
        }
        if leaf == SETTINGS && prepared.settings_before.is_some() {
            let original = require_initial_settings(&path, prepared.settings_before.as_deref())?.ok_or_else(storage)?;
            replace_settings = Some((stage(&path, expected.as_bytes())?, original));
        } else if current.is_none() {
            missing.push((path, expected));
        } else {
            return Err("接入期间已有新版资料写入，未覆盖现有文件".into());
        }
    }
    if let Some((staged, original)) = replace_settings {
        drop(original);
        // The workspace locks exclude other writers. A same-volume write-through
        // replacement leaves the protected marker recoverable on either side.
        generation::atomic_replace(staged.path(), &settings_path)?;
    }
    for (path, expected) in missing {
        publish_new(&path, expected.as_bytes())?;
    }
    let accounts = accounts::Store::new(folder.join(ACCOUNTS)).snapshot().map_err(|_| storage())?;
    let settings = settings::Store::new(folder.join(SETTINGS)).snapshot()?;
    if has_caretaker {
        runtime_store::Store::new(folder.join(CARETAKER))?.snapshot()?;
    }
    fs::remove_file(root.join(MARKER)).map_err(|_| storage())?;
    Ok(Workspace { accounts, settings })
}

pub fn attach<G>(
    root: &Path, source: &Path, authorize: impl FnOnce() -> Result<G, String>,
) -> Result<Workspace, String> {
    attach_inner(root, source, None, authorize)
}

pub fn attach_at_revision<G>(
    root: &Path, source: &Path, settings_revision: Option<&str>, authorize: impl FnOnce() -> Result<G, String>,
) -> Result<Workspace, String> {
    attach_inner(root, source, Some(settings_revision), authorize)
}

fn attach_inner<G>(
    root: &Path, source: &Path, settings_revision: Option<Option<&str>>, authorize: impl FnOnce() -> Result<G, String>,
) -> Result<Workspace, String> {
    let _lease = generation::Exclusive::acquire(root)?;
    require_ready(root)?;
    if generation::source_hold(root)? {
        return Err("本机处于迁移暂停，未开始接入旧资料".into());
    }
    let folder = generation::folder(root)?.canonicalize().map_err(|_| storage())?;
    accounts::no_redirect(source).map_err(|_| storage())?;
    let source = source.canonicalize().map_err(|_| "旧版目录不可用")?;
    if source.starts_with(&folder) || folder.starts_with(&source) {
        return Err("请选择独立的旧版数据目录".into());
    }
    let (_source, source_lock) = pin_source(&source)?;
    let caretaker_path = source.join(LEGACY_CARETAKER);
    let caretaker_pin = pin_read_only(&caretaker_path)?;
    if caretaker_pin.is_some() && source_lock.is_none() {
        return Err("旧版托管记录缺少原锁，请选择完整的旧版数据目录".into());
    }
    let caretaker = caretaker_pin.as_ref().map(runtime_store::prepare_legacy_base).transpose()?;
    let saved = source.join(SAVED_ACCOUNTS);
    let initial = source.join(INITIAL_ACCOUNTS);
    let saved_pin = pin_read_only(&saved)?;
    let initial_pin = if saved_pin.is_none() { pin_read_only(&initial)? } else { None };
    let account_file = if saved_pin.is_some() {
        Some((saved.as_path(), false))
    } else {
        initial_pin.as_ref().map(|_| (initial.as_path(), true))
    };
    let config_path = source.join(LEGACY_CONFIG);
    let config_pin = pin_read_only(&config_path)?;
    // The settings import prepares temporary documents; hold its inputs through publication.
    let settings_pins = settings::legacy_import_files().map(|name| {
        let path = source.join(name);
        pin_read_only(&path).map(|pin| (path, pin))
    }).collect::<Result<Vec<_>, _>>()?;
    let _stores = StoreLocks::workspace(&folder)?;
    let reward = settings::Store::new(folder.join(SETTINGS)).reward_replacement_fence()?;
    let prepared = prepare(
        &folder, &source, account_file, config_pin.as_ref().map(|_| config_path.as_path()),
        caretaker, settings_revision,
    )?;
    let ledger = source.join("diamond_spending.sqlite3");
    let ledger_pin = pin_read_only(&ledger)?;
    crate::diamond_ledger::validate_original(&ledger)?;
    let _foreground = authorize()?;
    if (saved_pin.is_none() && regular(&saved)?) || (account_file.is_none() && regular(&initial)?)
        || (config_pin.is_none() && regular(&config_path)?)
        || (ledger_pin.is_none() && regular(&ledger)?)
        || (caretaker_pin.is_none() && regular(&caretaker_path)?)
        || (source_lock.is_none() && regular(&source.join(LEGACY_CARETAKER_LOCK))?)
    {
        return Err("旧版资料在接入时已变化，请重试".into());
    }
    for (path, pin) in &settings_pins {
        if pin.is_none() && regular(path)? {
            return Err("旧版设置在接入时已变化，请重试".into());
        }
    }
    if let Some(reward) = &reward {
        reward.recheck()?;
    }
    require_empty_attach_target(&folder)?;
    let original = require_initial_settings(&folder.join(SETTINGS), prepared.settings_before.as_deref())?;
    save_marker(root, &prepared)?;
    drop(original);
    finish(root, &folder, prepared)
}

pub fn recover(root: &Path) -> Result<(), String> {
    let marker = root.join(MARKER);
    if !regular(&marker)? {
        return Ok(());
    }
    let _lease = generation::Exclusive::acquire(root)?;
    if !regular(&marker)? {
        return Ok(());
    }
    let folder = generation::folder(root)?.canonicalize().map_err(|_| storage())?;
    let _stores = StoreLocks::workspace(&folder)?;
    let sealed = read(&marker, JOURNAL_BYTES)?;
    let plain = credentials::unprotect(sealed.as_str()).map_err(|_| PENDING)?;
    let prepared = serde_json::from_slice(&plain).map_err(|_| PENDING)?;
    finish(root, &folder, prepared).map(|_| ())
}

#[cfg(test)]
mod first_attach_preferences_tests {
    use super::*;
    use serde_json::json;

    fn fixture(base: &Path) -> (PathBuf, PathBuf) {
        let source = base.join("legacy");
        let target = base.join("target");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(source.join(SAVED_ACCOUNTS), br#"[{"account":"legacy-fixture","password":"synthetic",
            "channel":"gjx","primary_role":{"rid":7,"srv_id":"ns_300","name":"Synthetic"}}]"#).unwrap();
        fs::write(source.join("task_params.json"), br#"{"sign":{"dry_run":true}}"#).unwrap();
        fs::write(source.join("gui_state.json"), br#"{"checked":["sign"],"account":"old fixture"}"#).unwrap();
        fs::write(source.join("desktop_settings.json"), br#"{"schema":1,"close_to_tray":true,"prevent_sleep":false,"future":{"keep":true}}"#).unwrap();
        fs::write(source.join("app_update_settings.json"), br#"{"source":"synthetic","enabled":false}"#).unwrap();
        (source.canonicalize().unwrap(), target.canonicalize().unwrap())
    }

    fn save_density(store: &settings::Store) -> settings::Snapshot {
        let blank = store.snapshot().unwrap();
        store.save_workspace(
            blank.revision.as_deref(), settings::Workspace { dense: false, auto_reconnect: false, full_approval: false }, blank.selected,
        ).unwrap()
    }

    #[test]
    fn first_attach_preferences_preserves_local_switches_and_imports_original_tasks_and_account() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target) = fixture(temp.path());
        let store = settings::Store::new(target.join(SETTINGS));
        assert!(store.snapshot().unwrap().first_legacy_attach);
        let current = save_density(&store);
        let desktop = settings::desktop::Options { close_to_tray: false, prevent_sleep: true };
        let desktop_revision = store.save_desktop_preferences(current.revision.as_deref(), desktop).unwrap();
        let update = store.save_update_download_preference(desktop_revision.revision.as_deref(), true).unwrap();
        let login = store.save_last_login_name(update.revision.as_deref(), "local fixture").unwrap();
        assert!(login.first_legacy_attach);
        let files = [SAVED_ACCOUNTS, "task_params.json", "gui_state.json", "desktop_settings.json", "app_update_settings.json"]
            .map(|name| source.join(name));
        let old_bytes = files.each_ref().map(|path| fs::read(path).unwrap());
        let initial = fs::read(target.join(SETTINGS)).unwrap();
        assert!(attach_at_revision(&target, &source, current.revision.as_deref(), || Ok(())).is_err());
        assert_eq!(fs::read(target.join(SETTINGS)).unwrap(), initial);
        let imported = attach_at_revision(&target, &source, login.revision.as_deref(), || Ok(())).unwrap();
        assert!(!imported.settings.first_legacy_attach);
        assert_eq!(imported.settings.task_source, Some(settings::TaskSource::Legacy));
        assert_eq!(imported.settings.workspace, login.workspace);
        assert_eq!(imported.settings.last_login_name.as_deref(), Some("local fixture"));
        assert_eq!(imported.settings.selected, vec!["sign".to_owned()]);
        assert_eq!(imported.settings.params["sign"]["dry_run"], true);
        assert_eq!(imported.accounts.accounts[0].primary_role.as_ref().unwrap().rid, 7);
        assert_eq!(store.desktop_preferences().unwrap().options, desktop);
        assert!(store.update_download_preference().unwrap().optional_auto_download);
        assert_eq!(files.each_ref().map(|path| fs::read(path).unwrap()), old_bytes);
        assert!(require_ready(&target).is_ok());
    }

    #[test]
    fn first_attach_preferences_blocks_operational_settings_and_existing_accounts_or_caretaker() {
        for existing in ["selection", "task", "discovery", "account", "caretaker"] {
            let temp = tempfile::tempdir().unwrap();
            let (source, target) = fixture(temp.path());
            let store = settings::Store::new(target.join(SETTINGS));
            let start = save_density(&store);
            let revision = start.revision.as_deref();
            let snapshot = match existing {
                "selection" => store.save_workspace(revision, start.workspace, vec!["sign".into()]).unwrap(),
                "task" => store.save_task(revision, "sign", json!({"dry_run":true})).unwrap(),
                "discovery" => store.save_activity_discovery_enabled(revision, false).unwrap(),
                "account" | "caretaker" => {
                    fs::write(target.join(if existing == "account" { ACCOUNTS } else { CARETAKER }), b"existing").unwrap();
                    start
                }
                _ => unreachable!(),
            };
            assert_eq!(snapshot.first_legacy_attach, matches!(existing, "account" | "caretaker"));
            let initial = fs::read(target.join(SETTINGS)).unwrap();
            assert!(attach_at_revision(&target, &source, snapshot.revision.as_deref(), || Ok(())).is_err(), "{existing}");
            assert_eq!(fs::read(target.join(SETTINGS)).unwrap(), initial);
            assert!(require_ready(&target).is_ok());
        }
    }

    #[test]
    fn first_attach_preferences_recovers_only_original_or_already_published_settings() {
        for already_published in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let (source, target) = fixture(temp.path());
            let path = target.join(SETTINGS);
            let store = settings::Store::new(path.clone());
            let current = save_density(&store);
            let original = fs::read(&path).unwrap();
            let prepared = prepare(&target, &source, Some((&source.join(SAVED_ACCOUNTS), false)), None, None,
                Some(current.revision.as_deref())).unwrap();
            assert_eq!(prepared.settings_before, current.revision);
            save_marker(&target, &prepared).unwrap();
            fs::write(&path, b"unexpected replacement").unwrap();
            assert!(recover(&target).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"unexpected replacement");
            assert!(!target.join(ACCOUNTS).exists());
            assert!(require_ready(&target).is_err());

            if already_published {
                fs::write(&path, prepared.settings.as_bytes()).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
                assert!(recover(&target).is_err());
                assert!(!target.join(ACCOUNTS).exists());
                fs::write(&path, original).unwrap();
            }
            recover(&target).unwrap();
            recover(&target).unwrap();
            assert_eq!(fs::read_to_string(path).unwrap(), prepared.settings);
            assert_eq!(fs::read_to_string(target.join(ACCOUNTS)).unwrap(), prepared.accounts);
            assert!(!store.snapshot().unwrap().workspace.dense);
            assert!(require_ready(&target).is_ok());
        }
    }
}

#[cfg(test)]
mod caretaker_backfill_tests {
    use super::*;
    use crate::{
        care::runtime_store::legacy_reconcile::{Applied, Check},
        login::service::{LegacyCareKind, LegacyCareRead},
        settings::legacy_caretaker_pin::{omit_caretaker_proof_for_test, BACKFILL_MARK_FIELD},
    };
    use serde_json::{json, Value};

    fn earlier_workspace(base: &Path) -> (PathBuf, PathBuf, Value, String, String) {
        let source = base.join("legacy");
        let target = base.join("target");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();
        let source = source.canonicalize().unwrap();
        let target = target.canonicalize().unwrap();
        let account_file = source.join(SAVED_ACCOUNTS);
        fs::write(&account_file, br#"[{"account":"backfill","password":"synthetic",
            "channel":"gjx","primary_role":{"rid":9125,"srv_id":"ns_300","name":"fixture"}}]"#).unwrap();
        fs::write(source.join("task_params.json"), b"{}").unwrap();
        let identity = crate::spending::identity("backfill", "gjx", 9125, "ns_300").unwrap();
        let original = json!({"schema":1,"enabled":true,"roles":{(identity):{
            "daily_state":"done","daily_day":"2026-11-23","daily_retry":["mail"],
            "daily_attempts":2,"daily_next_at":1795432800,"daily_blocked":{"sign":"unknown"},
            "spend_day":"2026-11-23","spent":40,"maintenance_state":"blocked","next_at":1795432900
        }}});
        fs::write(source.join(LEGACY_CARETAKER), serde_json::to_vec(&original).unwrap()).unwrap();
        fs::write(source.join(LEGACY_CARETAKER_LOCK), b"0").unwrap();
        let prepared = prepare(&target, &source, Some((&account_file, false)), None, None, None).unwrap();
        let workspace = finish(&target, &target, {
            save_marker(&target, &prepared).unwrap();
            prepared
        }).unwrap();
        (source, target, original, workspace.settings.revision.unwrap(), workspace.accounts.revision.unwrap())
    }

    #[test]
    fn legacy_caretaker_backfill_retains_progress_without_rewriting_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target, original, revision, accounts) = earlier_workspace(temp.path());
        let files = [
            target.join(ACCOUNTS), target.join(SETTINGS),
            source.join(LEGACY_CARETAKER), source.join(LEGACY_CARETAKER_LOCK),
        ];
        let bytes = files.each_ref().map(|path| fs::read(path).unwrap());
        assert!(legacy_caretaker_available(&target).unwrap());
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).unwrap());
        let path = target.join(CARETAKER);
        let store = runtime_store::Store::new(path.clone()).unwrap();
        let snapshot = store.snapshot().unwrap();
        assert_eq!(snapshot.ledger.value(), &original);
        assert!(snapshot.is_enabled() && !snapshot.has_pending());
        assert!(!has_caretaker_journal(&target).unwrap());
        assert!(!legacy_caretaker_available(&target).unwrap());
        let protected = fs::read(path).unwrap();
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).is_err());
        assert_eq!(fs::read(target.join(CARETAKER)).unwrap(), protected);
        assert_eq!(files.each_ref().map(|path| fs::read(path).unwrap()), bytes);
    }

    #[test]
    fn legacy_caretaker_backfill_rejects_stale_consent_source_and_existing_event_store() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target, _, revision, accounts) = earlier_workspace(temp.path());
        assert!(import_caretaker(&target, "old", &accounts, || Ok(())).is_err());
        assert!(import_caretaker(&target, &revision, "old", || Ok(())).is_err());
        assert!(import_caretaker::<()>(&target, &revision, &accounts, || Err("cancelled".into())).is_err());
        assert!(!target.join(CARETAKER).exists());

        let event_store = target.join("caretaker-events.sqlite3");
        fs::write(&event_store, b"retained native state").unwrap();
        assert!(!legacy_caretaker_available(&target).unwrap());
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).is_err());
        assert_eq!(fs::read(&event_store).unwrap(), b"retained native state");
        fs::remove_file(event_store).unwrap();

        let old_file = source.join(LEGACY_CARETAKER);
        fs::write(&old_file, b"{}").unwrap();
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).is_err());
        assert!(!target.join(CARETAKER).exists());
        assert_eq!(fs::read(old_file).unwrap(), b"{}");
    }

    #[test]
    fn legacy_caretaker_backfill_schema1_retains_role_fences_and_rechecks_after_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target, original, revision, accounts) = earlier_workspace(temp.path());
        let settings = target.join(SETTINGS);
        let revision = omit_caretaker_proof_for_test(&settings, &revision).unwrap().revision.unwrap();
        let files = [
            settings.clone(), target.join(ACCOUNTS), source.join(LEGACY_CARETAKER),
            source.join(LEGACY_CARETAKER_LOCK), source.join("task_params.json"),
        ];
        let originals = files.each_ref().map(|path| fs::read(path).unwrap());
        assert!(Mark::load(&settings, &source).unwrap().is_none());
        assert!(legacy_caretaker_available(&target).unwrap());
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).unwrap());
        assert!(!legacy_caretaker_available(&target).unwrap());
        assert!(!has_caretaker_journal(&target).unwrap());
        assert!(Mark::load(&settings, &source).unwrap().is_none());

        let store = runtime_store::Store::new(target.join(CARETAKER)).unwrap();
        let saved = store.snapshot().unwrap();
        let mut ledger = saved.ledger.value().clone();
        assert!(ledger.as_object_mut().unwrap().remove(BACKFILL_MARK_FIELD).is_some());
        assert_eq!(ledger, original);
        assert!(!saved.has_pending());
        let runtime_revision = saved.revision.unwrap();
        let snapshot = accounts::Store::new(target.join(ACCOUNTS)).snapshot().unwrap();
        let role = &snapshot.accounts[0];
        assert!(Check::kinds(&store, &source, role, &runtime_revision)
            .unwrap().contains(&LegacyCareKind::Daily));
        let check = Check::capture(&store, &source, role, &runtime_revision, LegacyCareKind::Daily)
            .unwrap();
        let at = chrono::DateTime::parse_from_rfc3339("2026-11-23T10:00:00+08:00").unwrap().timestamp();
        let read = LegacyCareRead {
            at,
            server_day: (at + 8 * 3600).div_euclid(86400),
            resolved: vec!["sign"],
            release: false,
            detail: "synthetic same-day verification".into(),
            queries: vec![json!({"command":14100,"sequence":10,"reply":{"status":1}})],
        };
        check.commit(&read, &|| Ok(())).unwrap();
        drop(check);

        let runtime_paths = [CARETAKER, "caretaker-journal.protected", "caretaker-events.sqlite3"]
            .map(|leaf| target.join(leaf));
        let runtime_bytes = runtime_paths.each_ref().map(|path| fs::read(path).unwrap());
        runtime_store::Store::new(target.join(CARETAKER)).unwrap().probe_update().unwrap();
        assert_eq!(runtime_paths.each_ref().map(|path| fs::read(path).unwrap()), runtime_bytes);

        let identity = crate::spending::identity("backfill", "gjx", 9125, "ns_300").unwrap();
        let reward = target.join("free-rewards-v1.sqlite3");
        let mut projection = original.clone();
        Applied::load(&reward, &source, &identity).unwrap().unwrap()
            .project(&mut projection).unwrap();
        assert!(projection["roles"][&identity]["daily_blocked"].get("sign").is_none());
        assert_eq!(projection["roles"][&identity]["maintenance_state"], "blocked");
        assert_eq!(projection["roles"][&identity]["spent"], 40);
        assert_eq!(files.each_ref().map(|path| fs::read(path).unwrap()), originals);

        let leaf = source.join(LEGACY_CARETAKER);
        fs::rename(&leaf, source.join("retained-unattended.json")).unwrap();
        fs::write(&leaf, &originals[2]).unwrap();
        assert!(Applied::load(&reward, &source, &identity).unwrap().is_none());
    }

    #[test]
    fn legacy_caretaker_backfill_schema1_rejects_missing_busy_or_replaced_source() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target, _, revision, accounts) = earlier_workspace(temp.path());
        let settings = target.join(SETTINGS);
        let revision = omit_caretaker_proof_for_test(&settings, &revision).unwrap().revision.unwrap();
        let originals = [fs::read(&settings).unwrap(), fs::read(target.join(ACCOUNTS)).unwrap()];
        let lock = source.join(LEGACY_CARETAKER_LOCK);
        fs::rename(&lock, source.join("retained.lock")).unwrap();
        assert!(!legacy_caretaker_available(&target).unwrap());
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).is_err());
        assert!(!lock.exists());
        fs::rename(source.join("retained.lock"), &lock).unwrap();
        let owned = OpenOptions::new().read(true).write(true).open(&lock).unwrap();
        FileExt::try_lock_exclusive(&owned).unwrap();
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).is_err());
        drop(owned);
        assert!(!target.join(CARETAKER).exists());

        let config = source.join("task_params.json");
        assert!(import_caretaker(&target, &revision, &accounts, || {
            fs::write(&config, b"{ }").unwrap();
            Ok(())
        }).is_err());
        assert!(!legacy_caretaker_available(&target).unwrap());
        assert!(!target.join(CARETAKER).exists());
        assert_eq!(fs::read(config).unwrap(), b"{ }");

        let retained = source.with_file_name("retained-legacy");
        fs::rename(&source, &retained).unwrap();
        fs::create_dir(&source).unwrap();
        for leaf in [SAVED_ACCOUNTS, "task_params.json", LEGACY_CARETAKER, LEGACY_CARETAKER_LOCK] {
            fs::copy(retained.join(leaf), source.join(leaf)).unwrap();
        }
        assert!(!legacy_caretaker_available(&target).unwrap());
        assert!(import_caretaker(&target, &revision, &accounts, || Ok(())).is_err());
        assert!(!target.join(CARETAKER).exists());
        assert_eq!([fs::read(&settings).unwrap(), fs::read(target.join(ACCOUNTS)).unwrap()], originals);
    }
}
