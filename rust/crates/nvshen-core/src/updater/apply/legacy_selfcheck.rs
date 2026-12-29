use super::*;
use crate::policy::version::{verify_manifest, Manifest};
use std::path::{Component, Prefix};

#[derive(Deserialize)]
struct LegacyPending {
    request: PathBuf,
}

#[derive(Deserialize)]
struct LegacyRequest {
    schema: u8,
    target: PathBuf,
    manifest: Manifest,
}

fn same_disk_path(left: &Path, right: &Path) -> bool {
    fn disk(component: Option<Component<'_>>) -> Option<u8> {
        match component {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => Some(drive.to_ascii_uppercase()),
                _ => None,
            },
            _ => None,
        }
    }
    let mut left = left.components();
    let mut right = right.components();
    let drive = disk(left.next());
    drive.is_some() && drive == disk(right.next())
        && left.as_path().as_os_str().eq_ignore_ascii_case(right.as_path().as_os_str())
}

fn handoff_pending(target: &Path, sequence: u64, verifies: impl FnOnce(&Manifest) -> bool) -> Result<bool> {
    let root = target.parent().ok_or("主程序目录无效")?.join("app_updates");
    let marker_path = root.join("pending.json");
    match fs::symlink_metadata(&marker_path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.to_string()),
    }
    let marker: LegacyPending = serde_json::from_slice(&limited_json(&marker_path)?)
        .map_err(|_| "旧版待更新记录无法读取")?;
    let Some(id) = marker.request.parent().and_then(Path::file_name).and_then(|id| id.to_str())
        .filter(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())) else {
        return Ok(false);
    };
    // The marker can select a legacy staging slot, never an arbitrary path.
    let path = root.join(id).join("request.json");
    if !same_disk_path(&marker.request, &path) {
        return Ok(false);
    }
    let request: LegacyRequest = serde_json::from_slice(&limited_json(&path)?)
        .map_err(|_| "旧版更新请求无法读取")?;
    if request.schema != 1 || request.manifest.sequence != sequence
        || !same_disk_path(&request.target, target) || !verifies(&request.manifest)
    {
        return Ok(false);
    }
    Ok(hash(target)? == request.manifest.sha256)
}

pub(super) fn require_committed_handoff(target: &Path) -> Result<()> {
    // The legacy helper removes the marker only after the installed selfcheck.
    // It may restart us before writing result.json.
    if handoff_pending(target, build_sequence()?, |manifest| verify_manifest(manifest).is_ok())? {
        return Err("旧版更新助手尚未确认首次升级，工作区未打开".into());
    }
    Ok(())
}

pub(super) fn run() -> Result<()> {
    let exe = canonical_exe(&std::env::current_exe().map_err(|error| error.to_string())?)?;
    check_local_core(&exe, Architecture::current()?)?;
    write_report(exe.parent().ok_or("主程序目录无效")?, build_sequence()?)
}

