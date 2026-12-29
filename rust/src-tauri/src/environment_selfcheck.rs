//! Read-only environment checks against the current native data generation.
use nvshen_core::{accounts, migration::generation, settings};
use serde::Serialize;
use std::{fs, io::ErrorKind, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Check {
    Ready,
    NotSaved,
    NeedsAttention,
    Unavailable,
    NotChecked,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    core: Check,
    directory: Check,
    settings: Check,
    accounts: Check,
}

fn data_directory(folder: &Path) -> Check {
    if !folder.is_absolute() {
        return Check::Unavailable;
    }
    match fs::symlink_metadata(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => Check::NotSaved,
        _ if crate::application_tools::checked_directory(folder).is_ok() => Check::Ready,
        _ => Check::Unavailable,
    }
}

fn inspect(root: Result<PathBuf, String>) -> Report {
    let mut report = Report {
        core: if nvshen_core::status().is_ok_and(|status| status.codec_verified) {
            Check::Ready
        } else {
            Check::Unavailable
        },
        directory: Check::Unavailable,
        settings: Check::NotChecked,
        accounts: Check::NotChecked,
    };
    let Ok(root) = root else {
        return report;
    };
    let Ok(folder) = generation::folder(&root) else {
        return report;
    };
    report.directory = data_directory(&folder);
    if report.directory == Check::Unavailable {
        return report;
    }
    report.settings = match settings::Store::new(folder.join("settings-v1.protected")).snapshot() {
        Ok(snapshot) if !snapshot.issues.is_empty() => Check::NeedsAttention,
        Ok(snapshot) if snapshot.revision.is_some() => Check::Ready,
        Ok(_) => Check::NotSaved,
        Err(_) => Check::Unavailable,
    };
    report.accounts = match accounts::Store::new(folder.join("accounts-v1.json")).snapshot() {
        Ok(snapshot) if snapshot.revision.is_some() => Check::Ready,
        Ok(_) => Check::NotSaved,
        Err(_) => Check::Unavailable,
    };
    if !generation::folder(&root).is_ok_and(|current| current == folder)
        || data_directory(&folder) != report.directory
    {
        report.directory = Check::Unavailable;
        report.settings = Check::NotChecked;
        report.accounts = Check::NotChecked;
    }
    report
}

#[tauri::command]
pub async fn environment_selfcheck(
    window: tauri::Window,
    app: tauri::AppHandle,
) -> Result<Report, String> {
    if window.label() != "main" {
        return Err("请从主窗口运行环境自检".into());
    }
    tauri::async_runtime::spawn_blocking(move || inspect(crate::data_generation::root(&app)))
        .await
        .map_err(|_| "环境自检未完成".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_environment_uses_defaults_without_creating_files() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("uncreated");
        let report = inspect(Ok(root.clone()));
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::json!({"core":"ready","directory":"notSaved","settings":"notSaved","accounts":"notSaved"})
        );
        assert!(!root.exists());
    }

    #[test]
    fn corrupt_store_is_identified_without_touching_original_files_or_receipts() {
        let root = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 4] = [
            ("settings-v1.protected", b"corrupt settings"),
            ("accounts-v1.json", br#"{"schema":1,"accounts":[]}"#),
            ("diamond_spending.sqlite3", b"untouched ledger"),
            ("transfer-source-hold.protected", b"untouched hold"),
        ];
        for (name, bytes) in files {
            fs::write(root.path().join(name), bytes).unwrap();
        }
        let report = inspect(Ok(root.path().into()));
        assert_eq!(report.core, Check::Ready);
        assert_eq!(report.directory, Check::Ready);
        assert_eq!(report.settings, Check::Unavailable);
        assert_eq!(report.accounts, Check::Ready);
        for (name, bytes) in files {
            assert_eq!(fs::read(root.path().join(name)).unwrap(), bytes);
        }
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), files.len());
    }

    #[test]
    fn damaged_active_pointer_does_not_fall_back_to_other_stores() {
        let root = tempfile::tempdir().unwrap();
        let pointer = root.path().join("transfer-active.protected");
        fs::write(&pointer, b"unreadable pointer").unwrap();
        fs::write(root.path().join("accounts-v1.json"), br#"{"schema":1,"accounts":[]}"#).unwrap();
        let report = inspect(Ok(root.path().into()));
        assert_eq!(report.core, Check::Ready);
        assert_eq!(report.directory, Check::Unavailable);
        assert_eq!(report.settings, Check::NotChecked);
        assert_eq!(report.accounts, Check::NotChecked);
        assert_eq!(fs::read(pointer).unwrap(), b"unreadable pointer");
    }
}
