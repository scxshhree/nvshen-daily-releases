//! The native host alone selects the root; IPC cannot provide a data-directory path.
use nvshen_core::migration::{self, DataScope};
use std::path::PathBuf;
use tauri::Manager;

pub(crate) fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    transfer_root(app).map(|(root, _)| root)
}

pub(crate) fn transfer_root(app: &tauri::AppHandle) -> Result<(PathBuf, DataScope), String> {
    #[cfg(not(target_os = "android"))]
    {
        let root = if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
            std::env::current_exe().map_err(|_| "自检数据目录不可用")?
                .parent().ok_or("自检数据目录不可用")?
                .join("preview-check").join(format!("accounts-{}", std::process::id()))
        } else {
            #[cfg(all(windows, debug_assertions))]
            if app.config().identifier == "com.nvshen.workbench.pickercheck" {
                let exe = std::env::current_exe().map_err(|_| "隔离验收目录不可用")?;
                return Ok((exe.parent().ok_or("隔离验收目录不可用")?
                    .join("pickercheck"), DataScope::DedicatedDirectory));
            }
            app.path().app_data_dir().map_err(|_| "应用数据目录不可用".to_owned())?
        };
        Ok((root, DataScope::DedicatedDirectory))
    }
    #[cfg(target_os = "android")]
    {
        app.state::<AndroidStorage>().0.clone()
    }
}

pub(crate) fn folder(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let root = root(app)?;
    #[cfg(windows)]
    nvshen_core::legacy_attach::require_ready(&root)?;
    // Older migrated directories can lack the companion locks for login and task sends.
    migration::generation::initialize_active_store_locks(&root)?;
    migration::generation::folder(&root)
}

#[cfg(target_os = "android")]
pub(crate) struct AndroidStorage(Result<(PathBuf, DataScope), String>);

#[cfg(target_os = "android")]
impl AndroidStorage {
    pub(crate) fn discover(app: &tauri::AppHandle) -> Result<(Self, PathBuf), String> {
        // Resolve the OS-selected alias once, then keep the data owner fixed
        // for this process, including across the picker and scheduler.
        let package = app.path().app_data_dir().map_err(|_| "应用数据目录不可用")?
            .canonicalize().map_err(|_| "应用数据目录不可用")?;
        let storage = android_root(&package);
        // A conflict still needs in-memory owners for the paused recovery UI.
        // Constructing these owners does not open or create a lease.
        let leases = storage.as_ref().map(|(root, _)| root).unwrap_or(&package)
            .join("session-leases-v1");
        Ok((Self(storage), leases))
    }
}

