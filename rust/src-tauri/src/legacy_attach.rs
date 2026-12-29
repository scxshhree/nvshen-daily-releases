#[cfg(windows)]
#[tauri::command]
pub async fn attach_legacy_workspace(
    window: tauri::Window,
    app: tauri::AppHandle,
    settings_revision: Option<String>,
) -> Result<Option<nvshen_core::legacy_attach::Workspace>, String> {
    use crate::{data_generation, desktop_lifecycle, migration_transfer, settings_backup};
    use nvshen_core::{legacy_attach, login::{legacy_process, service::LoginService}};
    use std::sync::Arc;
    use tauri::Manager;

    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let root = data_generation::root(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin()?;
    let result = async {
        settings_backup::require_idle(&app).await?;
        legacy_process::ensure_absent()?;
        let ticket = desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker = app.clone();
        let target = root.clone();
        let selected = tauri::async_runtime::spawn_blocking(move || {
            let mut dialog = settings_backup::main_file_dialog(&picker)?.set_title("选择旧版数据目录");
            if let Some(directory) = std::env::current_exe().ok()
                .and_then(|exe| legacy_attach::installer_source_hint(&target, &exe))
            {
                dialog = dialog.set_directory(directory);
            }
            Ok::<_, String>(dialog.blocking_pick_folder())
        }).await.map_err(|_| "系统目录选择未完成")??;
        let Some(selected) = selected else { return Ok(None); };
        let source = selected.into_path().map_err(|_| "请选择本地旧版目录")?;
        let epoch = settings_backup::picker_ready(&app, ticket).await?;
        settings_backup::require_idle(&app).await?;
        let owner = app.clone();
        let target = root.clone();
        let workspace = tauri::async_runtime::spawn_blocking(move || {
            let host = owner.state::<desktop_lifecycle::Controller>();
            legacy_attach::attach_at_revision(&target, &source, settings_revision.as_deref(), || {
                legacy_process::ensure_absent()?;
                host.picker_publication_guard(ticket, epoch)
            })
        }).await.map_err(|_| "旧版数据接入未完成")??;
        app.state::<Arc<LoginService>>().set_auto_reconnect(workspace.settings.workspace.auto_reconnect).await;
        let next = app.clone();
        let _ = app.run_on_main_thread(move || desktop_lifecycle::reload(&next));
        Ok(Some(workspace))
    }.await;
    if result.is_err() && legacy_attach::require_ready(&root).is_err() {
        permit.finish(true);
        migration_transfer::release_picker(&app).await;
        return Err("原资料仍保留，请重新打开程序以继续本地接入".into());
    }
    drop(permit);
    migration_transfer::release_picker(&app).await;
    result
}

#[cfg(not(windows))]
#[tauri::command]
pub async fn attach_legacy_workspace() -> Result<Option<serde_json::Value>, String> {
    Err("此入口用于 Windows；移动设备请导入加密迁移包".into())
}

#[cfg(windows)]
#[tauri::command]
pub async fn legacy_caretaker_available(app: tauri::AppHandle) -> Result<bool, String> {
    if crate::migration_transfer::active(&app) {
        return Ok(false);
    }
    let root = crate::data_generation::root(&app)?;
    tauri::async_runtime::spawn_blocking(move || nvshen_core::legacy_attach::legacy_caretaker_available(&root))
        .await.map_err(|_| "旧托管来源检查未完成")?
}

#[cfg(not(windows))]
#[tauri::command]
pub async fn legacy_caretaker_available() -> bool {
    false
}

#[cfg(windows)]
#[tauri::command]
pub async fn import_legacy_caretaker(
    window: tauri::Window,
    app: tauri::AppHandle,
    settings_revision: String,
    account_revision: String,
) -> Result<bool, String> {
    use crate::{data_generation, desktop_lifecycle, migration_transfer, settings_backup};
    use nvshen_core::{legacy_attach, login::legacy_process};
    use tauri::Manager;

    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let epoch = app.state::<desktop_lifecycle::Controller>().foreground_epoch()?;
    let root = data_generation::root(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin_local_write()?;
    settings_backup::require_idle(&app).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        let host = app.state::<desktop_lifecycle::Controller>();
        legacy_attach::import_caretaker(&root, &settings_revision, &account_revision, || {
            legacy_process::ensure_absent()?;
            let foreground = host.foreground_publication_guard(epoch)?;
            if crate::shutdown::is_closing(&app) {
                return Err("程序正在退出，未补导入托管记录".into());
            }
            Ok(foreground)
        })
    }).await.map_err(|_| "托管记录补导入未完成，请重新读取状态")?
}