fn write_report(exe_folder: &Path, sequence: u64) -> Result<()> {
    let _exe_folder_hold = lock_directory(exe_folder)?;
    let logs = exe_folder.join("logs");
    no_redirect(&logs)?;
    match fs::create_dir(&logs) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    let _logs_hold = lock_directory(&logs)?;

    // The Python helper clears this fixed report before each child start.
    // Publish without overwriting anything left at the path by another caller.
    let report = logs.join("exe_selfcheck.txt");
    no_redirect(&report)?;
    let mut checked = tempfile::NamedTempFile::new_in(&logs).map_err(|error| error.to_string())?;
    writeln!(
        checked,
        "runtime=tauri-2\nsequence={sequence}\nSELFCHECK PASS"
    )
    .and_then(|()| checked.as_file().sync_all())
    .map_err(|error| error.to_string())?;
    checked
        .persist_noclobber(report)
        .map_err(|error| error.error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_python_selfcheck_refuses_extra_args_before_startup() {
        assert_eq!(
            run_cli_mode(["app.exe", "--exe-selfcheck", "arbitrary-output"].map(OsString::from)),
            Some(1)
        );
        assert_eq!(
            run_cli_mode(["app.exe", "--tauri-update-selfcheck"].map(OsString::from)),
            Some(1)
        );
    }

    #[test]
    fn legacy_python_selfcheck_writes_fixed_report_without_clobbering_other_files() {
        let directory = tempfile::tempdir().unwrap();
        let ledger = directory.path().join("diamond_spending.sqlite3");
        fs::write(&ledger, b"unchanged ledger").unwrap();
        let report = directory.path().join("logs/exe_selfcheck.txt");
        write_report(directory.path(), 202611130001).unwrap();
        assert_eq!(
            fs::read_to_string(&report).unwrap(),
            "runtime=tauri-2\nsequence=202611130001\nSELFCHECK PASS\n"
        );
        assert_eq!(fs::read_dir(report.parent().unwrap()).unwrap().count(), 1);
        fs::remove_file(&report).unwrap();
        fs::hard_link(&ledger, &report).unwrap();
        assert!(write_report(directory.path(), 202611130002).is_err());
        assert_eq!(fs::read(&report).unwrap(), b"unchanged ledger");
        assert_eq!(fs::read(&ledger).unwrap(), b"unchanged ledger");
    }

    #[test]
    fn legacy_python_selfcheck_leaves_non_directory_logs_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let logs = directory.path().join("logs");
        fs::write(&logs, b"original bytes").unwrap();
        assert!(write_report(directory.path(), 202611130001).is_err());
        assert_eq!(fs::read(&logs).unwrap(), b"original bytes");
    }

    #[test]
    fn legacy_python_handoff_blocks_only_the_matching_uncommitted_build() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("app_updates");
        let staging = root.join("0123456789abcdef0123456789abcdef");
        fs::create_dir_all(&staging).unwrap();
        let marker = root.join("pending.json");
        let request = staging.join("request.json");
        let backup = staging.join("previous.exe");
        let target_path = directory.path().join("nvshen.exe");
        fs::write(&target_path, b"new exe").unwrap();
        fs::write(&backup, b"original exe").unwrap();
        let target = canonical_exe(&target_path).unwrap();
        let sequence = 202611252003_u64;
        let target_hash = hash(&target).unwrap();
        let mut handoff = serde_json::json!({
            "schema": 1, "target": target_path,
            "manifest": {"schema": 1, "product": "nvshen-daily", "sequence": sequence,
                "version": "test", "build": "test", "size": 7, "sha256": target_hash,
                "url": "nvshen.exe", "notes": "", "published_at": 1, "signature": "fixture"},
        });
        atomic_json(&marker, &serde_json::json!({"request": request})).unwrap();
        atomic_json(&request, &handoff).unwrap();
        assert!(handoff_pending(&target, sequence, |_| true).unwrap());
        assert!(!handoff_pending(&target, sequence, |_| false).unwrap());
        assert!(!handoff_pending(&target, sequence + 1, |_| true).unwrap());
        handoff["manifest"]["sha256"] = serde_json::json!(hash(&backup).unwrap());
        atomic_json(&request, &handoff).unwrap();
        assert!(!handoff_pending(&target, sequence, |_| true).unwrap());
        handoff["manifest"]["sha256"] = serde_json::json!(target_hash);
        handoff["target"] = serde_json::json!(directory.path().join("unrelated.exe"));
        atomic_json(&request, &handoff).unwrap();
        assert!(!handoff_pending(&target, sequence, |_| true).unwrap());
        handoff["target"] = serde_json::json!(target_path);
        atomic_json(&request, &handoff).unwrap();
        let retained_request = fs::read(&request).unwrap();
        fs::write(&marker, b"broken legacy marker").unwrap();
        assert!(handoff_pending(&target, sequence, |_| true).is_err());
        atomic_json(&marker, &serde_json::json!({"request": request})).unwrap();
        fs::remove_file(&marker).unwrap();
        assert!(!handoff_pending(&target, sequence, |_| true).unwrap());
        assert_eq!(fs::read(&request).unwrap(), retained_request);
        assert_eq!(fs::read(&backup).unwrap(), b"original exe");
        assert_eq!(fs::read(&target).unwrap(), b"new exe");
    }
}