#[cfg(any(test, target_os = "android"))]
fn android_root(package: &std::path::Path) -> Result<(PathBuf, DataScope), String> {
    use std::fs;
    const UNAVAILABLE: &str = "应用数据目录不可用";
    let mut legacy = false;
    for entry in fs::read_dir(package).map_err(|_| UNAVAILABLE)? {
        let entry = entry.map_err(|_| UNAVAILABLE)?;
        if !entry.file_name().to_str().is_some_and(migration::android_package_data_entry) {
            continue;
        }
        let kind = entry.file_type().map_err(|_| UNAVAILABLE)?;
        if !kind.is_file() && !kind.is_dir() {
            return Err(UNAVAILABLE.into());
        }
        legacy = true;
    }
    let namespace = package.join("workbench-data-v1");
    let occupied = match fs::symlink_metadata(&namespace) {
        Ok(metadata) if !metadata.is_dir() || metadata.file_type().is_symlink() => {
            return Err(UNAVAILABLE.into());
        }
        Ok(_) => fs::read_dir(&namespace).map_err(|_| UNAVAILABLE)?
            .next().transpose().map_err(|_| UNAVAILABLE)?.is_some(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return Err(UNAVAILABLE.into()),
    };
    match (legacy, occupied) {
        (true, true) => Err("检测到 Android 新旧数据目录同时存在，已暂停运行；两份数据均未合并或替换".into()),
        (true, false) => Ok((package.to_owned(), DataScope::LegacyAndroidPackage)),
        (false, _) => Ok((namespace, DataScope::DedicatedDirectory)),
    }
}

#[cfg(test)]
mod android_namespace_tests {
    use super::{android_root, DataScope};
    use std::fs;

    #[test]
    fn android_package_runtime_stays_outside_uncreated_native_namespace() {
        let package = tempfile::tempdir().unwrap();
        let root = package.path().canonicalize().unwrap();
        for name in ["app_webview", "cache", "code_cache", "files", "shared_prefs"] {
            fs::create_dir(root.join(name)).unwrap();
            fs::write(root.join(name).join("platform-owned"), b"retained runtime bytes").unwrap();
        }
        let expected = root.join("workbench-data-v1");
        assert_eq!(android_root(&root).unwrap(), (expected.clone(), DataScope::DedicatedDirectory));
        assert!(!expected.exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 5);
        assert_eq!(fs::read(root.join("app_webview/platform-owned")).unwrap(), b"retained runtime bytes");
    }

    #[test]
    fn legacy_only_reopens_the_original_root_without_touching_business_files() {
        for name in ["accounts-v1.json", "caretaker-events.sqlite3-wal", "transfer-source-hold.protected",
            "schedule.json", "scheduler-v1.json", "scheduler-v1.lock", ".transfer.lock"] {
            let package = tempfile::tempdir().unwrap();
            let root = package.path().canonicalize().unwrap();
            fs::write(root.join(name), b"original legacy evidence").unwrap();
            assert_eq!(android_root(&root).unwrap(), (root.clone(), DataScope::LegacyAndroidPackage), "{name}");
            assert_eq!(fs::read(root.join(name)).unwrap(), b"original legacy evidence");
            assert!(!root.join("workbench-data-v1").exists());
        }
    }

    #[test]
    fn empty_namespace_cannot_shadow_an_original_pending_receipt() {
        let package = tempfile::tempdir().unwrap();
        let root = package.path().canonicalize().unwrap();
        fs::create_dir(root.join("workbench-data-v1")).unwrap();
        fs::write(root.join("diamond_spending.sqlite3"), b"original ledger").unwrap();
        assert_eq!(android_root(&root).unwrap(), (root.clone(), DataScope::LegacyAndroidPackage));
        assert_eq!(fs::read(root.join("diamond_spending.sqlite3")).unwrap(), b"original ledger");
        assert!(fs::read_dir(root.join("workbench-data-v1")).unwrap().next().is_none());
    }

    #[test]
    fn occupied_namespaces_report_a_conflict_and_preserve_both() {
        let package = tempfile::tempdir().unwrap();
        let root = package.path().canonicalize().unwrap();
        let namespace = root.join("workbench-data-v1");
        fs::create_dir_all(namespace.join("legacy/unknown-user-folder")).unwrap();
        let unknown = namespace.join("legacy/unknown-user-folder/original.json");
        let before = br#"{"unknown":false,"zero":0,"original_pending":"retained"}"#;
        fs::write(&unknown, before).unwrap();
        assert_eq!(android_root(&root).unwrap(), (namespace, DataScope::DedicatedDirectory));
        fs::write(root.join("accounts-v1.json"), b"root account evidence").unwrap();
        assert!(android_root(&root).unwrap_err().contains("新旧数据目录同时存在"));
        assert_eq!(fs::read(&unknown).unwrap(), before);
        assert_eq!(fs::read(root.join("accounts-v1.json")).unwrap(), b"root account evidence");
    }

    #[cfg(windows)]
    #[test]
    fn legacy_android_package_transfers_original_records_without_runtime_files() {
        use nvshen_core::{accounts, diamond_ledger, history, login::Channel, migration, settings, spending};
        const PASSWORD: &str = "android-root-fixture-password";
        const AT: i64 = 1_800_000_000;
        let package = tempfile::tempdir().unwrap();
        let root = package.path().canonicalize().unwrap();
        for name in ["app_webview", "cache", "code_cache", "files", "shared_prefs"] {
            fs::create_dir(root.join(name)).unwrap();
            fs::write(root.join(name).join("runtime-only.sqlite3-wal"), b"must not be opened").unwrap();
        }
        let legacy = root.join("legacy");
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("unattended.lock"), []).unwrap();
        fs::write(legacy.join("task_params.json"), br#"{"dispatch":{"diamond_refresh":false}}"#).unwrap();
        let role = accounts::Binding {rid: 7122, server_id: "ns_300".into(), name: "fixture".into()};
        let mut account = accounts::NewAccount::temporary("legacy-android".into(), "synthetic-password".into(), Channel::Gjx);
        account.binding = Some(role.clone());
        account.enabled = false;
        let accounts = accounts::Store::new(root.join("accounts-v1.json")).add(None, account).unwrap();
        let settings = settings::Store::new(root.join("settings-v1.protected"));
        let saved = settings.import_folder(None, &legacy).unwrap();
        let saved = settings.save_workspace(saved.revision.as_deref(),
            settings::Workspace {dense: true, auto_reconnect: false, full_approval: false}, vec!["sign".into()]).unwrap();
        let ledger = legacy.join("diamond_spending.sqlite3");
        let spend = |path: &std::path::Path| spending::Gate::new(path, "legacy-android", "gjx",
            role.rid, &role.server_id, spending::Policy::default()).unwrap();
        let options = spending::Options::default();
        let mut confirmed = spend(&ledger).begin("dispatch", 30, 5000, AT, options).unwrap();
        confirmed.mark_sent(AT).unwrap();
        confirmed.confirm(30, 4).unwrap();
        let mut pending = spend(&ledger).begin("dispatch", 40, 5000, AT, options).unwrap();
        pending.mark_sent(AT).unwrap();
        drop(pending);
        let replacement = tempfile::tempdir().unwrap();
        fs::write(replacement.path().join("task_params.json"), b"{}").unwrap();
        let pending_ledger = fs::read(&ledger).unwrap();
        let error = settings.import_folder(saved.revision.as_deref(), replacement.path()).unwrap_err();
        assert!(error.contains("待核实"), "{error}");
        assert_eq!(settings.legacy_source().unwrap().as_deref(), Some(legacy.as_path()));
        assert!(fs::read(&ledger).unwrap() == pending_ledger);
        let history_file = root.join("run-history-v1.sqlite3");
        let mut execution = history::Record::failed_attempt(&role, vec![], String::new());
        execution.stop_reason = None;
        execution.results.push(history::Outcome {
            task: "dispatch".into(),
            kind: nvshen_core::free_rewards::Kind::Pending,
            done: 1,
            remaining_rewards: 0,
            detail: "fixture unknown".into(),
            observations: vec![],
        });
        execution.verification.push(history::Verification {
            task: "dispatch".into(),
            write_result_unknown: true,
            mirror_finalization_pending: false,
        });
        let history = history::Store::new(&history_file);
        history.append(&execution).unwrap();
        let history_before = history.get(&execution.id).unwrap().unwrap();
        let original = [&ledger, &history_file].map(|path| fs::read(path).unwrap());

        let (source, scope) = android_root(&root).unwrap();
        assert_eq!(source, root);
        let mut sealed = Vec::new();
        migration::export_scoped(&source, scope, PASSWORD, |bytes| {
            sealed.extend_from_slice(bytes);
            Ok(())
        }, || Ok(())).unwrap();
        assert!(migration::generation::source_hold(&root).unwrap());
        assert!([&ledger, &history_file].map(|path| fs::read(path).unwrap()) == original);
        assert!(!root.join("workbench-data-v1").exists());

        let receiver = tempfile::tempdir().unwrap();
        let target = receiver.path().canonicalize().unwrap();
        fs::write(target.join(".transfer.lock"), []).unwrap();
        fs::create_dir(target.join("files")).unwrap();
        fs::write(target.join("files/original"), b"keep in place").unwrap();
        let (target, scope) = android_root(&target).unwrap();
        migration::import_scoped(&target, scope, &sealed, PASSWORD, false, || Ok(())).unwrap();
        assert_eq!(android_root(&target).unwrap(), (target.clone(), DataScope::LegacyAndroidPackage));
        let active = migration::generation::folder(&target).unwrap();
        let received = nvshen_core::accounts::Store::new(active.join("accounts-v1.json")).snapshot().unwrap();
        let restored = nvshen_core::settings::Store::new(active.join("settings-v1.protected")).snapshot().unwrap();
        assert_eq!(received.accounts, accounts.accounts);
        assert_eq!((restored.workspace, restored.selected), (saved.workspace, saved.selected));
        let ledger = active.join("legacy/diamond_spending.sqlite3");
        let view = diamond_ledger::read(&ledger, &received.accounts, AT).unwrap();
        let totals = &view.rows[0].totals;
        assert_eq!((totals.spent, totals.income, totals.pending), (30, 4, 40));
        assert!(matches!(spend(&ledger).begin("dispatch", 40, 5000, AT + 86400, options),
            Err(spending::Error::Pending)));
        assert!(fs::read(ledger).unwrap() == original[0], "restored ledger bytes changed");
        let history_after = history::Store::new(&active.join("run-history-v1.sqlite3"))
            .get(&execution.id).unwrap().unwrap();
        assert_eq!(serde_json::to_value(history_after).unwrap(), serde_json::to_value(history_before).unwrap());
        assert_eq!(fs::read(target.join("files/original")).unwrap(), b"keep in place");
        assert!(!target.join("workbench-data-v1").exists());
        for name in ["app_webview", "cache", "code_cache", "files", "shared_prefs"] {
            assert!(!active.join(name).exists(), "{name}");
        }
    }

    #[test]
    fn native_namespace_file_is_not_replaced_or_reinterpreted_as_a_directory() {
        let package = tempfile::tempdir().unwrap();
        let namespace = package.path().join("workbench-data-v1");
        fs::write(&namespace, b"retained unknown user bytes").unwrap();
        assert!(android_root(package.path()).is_err());
        assert_eq!(fs::read(namespace).unwrap(), b"retained unknown user bytes");
    }
}