#[cfg(not(windows))]
#[tauri::command]
pub async fn import_legacy_caretaker() -> Result<bool, String> {
    Err("此入口用于 Windows；移动设备请导入加密迁移包".into())
}

#[cfg(all(windows, test))]
mod tests {
    use nvshen_core::{accounts, credentials, diamond_ledger, history, legacy_attach, login::Channel, migration, receipts, settings, spending};
    use std::{fs, path::{Path, PathBuf}};

    const ACCOUNT_FILE: &str = "accounts-v1.json";
    const SETTINGS_FILE: &str = "settings-v1.protected";
    const CARE_FILE: &str = "caretaker.protected";
    const OLD_CARE: &str = "unattended.json";
    const OLD_LOCK: &str = "unattended.lock";
    const PENDING_FILE: &str = "legacy-attach-pending-v1.protected";
    const AT: i64 = 1_800_000_000;

    fn fixture(parent: &Path) -> (PathBuf, PathBuf) {
        let original = parent.join("original");
        let target = parent.join("target");
        fs::create_dir(&original).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(original.join("accounts_saved.json"), br#"[{
            "account":"offline-legacy-attach", "password":"synthetic-only",
            "channel":"gjx", "enabled":false, "primary_role":{"rid":7122,"srv_id":"ns_300","name":"fixture"}
        }]"#).unwrap();
        fs::write(original.join("task_params.json"), br#"{"dispatch":{"diamond_refresh":false}}"#).unwrap();
        fs::write(original.join("gui_state.json"), br#"{"checked":["sign","dispatch"]}"#).unwrap();
        (original, target)
    }

    #[test]
    fn first_attach_keeps_native_history_and_receipts_and_old_pending_diamond_receipt() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let legacy_accounts = original.join("accounts_saved.json");
        let mut rows: serde_json::Value = serde_json::from_slice(&fs::read(&legacy_accounts).unwrap()).unwrap();
        rows[0].as_object_mut().unwrap().remove("channel");
        fs::write(&legacy_accounts, serde_json::to_vec(&rows).unwrap()).unwrap();
        fs::write(original.join("config.json"), br#"{"channel":"h365"}"#).unwrap();
        let ledger = original.join("diamond_spending.sqlite3");
        let spend = spending::Gate::new(&ledger, "offline-legacy-attach", "gjx", 7122, "ns_300",
            spending::Policy::default()).unwrap();
        let mut pending = spend.begin("dispatch", 40, 5000, AT, spending::Options::default()).unwrap();
        pending.mark_sent(AT).unwrap();
        drop(pending);
        let native_history = target.join("run-history-v1.sqlite3");
        let role = accounts::Binding { rid: 7122, server_id: "ns_300".into(), name: "fixture".into() };
        let old_run = history::Record::failed_attempt(&role, vec![], "retained".into());
        history::Store::new(&native_history).append(&old_run).unwrap();
        let receipts = target.join("free-rewards-v1.sqlite3");
        let mut receipt = receipts::Journal::new(&receipts).reserve(&"a".repeat(64),
            receipts::FreeAction::DailyGift, "fixture", AT, &serde_json::json!({"status":0})).unwrap();
        receipt.cancel_unsent().unwrap();
        drop(receipt);
        let originals = [&ledger, &native_history, &receipts].map(|path| fs::read(path).unwrap());
        let attached = legacy_attach::attach(&target, &original, || Ok(())).unwrap();
        let saved = &attached.accounts.accounts[0];
        assert_eq!(saved.primary_role.as_ref(), Some(&role));
        assert_eq!(saved.channel, Channel::Gjx);
        assert!(!saved.enabled && saved.has_password);
        assert_eq!(attached.settings.selected, ["sign", "dispatch"]);
        assert_eq!(settings::Store::new(target.join(SETTINGS_FILE)).legacy_source().unwrap(),
            Some(original.canonicalize().unwrap()));
        let view = diamond_ledger::read(&ledger, &attached.accounts.accounts, AT).unwrap();
        assert_eq!(view.rows[0].totals.pending, 40);
        assert_eq!(history::Store::new(&native_history).get(&old_run.id).unwrap().unwrap().id, old_run.id);
        assert!([&ledger, &native_history, &receipts].map(|path| fs::read(path).unwrap()) == originals);
        assert_eq!(migration::generation::folder(&target).unwrap(), target);
        assert!(legacy_attach::require_ready(&target).is_ok());
        assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
    }

    #[test]
    fn first_attach_reads_initial_account_list_with_the_legacy_login_channel() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let initial = br#"{"first-use":"fixture-map-only-password"}"#;
        let config = br#"{"channel":"H365Game"}"#;
        fs::remove_file(original.join("accounts_saved.json")).unwrap();
        fs::write(original.join("account_list.json"), initial).unwrap();
        fs::write(original.join("config.json"), config).unwrap();
        let saved = legacy_attach::attach(&target, &original, || Ok(())).unwrap();
        assert_eq!(saved.accounts.accounts.len(), 1);
        let summary = &saved.accounts.accounts[0];
        assert_eq!(summary.channel, Channel::H365);
        assert_eq!(summary.note, "导入");
        assert!(summary.enabled && summary.has_password && summary.primary_role.is_none());
        assert_eq!(saved.settings.selected, ["sign", "dispatch"]);
        let persisted = accounts::Store::new(target.join(ACCOUNT_FILE));
        assert_eq!(persisted.login(&summary.id).unwrap().password.as_str(), "fixture-map-only-password");
        assert!(!fs::read_to_string(target.join(ACCOUNT_FILE)).unwrap().contains("fixture-map-only-password"));
        assert_eq!(fs::read(original.join("account_list.json")).unwrap(), initial);
        assert_eq!(fs::read(original.join("config.json")).unwrap(), config);
        assert!(!original.join("accounts_saved.json").exists());
    }

    #[test]
    fn first_attach_prefers_the_saved_library_and_does_not_fall_back_when_it_is_invalid() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let saved_path = original.join("accounts_saved.json");
        let fallback = br#"{"fallback-only":"fallback-fixture"}"#;
        fs::write(original.join("account_list.json"), fallback).unwrap();
        fs::write(original.join("config.json"), br#"{"channel":"h365"}"#).unwrap();
        let bound = credentials::protect(b"synthetic-protected").unwrap();
        let valid = serde_json::to_vec(&serde_json::json!([{
            "account":"saved-bound", "password_protected":bound,
            "enabled":false, "channel":"gjx",
            "primary_role":{"rid":7122,"srv_id":"ns_300","name":"fixture"}
        }, {
            "account":"saved-implicit", "password":"synthetic-implicit", "enabled":true
        }])).unwrap();
        for bad in [b"{".as_slice(), b"[null]".as_slice(), fallback.as_slice()] {
            fs::write(&saved_path, bad).unwrap();
            assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
            for leaf in [ACCOUNT_FILE, SETTINGS_FILE, PENDING_FILE] {
                assert!(!target.join(leaf).exists());
            }
        }
        fs::write(&saved_path, &valid).unwrap();
        let saved = legacy_attach::attach(&target, &original, || Ok(())).unwrap();
        let rows = &saved.accounts.accounts;
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].account.as_str(), rows[0].channel, rows[0].enabled, rows[0].has_password),
            ("saved-bound", Channel::Gjx, false, true));
        assert_eq!(rows[0].primary_role.as_ref().unwrap().rid, 7122);
        assert_eq!((rows[1].account.as_str(), rows[1].channel), ("saved-implicit", Channel::H365));
        assert_eq!(fs::read(&saved_path).unwrap(), valid);
        assert_eq!(fs::read(original.join("account_list.json")).unwrap(), fallback);
    }

    #[test]
    fn first_attach_preserves_an_empty_legacy_roster_and_the_original_ledger() {
        for (saved, initial) in [(true, Some(br#"{"never-restore":"fixture"}"#.as_slice())), (false, Some(b"{}".as_slice())), (false, None)] {
            let temp = tempfile::tempdir().unwrap();
            let (original, target) = fixture(temp.path());
            let saved_path = original.join("accounts_saved.json");
            let fallback = original.join("account_list.json");
            if let Some(initial) = initial {
                fs::write(&fallback, initial).unwrap();
            }
            if saved {
                fs::write(&saved_path, b"[]").unwrap();
            } else {
                fs::remove_file(&saved_path).unwrap();
            }
            let ledger = original.join("diamond_spending.sqlite3");
            let spend = spending::Gate::new(&ledger, "offline-legacy-attach", "gjx", 7122, "ns_300",
                spending::Policy::default()).unwrap();
            let mut pending = spend.begin("dispatch", 40, 5000, AT, spending::Options::default()).unwrap();
            pending.mark_sent(AT).unwrap();
            drop(pending);
            let before = fs::read(&ledger).unwrap();

            let care_source = original.join(OLD_CARE);
            let care_state = serde_json::json!({"schema":1,"enabled":false,"roles":{}});
            let care_bytes = serde_json::to_vec(&care_state).unwrap();
            fs::write(&care_source, &care_bytes).unwrap();
            fs::write(original.join(OLD_LOCK), b"0").unwrap();

            let attached = legacy_attach::attach(&target, &original, || Ok(())).unwrap();
            let store = accounts::Store::new(target.join(ACCOUNT_FILE));
            let persisted = store.snapshot().unwrap();
            assert!(persisted.revision.is_some() && persisted.accounts.is_empty());
            assert_eq!(persisted.revision, attached.accounts.revision);
            assert_eq!(attached.settings.selected, ["sign", "dispatch"]);
            assert_eq!(settings::Store::new(target.join(SETTINGS_FILE)).legacy_source().unwrap(),
                Some(original.canonicalize().unwrap()));
            let sealed = fs::read_to_string(target.join(CARE_FILE)).unwrap();
            let state: serde_json::Value = serde_json::from_slice(&credentials::unprotect(&sealed).unwrap()).unwrap();
            assert_eq!(state["state"], care_state);
            assert_eq!(fs::read(care_source).unwrap(), care_bytes);

            let empty_view = diamond_ledger::read(&ledger, &persisted.accounts, AT).unwrap();
            assert!(empty_view.initialized && empty_view.rows.is_empty());
            let mut account = accounts::NewAccount::temporary(
                "offline-legacy-attach".into(), "synthetic-only".into(), Channel::Gjx,
            );
            account.binding = Some(accounts::Binding { rid: 7122, server_id: "ns_300".into(), name: "fixture".into() });
            let rebound = store.add(persisted.revision.as_deref(), account).unwrap();
            let ledger_view = diamond_ledger::read(&ledger, &rebound.accounts, AT).unwrap();
            assert_eq!(ledger_view.rows[0].totals.pending, 40);
            assert_eq!(fs::read(&ledger).unwrap(), before);
            if let Some(initial) = initial {
                assert_eq!(fs::read(&fallback).unwrap(), initial);
            } else {
                assert!(!fallback.exists());
            }
            if saved {
                assert_eq!(fs::read(&saved_path).unwrap(), b"[]");
            } else {
                assert!(!saved_path.exists());
            }
            assert!(legacy_attach::require_ready(&target).is_ok());
        }
    }

    #[test]
    fn first_attach_without_account_files_refuses_late_roster_or_missing_settings() {
        for leaf in ["accounts_saved.json", "account_list.json"] {
            let temp = tempfile::tempdir().unwrap();
            let (original, target) = fixture(temp.path());
            fs::remove_file(original.join("accounts_saved.json")).unwrap();
            let error = legacy_attach::attach(&target, &original, || {
                fs::write(original.join(leaf), b"invalid new source").unwrap();
                Ok(())
            });
            assert!(matches!(error, Err(ref reason) if reason.contains("已变化")));
            fs::remove_file(original.join(leaf)).unwrap();
            for settings in ["task_params.json", "gui_state.json"] {
                fs::remove_file(original.join(settings)).unwrap();
            }
            assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
            for file in [ACCOUNT_FILE, SETTINGS_FILE, PENDING_FILE] {
                assert!(!target.join(file).exists());
            }
        }
    }

    #[test]
    fn first_attach_picker_opens_beside_old_exe_without_selecting_workspace_data() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target) = fixture(temp.path());
        let install = source.join("NvshenDaily.exe");
        let fresh = target.join("fresh");
        for root in [target.as_path(), fresh.as_path()] {
            assert_eq!(legacy_attach::installer_source_hint(root, &install), Some(source.clone()));
        }
        assert!(!fresh.exists());
        assert!(legacy_attach::installer_source_hint(&target, &target.join("nvshen-desktop.exe")).is_none());
        assert!(legacy_attach::installer_source_hint(&source.join("pickercheck"), &install).is_none());
        fs::remove_file(source.join("task_params.json")).unwrap();
        fs::remove_file(source.join("gui_state.json")).unwrap();
        assert!(legacy_attach::installer_source_hint(&target, &install).is_none());
    }

    #[test]
    fn first_attach_rejects_corrupt_ledger_and_new_saved_source_before_publishing() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let ledger = original.join("diamond_spending.sqlite3");
        fs::write(&ledger, b"not an sqlite ledger").unwrap();
        let error = legacy_attach::attach(&target, &original, || -> Result<(), String> {
            panic!("corrupt input reached publication")
        });
        assert!(matches!(error, Err(ref reason) if reason.contains("账本")));
        assert_eq!(fs::read(&ledger).unwrap(), b"not an sqlite ledger");
        fs::remove_file(&ledger).unwrap();
        let saved = original.join("accounts_saved.json");
        fs::remove_file(&saved).unwrap();
        fs::write(original.join("account_list.json"), br#"{"fallback-only":"fallback-fixture"}"#).unwrap();
        let error = legacy_attach::attach(&target, &original, || {
            fs::write(&saved, b"[]").unwrap();
            Ok(())
        });
        assert!(matches!(error, Err(ref reason) if reason.contains("已变化")));
        for leaf in [ACCOUNT_FILE, SETTINGS_FILE, PENDING_FILE] {
            assert!(!target.join(leaf).exists());
        }
        assert_eq!(fs::read(&saved).unwrap(), b"[]");
    }

    #[test]
    fn first_attach_pins_present_settings_and_refuses_a_late_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let gui = original.join("gui_state.json");
        let gui_bytes = fs::read(&gui).unwrap();
        let update = original.join("app_update_settings.json");
        let update_bytes = br#"{"enabled":false,"source":"fixture"}"#;
        let result = legacy_attach::attach(&target, &original, || {
            assert_eq!(fs::write(&gui, b"{}").unwrap_err().raw_os_error(), Some(32));
            fs::write(&update, update_bytes).unwrap();
            Ok(())
        });
        assert!(matches!(result, Err(ref reason) if reason.contains("旧版设置在接入时已变化")));
        assert_eq!(fs::read(&gui).unwrap(), gui_bytes);
        assert_eq!(fs::read(&update).unwrap(), update_bytes);
        for leaf in [ACCOUNT_FILE, SETTINGS_FILE, PENDING_FILE] {
            assert!(!target.join(leaf).exists());
        }
        legacy_attach::attach(&target, &original, || Ok(())).unwrap();
        let store = settings::Store::new(target.join(SETTINGS_FILE));
        assert!(!store.update_download_preference().unwrap().optional_auto_download);
    }

    #[test]
    fn revoked_foreground_or_invalid_settings_publish_neither_document() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let err = legacy_attach::attach(&target, &original, || Err::<(), _>("picker expired".into()));
        assert_eq!(err.err().as_deref(), Some("picker expired"));
        fs::write(original.join("task_params.json"), b"{").unwrap();
        assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
        for leaf in [ACCOUNT_FILE, SETTINGS_FILE, PENDING_FILE] {
            assert!(!target.join(leaf).exists());
        }
    }

    fn old_caretaker() -> serde_json::Value {
        let identity = spending::identity("offline-legacy-attach", "gjx", 7122, "ns_300").unwrap();
        serde_json::json!({
            "schema": 1,
            "enabled": true,
            "roles": {
                (identity): {
                    "daily_state": "done", "daily_day": "2027-01-15", "daily_attempts": 2,
                    "daily_retry": ["sign"], "daily_next_at": AT + 300,
                    "daily_blocked": {"recruit": "result unknown"},
                    "maintenance_state": "reserved", "next_at": AT + 600,
                    "goldtouch_state": "blocked", "goldtouch_next_at": AT + 120,
                    "interstellar_state": "done", "interstellar_day": "2027-01-15",
                    "gem_next_at": 1800000450.5, "spend_day": "2027-01-15", "spent": 40
                }
            }
        })
    }

    #[test]
    fn first_attach_keeps_original_caretaker_progress_and_fences_without_creating_a_reservation() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let source = original.join(OLD_CARE);
        let lock = original.join(OLD_LOCK);
        let state = old_caretaker();
        let raw = serde_json::to_vec_pretty(&state).unwrap();
        fs::write(&source, &raw).unwrap();
        fs::write(&lock, b"0").unwrap();
        legacy_attach::attach(&target, &original, || {
            assert_eq!(fs::write(&source, b"{}").unwrap_err().raw_os_error(), Some(32));
            Ok(())
        }).unwrap();
        let protected = fs::read_to_string(target.join(CARE_FILE)).unwrap();
        let plain = credentials::unprotect(&protected).unwrap();
        let native: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(native["state"], state);
        assert_eq!(native["pending"], serde_json::Value::Null);
        assert!(native.get("settled").is_none() && native.get("history").is_none());
        assert_eq!(fs::read(&source).unwrap(), raw);
        assert_eq!(fs::read(&lock).unwrap(), b"0");
        assert!(!target.join("caretaker-events.sqlite3").exists());
        assert!(!target.join(PENDING_FILE).exists());
    }

    #[test]
    fn first_attach_accepts_large_legacy_traces_without_rewriting_or_copying_them_into_runtime() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let source = original.join(OLD_CARE);
        let identity = spending::identity("offline-legacy-attach", "gjx", 7122, "ns_300").unwrap();
        let pending = serde_json::json!({
            "target": {"order_id": 14, "order_bid": 21}, "partners": [7, 8], "at": AT
        });
        let mut compact = old_caretaker();
        compact["roles"][&identity]["maintenance_evidence"] = serde_json::json!({"phases": [
            {"idle": {"ok": true, "unknownWrite": false}},
            {"unknown_write": true, "pendingDispatch": pending},
        ]});
        let mut full = compact.clone();
        let phases = &mut full["roles"][&identity]["maintenance_evidence"]["phases"];
        phases[0]["idle"]["replies"] = serde_json::json!([{"cmd": 13017, "reply": "x".repeat(3 * 1024 * 1024)}]);
        phases[1]["records"] = serde_json::json!([{"cmd": 23800, "reply": "y".repeat(3 * 1024 * 1024)}]);
        let raw = serde_json::to_vec(&full).unwrap();
        fs::write(&source, &raw).unwrap();
        fs::write(original.join(OLD_LOCK), b"0").unwrap();

        legacy_attach::attach(&target, &original, || Ok(())).unwrap();
        let protected = fs::read_to_string(target.join(CARE_FILE)).unwrap();
        assert!(protected.len() < 8 * 1024);
        let plain = credentials::unprotect(&protected).unwrap();
        let native: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(native["state"], compact);
        assert_eq!(native["pending"], serde_json::Value::Null);
        assert_eq!(fs::read(&source).unwrap(), raw);
    }

    #[test]
    fn first_attach_refuses_late_unlocked_or_invalid_caretaker_and_an_existing_native_journal() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let source = original.join(OLD_CARE);
        let lock = original.join(OLD_LOCK);
        let raw = serde_json::to_vec(&old_caretaker()).unwrap();
        let empty_destination = || {
            for leaf in [ACCOUNT_FILE, SETTINGS_FILE, CARE_FILE, PENDING_FILE] {
                assert!(!target.join(leaf).exists());
            }
        };
        let late = legacy_attach::attach(&target, &original, || {
            fs::write(&source, &raw).unwrap();
            Ok(())
        });
        assert!(matches!(late, Err(reason) if reason.contains("已变化")));
        assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
        empty_destination();
        fs::write(&lock, b"0").unwrap();
        fs::write(&source, br#"{"schema":1,"enabled":true,"enabled":false,"roles":{}}"#).unwrap();
        assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
        empty_destination();
        fs::write(&source, &raw).unwrap();
        let journal = target.join("caretaker-events.sqlite3");
        fs::write(&journal, b"existing native state").unwrap();
        assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
        empty_destination();
        assert_eq!(fs::read(&source).unwrap(), raw);
        assert_eq!(fs::read(&journal).unwrap(), b"existing native state");
    }

    #[test]
    fn startup_replays_the_caretaker_document_alongside_account_and_settings() {
        let temp = tempfile::tempdir().unwrap();
        let (original, donor) = fixture(temp.path());
        fs::write(original.join(OLD_CARE), serde_json::to_vec(&old_caretaker()).unwrap()).unwrap();
        fs::write(original.join(OLD_LOCK), b"0").unwrap();
        legacy_attach::attach(&donor, &original, || Ok(())).unwrap();
        let target = temp.path().join("interrupted-caretaker");
        fs::create_dir(&target).unwrap();
        let accounts = fs::read_to_string(donor.join(ACCOUNT_FILE)).unwrap();
        let settings = fs::read_to_string(donor.join(SETTINGS_FILE)).unwrap();
        let caretaker = fs::read_to_string(donor.join(CARE_FILE)).unwrap();
        let journal = serde_json::json!({"folder": target.canonicalize().unwrap(),
            "accounts": &accounts, "settings": &settings, "caretaker": &caretaker});
        let protected = credentials::protect(&serde_json::to_vec(&journal).unwrap()).unwrap();
        fs::write(target.join(PENDING_FILE), protected).unwrap();
        fs::write(target.join(ACCOUNT_FILE), &accounts).unwrap();
        fs::write(target.join(CARE_FILE), b"conflicting work").unwrap();
        assert!(legacy_attach::recover(&target).is_err());
        assert!(legacy_attach::require_ready(&target).is_err());
        assert_eq!(fs::read(target.join(CARE_FILE)).unwrap(), b"conflicting work");
        assert!(!target.join(SETTINGS_FILE).exists());
        fs::remove_file(target.join(CARE_FILE)).unwrap();
        legacy_attach::recover(&target).unwrap();
        legacy_attach::recover(&target).unwrap();
        assert_eq!(fs::read_to_string(target.join(ACCOUNT_FILE)).unwrap(), accounts);
        assert_eq!(fs::read_to_string(target.join(SETTINGS_FILE)).unwrap(), settings);
        assert_eq!(fs::read_to_string(target.join(CARE_FILE)).unwrap(), caretaker);
        assert!(legacy_attach::require_ready(&target).is_ok());
    }

    #[test]
    fn native_pending_reward_refuses_source_adoption_without_touching_either_store() {
        let temp = tempfile::tempdir().unwrap();
        let (original, target) = fixture(temp.path());
        let journal = target.join("free-rewards-v1.sqlite3");
        let permit = receipts::Journal::new(&journal).reserve(&"a".repeat(64),
            receipts::FreeAction::DailyGift, "fixture", AT, &serde_json::json!({"status":0})).unwrap();
        drop(permit);
        let before = fs::read(&journal).unwrap();
        assert!(legacy_attach::attach(&target, &original, || Ok(())).is_err());
        assert!(fs::read(&journal).unwrap() == before);
        for leaf in [ACCOUNT_FILE, SETTINGS_FILE, PENDING_FILE] {
            assert!(!target.join(leaf).exists());
        }
    }

    #[test]
    fn startup_finishes_the_missing_document_without_overwriting_a_conflicting_one() {
        let temp = tempfile::tempdir().unwrap();
        let (original, donor) = fixture(temp.path());
        legacy_attach::attach(&donor, &original, || Ok(())).unwrap();
        let target = temp.path().join("interrupted");
        fs::create_dir(&target).unwrap();
        let accounts = fs::read_to_string(donor.join(ACCOUNT_FILE)).unwrap();
        let settings = fs::read_to_string(donor.join(SETTINGS_FILE)).unwrap();
        let journal = serde_json::json!({"folder": target.canonicalize().unwrap(),
            "accounts": &accounts, "settings": &settings});
        let protected = credentials::protect(&serde_json::to_vec(&journal).unwrap()).unwrap();
        fs::write(target.join(PENDING_FILE), protected).unwrap();
        fs::write(target.join(ACCOUNT_FILE), b"different destination").unwrap();
        assert!(legacy_attach::require_ready(&target).is_err());
        assert!(migration::generation::write_lease(&target.join(SETTINGS_FILE)).is_err());
        assert!(legacy_attach::recover(&target).is_err());
        assert_eq!(fs::read(target.join(ACCOUNT_FILE)).unwrap(), b"different destination");
        assert!(!target.join(SETTINGS_FILE).exists());
        fs::write(target.join(ACCOUNT_FILE), &accounts).unwrap();
        legacy_attach::recover(&target).unwrap();
        legacy_attach::recover(&target).unwrap();
        assert!(legacy_attach::require_ready(&target).is_ok());
        assert_eq!(fs::read_to_string(target.join(ACCOUNT_FILE)).unwrap(), accounts);
        assert_eq!(fs::read_to_string(target.join(SETTINGS_FILE)).unwrap(), settings);
    }
}
